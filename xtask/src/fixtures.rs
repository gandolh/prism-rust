//! `cargo xtask fixtures`: records the metadata the core's tests read, from the real servers into
//! `crates/core/tests/fixtures/`. Metadata only: never a jar, an asset or a Java runtime's files.

use std::collections::BTreeSet;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use anyhow::{Context, ensure};
use prism_rust_core::build_info::user_agent;
use prism_rust_core::endpoints::Endpoints;
use prism_rust_core::meta::manifest::VersionManifest;
use prism_rust_core::meta::version::Version;
use prism_rust_core::net::Url;
use prism_rust_core::net::client::{Client, ClientOptions};
use prism_rust_core::net::download::Hash;
use serde_json::{Map, Value, json};
use sha1::{Digest, Sha1};
use zip::ZipArchive;

/// Pinned, so that recording again changes contents and never names.
const VERSIONS: [&str; 13] = [
    "1.7.10",
    "1.12.2",
    "1.13",
    "1.13.2",
    "1.14 Pre-Release 1",
    "1.14.4",
    "1.16.5",
    "1.18.2",
    "1.19",
    "1.19.4",
    "1.20.1",
    "1.21.1",
    "26.4.1",
];
const ASSETS_OF: &str = "26.4.1";
const ASSETS_KEPT: usize = 50;

const RUNTIME_INDEX: &str =
    "v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
const RUNTIMES: [(&str, &str); 3] = [
    ("linux", "java-runtime-epsilon"),
    ("linux", "jre-legacy"),
    ("windows-x64", "java-runtime-epsilon"),
];
/// The versions of the game, and of each loader for them.
const LOADER_GAMES: [&str; 3] = ["1.20.1", "1.21.1", "26.4.1"];
const FABRIC: &str = "0.20.1";
const QUILT: &str = "0.30.1";
const SERVER_GAME: &str = "1.21.1";
const INSTALLERS_KEPT: usize = 3;
/// Forge's installers, by their version in its Maven repository.
const FORGE: [&str; 11] = [
    "26.4.1-68.0.1",
    "1.20.1-47.4.32",
    "1.18.2-40.3.0",
    "1.17.1-37.1.1",
    "1.16.5-36.2.34",
    "1.14.4-28.2.26",
    "1.13.2-25.0.223",
    "1.12.2-14.23.5.2859",
    "1.12.2-14.23.5.2847",
    "1.8.9-11.15.1.2318-1.8.9",
    "1.7.10-10.13.4.1614-1.7.10",
];
/// NeoForge's, by their artifact and its version.
const NEOFORGE: [(&str, &str); 3] = [
    ("neoforge", "26.3.0.119"),
    ("neoforge", "21.1.268"),
    ("forge", "1.20.1-47.1.106"),
];
/// The versions of the game whose Forge versions stay in the list.
const FORGE_GAMES: [&str; 4] = ["1.7.10", "1.17.1", "1.20.1", "26.4.1"];
/// A mod that needs another one, for the version of the game with the most mods of that time.
const MOD: &str = "sodium-extra";
const MOD_GAME: &str = "1.21.1";
const HITS_KEPT: usize = 3;
const MOD_VERSIONS_KEPT: usize = 4;
/// A small modpack for the same version of the game.
const PACK: &str = "old-school-minecraft";
/// A player everybody knows, for the answer to a name.
const PLAYER: &str = "Notch";
const RUNTIME_FILES_KEPT: usize = 40;
const RUNTIME_LINKS_KEPT: usize = 10;

pub fn record() -> anyhow::Result<()> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(record_all())
}

async fn record_all() -> anyhow::Result<()> {
    let endpoints = Endpoints::live()?;
    let manifest_url = endpoints
        .piston_meta
        .join("mc/game/version_manifest_v2.json")?;
    let runtimes_url = endpoints.launcher_meta.join(RUNTIME_INDEX)?;
    let loaders = [
        ("fabric", endpoints.fabric_meta.join("v2/")?, FABRIC),
        ("quilt", endpoints.quilt_meta.join("v3/")?, QUILT),
    ];
    let modrinth = endpoints.modrinth_api.join("v2/")?;
    let client = Client::new(endpoints, &user_agent(None), ClientOptions::default())?;
    let mut fixtures = Fixtures {
        folder: Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/core/tests/fixtures"),
        changed: 0,
    };

    let bytes = client.get_bytes(&manifest_url).await?;
    fixtures.write("version_manifest_v2.json", &bytes)?;
    let manifest: VersionManifest = serde_json::from_slice(&bytes)?;

    for id in VERSIONS {
        let entry = manifest.find(id)?;
        let bytes = get_checked(&client, &entry.url, entry.sha1).await?;
        fixtures.write(&format!("versions/{id}.json"), &bytes)?;
        if id == ASSETS_OF {
            let version: Version = serde_json::from_slice(&bytes)?;
            let index = version.asset_index.context("no asset index")?.file;
            let (url, sha1) = index.url.zip(index.sha1).context("no URL or SHA-1")?;
            let bytes = get_checked(&client, &url, sha1).await?;
            let index = trim_assets(serde_json::from_slice(&bytes)?)?;
            fixtures.write_json(&format!("asset_index/{id}.json"), &index)?;
        }
    }

    let bytes = client.get_bytes(&runtimes_url).await?;
    fixtures.write("java_runtime/index.json", &bytes)?;
    let index: Value = serde_json::from_slice(&bytes)?;
    for (platform, component) in RUNTIMES {
        let manifest = &index[platform][component][0]["manifest"];
        let url = Url::parse(manifest["url"].as_str().context("no URL")?)?;
        let sha1 = manifest["sha1"].as_str().and_then(Hash::from_hex);
        let bytes = get_checked(&client, &url, sha1.context("no SHA-1")?).await?;
        let trimmed = trim_runtime(serde_json::from_slice(&bytes)?)
            .with_context(|| format!("{component} for {platform}"))?;
        fixtures.write_json(
            &format!("java_runtime/{platform}/{component}.json"),
            &trimmed,
        )?;
    }

    for (loader, meta, version) in loaders {
        for game in LOADER_GAMES {
            let list = meta.join(&format!("versions/loader/{game}"))?;
            let trimmed = trim_loader_versions(client.get_json(&list).await?)?;
            let name = format!("loader/{loader}/versions-{game}.json");
            fixtures.write(&name, trimmed.as_bytes())?;
            let profile = meta.join(&format!("versions/loader/{game}/{version}/profile/json"))?;
            let name = format!("loader/{loader}/profile-{game}.json");
            fixtures.write_json(&name, &client.get_json(&profile).await?)?;
        }
    }
    record_loader_servers(&client, &mut fixtures).await?;
    record_forge(&client, &mut fixtures).await?;
    record_modrinth(&client, &modrinth, &mut fixtures).await?;
    let services = &client.endpoints().minecraft_services;
    let player = services.join(&format!("minecraft/profile/lookup/name/{PLAYER}"))?;
    fixtures.write_json("server/profile.json", &client.get_json(&player).await?)?;
    eprintln!("{} files changed", fixtures.changed);
    Ok(())
}

/// What a server with Fabric or Quilt is made from. Fabric's own jar stays out.
async fn record_loader_servers(client: &Client, fixtures: &mut Fixtures) -> anyhow::Result<()> {
    let endpoints = client.endpoints();
    let installers = endpoints.fabric_meta.join("v2/versions/installer")?;
    let mut installers: Vec<Value> = client.get_json(&installers).await?;
    installers.truncate(INSTALLERS_KEPT);
    fixtures.write_json("server/fabric-installers.json", &installers.into())?;
    let path = format!("v3/versions/loader/{SERVER_GAME}/{QUILT}/server/json");
    let server: Value = client.get_json(&endpoints.quilt_meta.join(&path)?).await?;
    fixtures.write_json(&format!("server/quilt-{SERVER_GAME}.json"), &server)
}

/// The lists of versions, and what each installer says. The jar itself stays out.
async fn record_forge(client: &Client, fixtures: &mut Fixtures) -> anyhow::Result<()> {
    let endpoints = client.endpoints();
    let forge = endpoints.forge_maven.join("net/minecraftforge/forge/")?;
    let neoforge = endpoints.neoforge_maven.join("releases/net/neoforged/")?;
    let list = client.get_bytes(&forge.join("maven-metadata.xml")?).await?;
    let list = trim_forge_versions(std::str::from_utf8(&list)?);
    fixtures.write("forge/maven-metadata.xml", list.as_bytes())?;
    let promotions = "net/minecraftforge/forge/promotions_slim.json";
    let promotions = client
        .get_bytes(&endpoints.forge_files.join(promotions)?)
        .await?;
    fixtures.write("forge/promotions_slim.json", &promotions)?;
    for artifact in ["neoforge", "forge"] {
        let list = format!("api/maven/versions/releases/net/neoforged/{artifact}");
        let list = client
            .get_bytes(&endpoints.neoforge_maven.join(&list)?)
            .await?;
        fixtures.write(&format!("forge/neoforged-{artifact}.json"), &list)?;
    }

    let mut installers = Vec::new();
    for version in FORGE {
        let jar = forge.join(&format!("{version}/forge-{version}-installer.jar"))?;
        installers.push((format!("forge-{version}"), jar));
    }
    for (artifact, version) in NEOFORGE {
        let jar = format!("{artifact}/{version}/{artifact}-{version}-installer.jar");
        installers.push((format!("neoforge-{version}"), neoforge.join(&jar)?));
    }
    for (name, url) in installers {
        let jar = client.get_bytes(&url).await?;
        let mut jar = ZipArchive::new(Cursor::new(jar)).with_context(|| name.clone())?;
        for entry in ["install_profile.json", "version.json"] {
            let mut text = String::new();
            jar.by_name(entry)?.read_to_string(&mut text)?;
            let mut value: Value = serde_json::from_str(&text)?;
            // The oldest ones have the version file inside this list.
            let is_whole = value.get("versionInfo").is_some();
            // A picture for the installer's own window, larger than all the rest.
            value.as_object_mut().context("no object")?.remove("icon");
            fixtures.write_json(&format!("forge/{name}/{entry}"), &value)?;
            if is_whole {
                break;
            }
        }
    }
    Ok(())
}

async fn record_modrinth(
    client: &Client,
    base: &Url,
    fixtures: &mut Fixtures,
) -> anyhow::Result<()> {
    let ask = |path: &str, query: &[(&str, &str)]| -> anyhow::Result<Url> {
        let mut url = base.join(path)?;
        url.query_pairs_mut().extend_pairs(query);
        Ok(url)
    };
    let facets = json!([
        ["project_type:mod"],
        [format!("versions:{MOD_GAME}")],
        ["categories:fabric"]
    ]);
    let search = ask(
        "search",
        &[
            ("query", "sodium"),
            ("facets", &facets.to_string()),
            ("index", "relevance"),
        ],
    )?;
    let mut page: Value = client.get_json(&search).await?;
    let hits = page["hits"].as_array_mut().context("no hits")?;
    hits.truncate(HITS_KEPT);
    for hit in hits {
        shorten(hit, &["versions", "gallery"])?;
    }
    fixtures.write_json("modrinth/search-sodium.json", &page)?;

    let url = base.join(&format!("project/{MOD}"))?;
    let mut project: Value = client.get_json(&url).await?;
    // Its page in full and the links to its authors are theirs alone.
    project["body"] = json!("");
    if let Some(project) = project.as_object_mut() {
        project.retain(|name, _| !name.ends_with("_url") && !name.ends_with("_urls"));
    }
    shorten(&mut project, &["versions", "game_versions", "gallery"])?;
    fixtures.write_json(&format!("modrinth/project-{MOD}.json"), &project)?;

    let url = ask(
        &format!("project/{MOD}/version"),
        &[
            ("loaders", r#"["fabric"]"#),
            ("game_versions", &json!([MOD_GAME]).to_string()),
            ("include_changelog", "false"),
        ],
    )?;
    let mut versions: Vec<Value> = client.get_json(&url).await?;
    versions.truncate(MOD_VERSIONS_KEPT);
    let versions = Value::from(versions);
    fixtures.write_json(&format!("modrinth/versions-{MOD}.json"), &versions)?;

    let hash_of = |version: &Value| -> anyhow::Result<Value> {
        let files = version["files"].as_array().context("no files")?;
        let file = files.iter().find(|file| file["primary"] == true);
        Ok(file.context("no primary file")?["hashes"]["sha512"].clone())
    };
    let body = json!({ "hashes": [hash_of(&versions[0])?], "algorithm": "sha512" });
    let found = by_hash(client, &base.join("version_files")?, &body).await?;
    fixtures.write_json("modrinth/version-files.json", &found)?;

    let body = json!({
        "hashes": [hash_of(&versions[1])?],
        "algorithm": "sha512",
        "loaders": ["fabric"],
        "game_versions": [MOD_GAME],
        "version_types": ["release"],
    });
    let found = by_hash(client, &base.join("version_files/update")?, &body).await?;
    fixtures.write_json("modrinth/version-files-update.json", &found)?;

    let facets = json!([["project_type:modpack"]]);
    let search = ask(
        "search",
        &[("facets", &facets.to_string()), ("index", "downloads")],
    )?;
    let mut page: Value = client.get_json(&search).await?;
    let hits = page["hits"].as_array_mut().context("no hits")?;
    hits.truncate(HITS_KEPT);
    for hit in hits {
        shorten(hit, &["versions", "gallery"])?;
    }
    fixtures.write_json("modrinth/search-modpacks.json", &page)?;

    let url = ask(
        &format!("project/{PACK}/version"),
        &[
            ("loaders", r#"["fabric"]"#),
            ("game_versions", &json!([MOD_GAME]).to_string()),
            ("include_changelog", "false"),
        ],
    )?;
    let mut versions: Vec<Value> = client.get_json(&url).await?;
    versions.truncate(MOD_VERSIONS_KEPT);
    fixtures.write_json(&format!("modrinth/versions-{PACK}.json"), &versions.into())
}

/// Asks for the versions that these files belong to, or could be updated to.
async fn by_hash(client: &Client, url: &Url, body: &Value) -> anyhow::Result<Value> {
    let request = client.request("POST".parse()?, url)?;
    let request = request
        .header("content-type", "application/json")
        .body(body.to_string());
    let answer = client.send(request).await?.error_for_status()?;
    let mut found: Value = serde_json::from_slice(&answer.bytes().await?)?;
    let versions = found.as_object_mut().context("no versions")?;
    for version in versions.values_mut() {
        // These calls have no way to leave it out.
        version["changelog"] = Value::Null;
    }
    Ok(found)
}

/// Keeps the first few of each of these long lists.
fn shorten(value: &mut Value, lists: &[&str]) -> anyhow::Result<()> {
    for list in lists {
        let list = value[*list].as_array_mut().context("no such list")?;
        list.truncate(3);
    }
    Ok(())
}

/// The list's own lines, without the versions for the other versions of the game.
fn trim_forge_versions(list: &str) -> String {
    let is_kept = |line: &&str| {
        let version = line.trim().strip_prefix("<version>");
        version.is_none_or(|version| {
            let game = version.split('-').next();
            game.is_some_and(|game| FORGE_GAMES.contains(&game))
        })
    };
    let lines: Vec<&str> = list.lines().filter(is_kept).collect();
    format!("{}\n", lines.join("\n"))
}

async fn get_checked(client: &Client, url: &Url, sha1: Hash) -> anyhow::Result<Vec<u8>> {
    let bytes = client.get_bytes(url).await?;
    let actual = Hash::Sha1(Sha1::digest(&bytes).into());
    ensure!(actual == sha1, "{url} has the SHA-1 {actual}, not {sha1}");
    Ok(bytes)
}

struct Fixtures {
    folder: PathBuf,
    changed: usize,
}

impl Fixtures {
    /// Prints the name when the contents are new.
    fn write(&mut self, name: &str, bytes: &[u8]) -> anyhow::Result<()> {
        let file = self.folder.join(name);
        if fs::read(&file).is_ok_and(|old| old == bytes) {
            return Ok(());
        }
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(&file, bytes).with_context(|| file.display().to_string())?;
        eprintln!("changed: {name}");
        self.changed += 1;
        Ok(())
    }

    fn write_json(&mut self, name: &str, value: &Value) -> anyhow::Result<()> {
        let mut text = serde_json::to_string_pretty(value)?;
        text.push('\n');
        self.write(name, text.as_bytes())
    }
}

/// The first entry whole, and only what the launcher reads of the others, one a line. A whole list
/// has 600 kB or more.
fn trim_loader_versions(mut list: Vec<Value>) -> anyhow::Result<String> {
    for entry in list.iter_mut().skip(1) {
        let loader = entry["loader"].as_object_mut().context("no loader")?;
        loader.retain(|key, _| key == "version" || key == "stable");
        *entry = json!({"loader": loader});
    }
    let lines: Vec<String> = list.iter().map(Value::to_string).collect();
    Ok(format!("[\n{}\n]\n", lines.join(",\n")))
}

/// The first objects by name.
fn trim_assets(mut index: Value) -> anyhow::Result<Value> {
    let objects = index["objects"].as_object_mut().context("no objects")?;
    *objects = std::mem::take(objects)
        .into_iter()
        .take(ASSETS_KEPT)
        .collect();
    Ok(index)
}

/// Keeps the first links by path and what they point at, the Java program, a file with and one
/// without a compressed copy, then the first files by path, and the folders all of these are in.
fn trim_runtime(mut manifest: Value) -> anyhow::Result<Value> {
    let entries = manifest["files"].as_object_mut().context("no files")?;
    let paths_of = |kind: &str| -> Vec<&String> {
        let of_kind = entries.iter().filter(|(_, entry)| entry["type"] == kind);
        of_kind.map(|(path, _)| path).collect()
    };
    let files = paths_of("file");
    let mut links = paths_of("link");
    links.truncate(RUNTIME_LINKS_KEPT);
    let has_lzma = |path: &&&String| entries[**path]["downloads"].get("lzma").is_some();

    let targets: BTreeSet<String> = links
        .iter()
        .filter_map(|link| target(link, entries[*link]["target"].as_str()?))
        .collect();
    let mut kept: BTreeSet<&String> = files
        .iter()
        .filter(|path| {
            targets.contains(**path)
                || matches!(path.as_str(), "bin/java" | "bin/java.exe" | "bin/javaw.exe")
        })
        .chain(files.iter().find(has_lzma))
        .chain(files.iter().find(|path| !has_lzma(path)))
        .copied()
        .collect();
    ensure!(
        kept.iter().any(|path| entries[*path]["executable"] == true),
        "no Java program"
    );
    for path in &files {
        if kept.len() < RUNTIME_FILES_KEPT {
            kept.insert(path);
        }
    }
    kept.extend(links);
    let is_above_kept = |folder: &str| {
        targets.contains(folder)
            || kept.iter().any(|path| {
                path.strip_prefix(folder)
                    .is_some_and(|rest| rest.starts_with('/'))
            })
    };
    kept.extend(
        paths_of("directory")
            .into_iter()
            .filter(|folder| is_above_kept(folder))
            .collect::<Vec<_>>(),
    );
    let trimmed: Map<String, Value> = kept
        .into_iter()
        .map(|path| (path.clone(), entries[path].clone()))
        .collect();
    *entries = trimmed;
    Ok(manifest)
}

/// Where a link points, as a path from the runtime's folder.
fn target(link: &str, to: &str) -> Option<String> {
    let mut path: Vec<&str> = link.split('/').collect();
    path.pop();
    for part in to.split('/') {
        if part == ".." {
            path.pop()?;
        } else {
            path.push(part);
        }
    }
    Some(path.join("/"))
}

//! The lists of versions, and what comes before the processors. Whole installs are in `tests/forge.rs`.

use std::collections::BTreeSet;
use std::fs;
use std::io::Write as _;
use std::time::Duration;

use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use tokio::runtime::Handle;
use wiremock::matchers::path;
use wiremock::{Mock, MockGuard, MockServer, ResponseTemplate};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::installer::{Libraries, Sources, inside, make_parent, parse_profile, place, sha1_of};
use super::*;
use crate::build_info::user_agent;
use crate::endpoints::Endpoints;
use crate::loader::{default_version, versions as loader_versions};
use crate::net::client::ClientOptions;
use crate::net::download::{Hash, Verify};
use crate::platform::{Arch, Os};
use crate::task::spawn_job;

macro_rules! fixture {
    ($name:literal) => {
        include_str!(concat!("../../../tests/fixtures/forge/", $name))
    };
}

mod old_installers;

const FORGE_LIST: &str = "/maven.minecraftforge.net/net/minecraftforge/forge/maven-metadata.xml";
const PROMOTIONS: &str = "/files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";
const NEOFORGE_LIST: &str =
    "/maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge";
const NEOFORGE_1_20_1_LIST: &str =
    "/maven.neoforged.net/api/maven/versions/releases/net/neoforged/forge";
const INSTALLER: &str = "/maven.minecraftforge.net/net/minecraftforge/forge/26.9-70.0.1/forge-26.9-70.0.1-installer.jar";

/// The loaders' servers, a data folder and a client that knows only them.
struct Served {
    server: MockServer,
    folder: tempfile::TempDir,
}

impl Served {
    async fn new() -> Self {
        Self {
            server: MockServer::start().await,
            folder: tempfile::tempdir().unwrap(),
        }
    }

    /// With every list there is.
    async fn with_lists() -> Self {
        let served = Self::new().await;
        for (at, list) in [
            (FORGE_LIST, fixture!("maven-metadata.xml")),
            (PROMOTIONS, fixture!("promotions_slim.json")),
            (NEOFORGE_LIST, fixture!("neoforged-neoforge.json")),
            (NEOFORGE_1_20_1_LIST, fixture!("neoforged-forge.json")),
        ] {
            served.serve(at, list).await;
        }
        served
    }

    fn paths(&self) -> DataPaths {
        let paths = DataPaths::current(Some(self.folder.path().to_owned())).unwrap();
        paths.ensure().unwrap();
        paths
    }

    fn client(&self) -> Client {
        let options = ClientOptions {
            retry_delays: vec![Duration::from_millis(1); 3],
            ..ClientOptions::default()
        };
        let endpoints = Endpoints::mock(&self.server.uri()).unwrap();
        Client::new(endpoints, &user_agent(None), options).unwrap()
    }

    async fn serve(&self, at: &str, body: impl Into<Vec<u8>>) {
        let answer = ResponseTemplate::new(200).set_body_bytes(body);
        Mock::given(path(at))
            .respond_with(answer)
            .mount(&self.server)
            .await;
    }

    async fn refuse(&self, status: u16) -> MockGuard {
        let answer = ResponseTemplate::new(status);
        let mock = Mock::given(wiremock::matchers::any()).respond_with(answer);
        mock.mount_as_scoped(&self.server).await
    }

    /// The paths asked for since the last call. Nothing is served afterwards.
    async fn asked(&self) -> Vec<String> {
        let requests = self.server.received_requests().await.unwrap();
        self.server.reset().await;
        let paths = requests.iter().map(|request| request.url.path().to_owned());
        paths.collect()
    }

    async fn versions(&self, kind: LoaderKind, game: &str) -> Result<Vec<LoaderVersion>, Error> {
        loader_versions(kind, game, &self.client(), &self.paths()).await
    }
}

fn numbers(versions: &[LoaderVersion]) -> Vec<&str> {
    versions.iter().map(|one| &*one.version).collect()
}

fn recommended(versions: &[LoaderVersion]) -> &str {
    &default_version(versions).unwrap().version
}

fn sha1_in(bytes: &[u8]) -> String {
    Hash::Sha1(Sha1::digest(bytes).into()).to_string()
}

#[tokio::test]
async fn forges_list_leaves_newest_first_and_the_promoted_one_is_recommended() {
    let served = Served::with_lists().await;
    let listed = served.versions(LoaderKind::Forge, "1.20.1").await.unwrap();
    // The server has 47.4.5 first and 47.4.32 last.
    assert_eq!(numbers(&listed[..3]), ["47.4.32", "47.4.30", "47.4.29"]);
    assert_eq!(numbers(&listed).last(), Some(&"47.0.0"));
    assert_eq!(recommended(&listed), "47.4.32");
    assert_eq!(listed.iter().filter(|one| one.stable).count(), 1);

    // Only a "latest" for this one.
    let listed = served.versions(LoaderKind::Forge, "26.4.1").await.unwrap();
    assert_eq!(numbers(&listed), ["68.0.2", "68.0.1", "68.0.0"]);
    assert_eq!(recommended(&listed), "68.0.2");

    let listed = served.versions(LoaderKind::Forge, "1.7.10").await.unwrap();
    assert_eq!(listed[0].version, "10.13.4.1614", "without its branch");
    let none = served.versions(LoaderKind::Forge, "1.20").await.unwrap();
    assert_eq!(none, [], "1.20.1 is another version");
}

#[tokio::test]
async fn the_recommended_forge_wins_over_the_latest_and_with_neither_the_newest_is_taken() {
    let list = "<versions>\n<version>26.9-70.0.2</version><version>26.9-70.0.10</version>\n\
                <version>26.9-70.0.1</version></versions>";
    for (promotions, taken) in [
        (
            json!({"26.9-latest": "70.0.10", "26.9-recommended": "70.0.1"}),
            "70.0.1",
        ),
        (json!({"26.9-latest": "70.0.2"}), "70.0.2"),
        (json!({"26.8-latest": "70.0.2"}), "70.0.10"),
    ] {
        let served = Served::new().await;
        served.serve(FORGE_LIST, list).await;
        let promotions = json!({ "promos": promotions });
        served.serve(PROMOTIONS, promotions.to_string()).await;
        let listed = served.versions(LoaderKind::Forge, "26.9").await.unwrap();
        assert_eq!(numbers(&listed), ["70.0.10", "70.0.2", "70.0.1"]);
        assert_eq!(recommended(&listed), taken);
    }
}

#[tokio::test]
async fn neoforges_versions_are_found_by_their_number_and_betas_wait_for_a_finished_one() {
    let served = Served::with_lists().await;
    for (game, newest, taken) in [
        ("1.21.1", "21.1.269", "21.1.269"),
        ("26.3", "26.3.0.119", "26.3.0.119"),
        ("26.4.1", "26.4.1.7-beta", "26.4.1.7-beta"),
        // The other artifact.
        ("1.20.1", "47.1.106", "47.1.106"),
    ] {
        let listed = served.versions(LoaderKind::NeoForge, game).await.unwrap();
        assert_eq!(listed[0].version, newest, "{game}");
        assert_eq!(recommended(&listed), taken, "{game}");
        assert!(listed.iter().all(|one| one.stable != one.is_beta()));
    }
    let listed = served.versions(LoaderKind::NeoForge, "1.20.1").await;
    // Listed as `47.1.82` alone, and the server has no file for it.
    assert!(!numbers(&listed.unwrap()).contains(&"47.1.82"));
    // For a version before the release.
    let listed = served
        .versions(LoaderKind::NeoForge, "26.1-snapshot-6")
        .await;
    assert_eq!(
        numbers(&listed.unwrap()),
        [
            "26.1.0.0-alpha.10+snapshot-6",
            "26.1.0.0-alpha.9+snapshot-6"
        ]
    );
    let listed = served.versions(LoaderKind::NeoForge, "26.1").await.unwrap();
    assert!(numbers(&listed).iter().all(|one| !one.contains('+')));
    let listed = served.versions(LoaderKind::NeoForge, "1.19.4").await;
    assert_eq!(listed.unwrap(), []);
}

#[tokio::test]
async fn a_list_that_was_read_once_is_there_without_the_server() {
    for (kind, name) in [
        (LoaderKind::Forge, "Forge"),
        (LoaderKind::NeoForge, "NeoForge"),
    ] {
        let served = Served::with_lists().await;
        let before = served.versions(kind, "1.20.1").await.unwrap();
        served.server.reset().await;
        let _down = served.refuse(503).await;
        assert_eq!(served.versions(kind, "1.20.1").await.unwrap(), before);

        let served = Served::new().await;
        let _down = served.refuse(503).await;
        let refused = served.versions(kind, "1.20.1").await.unwrap_err();
        assert_eq!(
            refused.sentence(),
            format!("Can't reach {name}'s server to list its versions. Check your connection.")
        );
    }
}

#[test]
fn an_installers_keys_tell_which_kind_it_is() {
    let known = fixture!("forge-1.20.1-47.4.32/install_profile.json");
    parse_profile(Maker::Forge, known.as_bytes()).unwrap();
    // The last builds for 1.12.2 are of the kind of 1.13 to 1.16.5, with no program to run.
    let late = json!({"spec": 0, "minecraft": "1.12.2", "json": "/version.json", "libraries": [],
        "path": "net.minecraftforge:forge:1.12.2-14.23.5.2860", "data": {}, "processors": []});
    let late = parse_profile(Maker::Forge, late.to_string().as_bytes()).unwrap();
    assert_eq!(late.minecraft, "1.12.2");
    assert_eq!(late.processors(Side::Client).len(), 0);

    let mut newer: Value = serde_json::from_str(known).unwrap();
    newer["spec"] = 2.into();
    for other in [newer, json!({"install": {"minecraft": "1.7.10"}})] {
        let refused = parse_profile(Maker::Forge, other.to_string().as_bytes()).unwrap_err();
        assert_eq!(
            refused.sentence(),
            "This Forge version needs a newer Prism Rust."
        );
    }
    let damaged = parse_profile(Maker::Forge, b"<html>").unwrap_err();
    assert_eq!(damaged.kind(), ErrorKind::Corrupted);
}

#[test]
fn every_recorded_installer_is_understood() {
    for (profile, version, game, id) in [
        (
            fixture!("forge-1.13.2-25.0.223/install_profile.json"),
            fixture!("forge-1.13.2-25.0.223/version.json"),
            "1.13.2",
            "1.13.2-forge-25.0.223",
        ),
        (
            fixture!("forge-1.14.4-28.2.26/install_profile.json"),
            fixture!("forge-1.14.4-28.2.26/version.json"),
            "1.14.4",
            "1.14.4-forge-28.2.26",
        ),
        (
            fixture!("forge-1.16.5-36.2.34/install_profile.json"),
            fixture!("forge-1.16.5-36.2.34/version.json"),
            "1.16.5",
            "1.16.5-forge-36.2.34",
        ),
        (
            fixture!("forge-1.17.1-37.1.1/install_profile.json"),
            fixture!("forge-1.17.1-37.1.1/version.json"),
            "1.17.1",
            "1.17.1-forge-37.1.1",
        ),
        (
            fixture!("forge-1.18.2-40.3.0/install_profile.json"),
            fixture!("forge-1.18.2-40.3.0/version.json"),
            "1.18.2",
            "1.18.2-forge-40.3.0",
        ),
        (
            fixture!("neoforge-1.20.1-47.1.106/install_profile.json"),
            fixture!("neoforge-1.20.1-47.1.106/version.json"),
            "1.20.1",
            "1.20.1-forge-47.1.106",
        ),
        (
            fixture!("neoforge-21.1.268/install_profile.json"),
            fixture!("neoforge-21.1.268/version.json"),
            "1.21.1",
            "neoforge-21.1.268",
        ),
    ] {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("installer.jar");
        let lists = [("install_profile.json", profile), ("version.json", version)];
        fs::write(&file, jar(&lists)).unwrap();
        let sha1 = sha1_of(&file).unwrap();
        let installer = installer::read(Maker::NeoForge, file, sha1).unwrap();
        installer.check_game(game).unwrap();
        assert_eq!(installer.version.id, id);
        let refused = installer.check_game("1.20.4").unwrap_err();
        assert_eq!(
            refused.sentence(),
            "NeoForge sent a profile for another Minecraft version."
        );
    }
}

fn jar(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, text) in entries {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn on_linux() -> RuleContext {
    RuleContext {
        platform: Platform {
            os: Os::Linux,
            arch: Arch::X86_64,
        },
        os_version: String::new(),
        features: Features::default(),
    }
}

/// A library whose file has to be these bytes.
fn library(name: &str, url: &str, body: &str) -> Value {
    json!({"name": format!("a:{name}:1"), "downloads": {"artifact": {
        "path": format!("a/{name}/1/{name}-1.jar"), "url": url,
        "sha1": sha1_in(body.as_bytes()), "size": body.len()}}})
}

/// Puts the libraries of an installer that brings these files along in `maven/`. The profile lists
/// one library itself, and its processors need the others.
async fn put(
    served: &Served,
    libraries: Vec<Value>,
    copies: &[(&str, &str)],
) -> Result<Sources, Error> {
    let version = json!({"id": "26.9-forge-70.0.1", "inheritsFrom": "26.9", "mainClass": "a.Main",
        "libraries": [libraries[0]]});
    let profile = json!({"spec": 1, "minecraft": "26.9", "json": "/version.json",
        "libraries": libraries, "data": {},
        "processors": [{"jar": "a:tool:1", "classpath": [], "args": []}]});
    put_all(served, &profile, &version, copies).await
}

/// Puts what both lists of an installer name.
async fn put_all(
    served: &Served,
    profile: &Value,
    version: &Value,
    copies: &[(&str, &str)],
) -> Result<Sources, Error> {
    let (profile, version) = (profile.to_string(), version.to_string());
    let mut entries = vec![
        ("install_profile.json", &*profile),
        ("version.json", &version),
    ];
    entries.extend_from_slice(copies);
    put_from(served.client(), served.paths(), 4, &entries).await
}

/// Puts what the installer with these entries lists, with so many downloads at once.
async fn put_from(
    client: Client,
    paths: DataPaths,
    concurrency: u8,
    entries: &[(&str, &str)],
) -> Result<Sources, Error> {
    let file = paths.root.join("installer.jar");
    fs::write(&file, jar(entries)).unwrap();
    let sha1 = sha1_of(&file).unwrap();
    let installer = Arc::new(installer::read(Maker::Forge, file, sha1)?);
    let job = spawn_job(&Handle::current(), move |ctx| async move {
        let rule_ctx = on_linux();
        let libraries = Libraries {
            side: Side::Client,
            rule_ctx: &rule_ctx,
            folder: &paths.libraries(),
        };
        let mut options = DownloadOptions::new(&paths, concurrency);
        options.retry_delays = vec![Duration::from_millis(1); 3];
        libraries.put(&installer, &client, &options, &ctx).await
    });
    job.wait().await
}

const MAVEN: &str = "https://maven.minecraftforge.net";

#[tokio::test]
async fn a_library_comes_from_the_folder_the_installer_or_a_server() {
    let served = Served::new().await;
    let folder = served.paths().libraries();
    let file = |name: &str| inside(&folder, &format!("a/{name}/1/{name}-1.jar"));
    for (name, body) in [("there", "there"), ("damaged", "changed")] {
        make_parent(&file(name)).unwrap();
        fs::write(file(name), body).unwrap();
    }
    for name in ["served", "spoilt"] {
        served
            .serve(&format!("/maven.minecraftforge.net/{name}.jar"), name)
            .await;
    }
    let from = |name: &str| format!("{MAVEN}/{name}.jar");
    let sources = put(
        &served,
        vec![
            library("served", &from("served"), "served"),
            library("there", &from("there"), "there"),
            library("copied", &from("copied"), "copied"),
            library("only", "", "only"),
            library("damaged", &from("damaged"), "damaged"),
            library("spoilt", &from("spoilt"), "spoilt"),
            library("made", "", "made"),
        ],
        &[
            ("maven/a/copied/1/copied-1.jar", "copied"),
            ("maven/a/only/1/only-1.jar", "only"),
            ("maven/a/damaged/1/damaged-1.jar", "damaged"),
            // Not what the list says, so it is downloaded.
            ("maven/a/spoilt/1/spoilt-1.jar", "another"),
        ],
    )
    .await
    .unwrap();
    for name in ["served", "there", "copied", "only", "damaged", "spoilt"] {
        assert_eq!(fs::read_to_string(file(name)).unwrap(), name);
        assert!(sources.brought.contains(&file(name)), "{name}");
    }
    let unlisted: Vec<&str> = sources.unlisted.iter().map(|file| &*file.path).collect();
    assert_eq!(unlisted, ["a/made/1/made-1.jar"]);
    assert_eq!(sources.brought.len(), 6);
    assert!(!file("made").exists());
    let mut asked = served.asked().await;
    asked.sort();
    assert_eq!(
        asked,
        [
            "/maven.minecraftforge.net/served.jar",
            "/maven.minecraftforge.net/spoilt.jar"
        ]
    );
}

/// Makes each file its library's name, with that text's checksum in the lists, and serves the ones
/// that have an address. Returns where they are.
async fn serve_by_name(served: &Served, lists: [&mut Value; 2]) -> BTreeSet<String> {
    let mut on_servers = BTreeSet::new();
    for list in lists {
        for library in list["libraries"].as_array_mut().unwrap() {
            let name = library["name"].as_str().unwrap().to_owned();
            let artifact = &mut library["downloads"]["artifact"];
            artifact["sha1"] = sha1_in(name.as_bytes()).into();
            artifact["size"] = name.len().into();
            let at = artifact["url"].as_str().unwrap().strip_prefix("https:/");
            if let Some(at) = at
                && on_servers.insert(at.to_owned())
            {
                served.serve(at, name).await;
            }
        }
    }
    on_servers
}

#[tokio::test]
async fn forge_1_16_5_brings_its_own_two_jars_and_a_server_has_the_others() {
    let served = Served::new().await;
    let parsed = |list: &str| -> Value { serde_json::from_str(list).unwrap() };
    let mut profile = parsed(fixture!("forge-1.16.5-36.2.34/install_profile.json"));
    let mut version = parsed(fixture!("forge-1.16.5-36.2.34/version.json"));
    let on_servers = serve_by_name(&served, [&mut profile, &mut version]).await;
    let own = "net/minecraftforge/forge/1.16.5-36.2.34/forge-1.16.5-36.2.34";
    let (main, universal) = (format!("{own}.jar"), format!("{own}-universal.jar"));
    let main_name = "net.minecraftforge:forge:1.16.5-36.2.34";
    let universal_name = "net.minecraftforge:forge:1.16.5-36.2.34:universal";
    let copies = [
        (&*format!("maven/{main}"), main_name),
        (&*format!("maven/{universal}"), universal_name),
    ];
    let sources = put_all(&served, &profile, &version, &copies).await.unwrap();
    assert_eq!(sources.unlisted, [], "no processor makes a listed one");
    let asked = served.asked().await;
    assert_eq!(asked.into_iter().collect::<BTreeSet<_>>(), on_servers);
    let folder = served.paths().libraries();
    for (file, name) in [(main, main_name), (universal, universal_name)] {
        assert_eq!(fs::read_to_string(inside(&folder, &file)).unwrap(), name);
    }
}

#[tokio::test]
async fn a_damaged_copy_that_no_server_has_stops_the_install() {
    let served = Served::new().await;
    let only = vec![library("only", "", "only")];
    let copies = [("maven/a/only/1/only-1.jar", "another")];
    let err = put(&served, only, &copies).await.unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Corrupted);
    let file = "a/only/1/only-1.jar";
    assert!(!inside(&served.paths().libraries(), file).exists());
}

async fn fetch(served: &Served, verify: Verify) -> Result<Option<Hash>, Error> {
    let (client, paths) = (served.client(), served.paths());
    let job = spawn_job(&Handle::current(), move |ctx| async move {
        let artifact = ("forge", "26.9-70.0.1".to_owned());
        let place = place(Maker::Forge, &artifact, &paths)?;
        let mut options = DownloadOptions::new(&paths, 4);
        options.retry_delays = vec![Duration::from_millis(1); 3];
        options.verify = verify;
        let fetched = place.fetch(&client, &options, &ctx).await?;
        Ok(fetched.map(|installer| installer.sha1))
    });
    job.wait().await
}

#[tokio::test]
async fn an_installer_is_checked_kept_and_not_asked_for_again() {
    let version = r#"{"id": "26.9-forge-70.0.1", "mainClass": "a.Main", "libraries": []}"#;
    let profile = r#"{"spec": 1, "minecraft": "26.9", "json": "/version.json", "libraries": [],
        "data": {}, "processors": []}"#;
    let own = |note: &str| {
        let lists = [("install_profile.json", profile), ("version.json", version)];
        jar(&[&lists[..], &[("note", note)]].concat())
    };
    let served = Served::new().await;
    assert_eq!(fetch(&served, Verify::Quick).await.unwrap(), None, "a 404");
    served.asked().await;

    let first = own("first");
    let sha1_file = format!("{INSTALLER}.sha1");
    served.serve(INSTALLER, first.clone()).await;
    served.serve(&sha1_file, sha1_in(b"other bytes")).await;
    let refused = fetch(&served, Verify::Quick).await.unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Corrupted);
    served.asked().await;

    let place = "net/minecraftforge/forge/26.9-70.0.1/forge-26.9-70.0.1-installer.jar";
    let file = inside(&served.paths().libraries(), place);
    assert!(!file.exists());
    fs::remove_file(file.with_file_name("forge-26.9-70.0.1-installer.jar.sha1")).unwrap();
    served.serve(INSTALLER, first.clone()).await;
    served.serve(&sha1_file, sha1_in(&first)).await;
    let known = Hash::from_hex(&sha1_in(&first));
    assert_eq!(fetch(&served, Verify::Quick).await.unwrap(), known);
    assert_eq!(fs::read(&file).unwrap(), first);
    assert_eq!(served.asked().await.len(), 2);
    assert_eq!(fetch(&served, Verify::Quick).await.unwrap(), known);
    assert_eq!(served.asked().await, Vec::<String>::new());

    // Another one under the same name: a repair asks.
    let second = own("second");
    served.serve(INSTALLER, second.clone()).await;
    served.serve(&sha1_file, sha1_in(&second)).await;
    let known = Hash::from_hex(&sha1_in(&second));
    assert_eq!(fetch(&served, Verify::Full).await.unwrap(), known);
}

#[test]
fn a_program_that_prints_runs_in_the_java_with_a_console() {
    let bin = Path::new("runtime").join("bin");
    assert_eq!(with_console(&bin.join("javaw.exe")), bin.join("java.exe"));
    assert_eq!(with_console(&bin.join("java")), bin.join("java"));
}

/// Asks the real lists once.
#[tokio::test]
#[ignore = "talks to Forge's and NeoForge's servers"]
async fn live_forge_lists() {
    let folder = tempfile::tempdir().unwrap();
    let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
    paths.ensure().unwrap();
    let endpoints = Endpoints::live().unwrap();
    let client = Client::new(endpoints, &user_agent(None), ClientOptions::default()).unwrap();
    for kind in [LoaderKind::Forge, LoaderKind::NeoForge] {
        for game in ["1.20.1", "26.4.1"] {
            let listed = loader_versions(kind, game, &client, &paths).await.unwrap();
            assert!(!listed.is_empty(), "{kind:?} {game}");
            writeln!(
                std::io::stderr(),
                "{} for {game}: {} versions, {} recommended",
                kind.name(),
                listed.len(),
                recommended(&listed)
            )
            .unwrap();
        }
    }
}

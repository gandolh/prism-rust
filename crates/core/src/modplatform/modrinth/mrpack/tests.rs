//! Packs made here, installed from a stand-in for Modrinth on this computer.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::time::Duration;

use serde_json::{Value, json};
use sha2::{Digest, Sha512};
use wiremock::matchers::path as at;
use wiremock::{Mock, MockServer, ResponseTemplate};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::super::api::{Kind, Search, SearchPage};
use super::*;
use crate::build_info::user_agent;
use crate::endpoints::Endpoints;
use crate::loader::support;
use crate::net::client::{Client, ClientOptions};

const MANIFEST: &str = include_str!("../../../../tests/fixtures/version_manifest_v2.json");
const SEARCH: &str = include_str!("../../../../tests/fixtures/modrinth/search-modpacks.json");
const VERSIONS: &str =
    include_str!("../../../../tests/fixtures/modrinth/versions-old-school-minecraft.json");
const MANIFEST_PATH: &str = "/piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const CDN: &str = "https://cdn.modrinth.com/data";

/// A data folder of its own, and the stand-in.
struct Depot {
    server: MockServer,
    paths: DataPaths,
    store: Arc<InstallationStore>,
    installer: Arc<PackInstaller>,
    folder: TempDir,
}

impl Depot {
    async fn new() -> Self {
        Self::with(support).await
    }

    async fn with(support: Support) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(folder.path().join("data"))).unwrap();
        paths.ensure().unwrap();
        let server = MockServer::start().await;
        let store = Arc::new(InstallationStore::new(&paths));
        let endpoints = Endpoints::mock(&server.uri()).unwrap();
        let options = ClientOptions {
            retry_delays: vec![Duration::from_millis(1); 3],
            ..ClientOptions::default()
        };
        let client = Client::new(endpoints, &user_agent(None), options).unwrap();
        let modrinth = Arc::new(Modrinth::new(client, &paths));
        let installer = PackInstaller::new(modrinth, Arc::clone(&store), &paths, support);
        let depot = Self {
            server,
            paths,
            store,
            installer: Arc::new(installer),
            folder,
        };
        depot.serve(MANIFEST_PATH, MANIFEST.as_bytes()).await;
        depot
    }

    async fn serve(&self, path: &str, bytes: &[u8]) {
        let answer = ResponseTemplate::new(200).set_body_bytes(bytes);
        self.answer(path, answer).await;
    }

    async fn answer(&self, path: &str, answer: ResponseTemplate) {
        let mock = Mock::given(at(path)).respond_with(answer);
        mock.mount(&self.server).await;
    }

    /// Serves these at the address [`file`] gives them.
    async fn serve_files(&self, files: &[(&str, &str)]) {
        for (path, text) in files {
            let own = format!("/cdn.modrinth.com/data/{}", path.replace(['/', ' '], "-"));
            self.serve(&own, text.as_bytes()).await;
        }
    }

    /// A pack in a file of the player's.
    fn save(&self, pack: &[u8]) -> PathBuf {
        let file = self.folder.path().join("mine.mrpack");
        fs::write(&file, pack).unwrap();
        file
    }

    async fn open(&self, pack: &[u8]) -> Result<Pack, Error> {
        self.installer.open(self.save(pack)).await
    }

    /// The sentence the player reads instead of a question.
    async fn refusal(&self, pack: &[u8]) -> String {
        self.open(pack).await.unwrap_err().sentence().to_owned()
    }

    fn options(&self) -> DownloadOptions {
        DownloadOptions {
            retry_delays: vec![Duration::from_millis(1); 3],
            ..DownloadOptions::new(&self.paths, 1)
        }
    }

    fn start(&self, pack: Pack, choices: Choices) -> JobHandle<Installation> {
        let handle = Handle::current();
        self.installer
            .install(pack, choices, self.options(), &handle)
    }

    async fn install_with(&self, pack: &[u8], choices: Choices) -> Result<Installation, Error> {
        let pack = self.open(pack).await?;
        self.start(pack, choices).wait().await
    }

    async fn install(&self, pack: &[u8]) -> Result<Installation, Error> {
        self.install_with(pack, Choices::default()).await
    }

    async fn fetch(&self, version: Version) -> Result<Pack, Error> {
        let job = self
            .installer
            .fetch(version, self.options(), &Handle::current());
        job.wait().await
    }

    /// Every file in the game folder with what it holds. A folder without any is there too.
    fn files(&self, installation: &Installation) -> BTreeMap<String, String> {
        fn read(folder: &Path, start: &str, found: &mut BTreeMap<String, String>) {
            for entry in fs::read_dir(folder).unwrap() {
                let entry = entry.unwrap();
                let name = format!("{start}{}", entry.file_name().to_str().unwrap());
                if entry.file_type().unwrap().is_dir() {
                    let before = found.len();
                    read(&entry.path(), &format!("{name}/"), found);
                    if found.len() == before {
                        found.insert(format!("{name}/"), String::new());
                    }
                } else {
                    found.insert(name, fs::read_to_string(entry.path()).unwrap());
                }
            }
        }
        let mut found = BTreeMap::new();
        read(&self.store.game_folder(&installation.id), "", &mut found);
        found
    }

    /// What there is of installations, finished or not, and of downloads.
    fn left(&self) -> Vec<String> {
        let folders = [self.paths.installations(), self.paths.cache_partial()];
        let names = folders.iter().flat_map(|folder| {
            let entries = fs::read_dir(folder).into_iter().flatten();
            entries.map(|entry| entry.unwrap().file_name().into_string().unwrap())
        });
        names.collect()
    }

    /// The paths that were asked for, but for Mojang's list of versions.
    async fn asked(&self) -> Vec<String> {
        let all = self.server.received_requests().await.unwrap();
        let paths = all.iter().map(|request| request.url.path().to_owned());
        paths.filter(|path| path != MANIFEST_PATH).collect()
    }
}

fn sha512(bytes: &[u8]) -> String {
    Hash::Sha512(Sha512::digest(bytes).into()).to_string()
}

/// A file as a pack's index names it, at the usual place.
fn file(path: &str, text: &str) -> Value {
    json!({
        "path": path,
        "hashes": { "sha1": "", "sha512": sha512(text.as_bytes()) },
        "downloads": [format!("{CDN}/{}", path.replace(['/', ' '], "-"))],
        "fileSize": text.len(),
    })
}

fn file_for(client: &str, path: &str, text: &str) -> Value {
    let mut file = file(path, text);
    file["env"] = json!({ "client": client, "server": "required" });
    file
}

fn index(files: &[Value]) -> Value {
    json!({
        "formatVersion": 1,
        "game": "minecraft",
        "versionId": "1.0",
        "name": "Lamps and more",
        "files": files,
        "dependencies": { "minecraft": "1.21.1", "fabric-loader": "0.16.10" },
    })
}

fn needing(dependencies: Value) -> Value {
    let mut index = index(&[]);
    index["dependencies"] = dependencies;
    index
}

fn zip_of(files: &[(&str, &str)]) -> ZipWriter<Cursor<Vec<u8>>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in files {
        if name.ends_with('/') {
            zip.add_directory(*name, SimpleFileOptions::default())
                .unwrap();
        } else {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
    }
    zip
}

fn finished(zip: ZipWriter<Cursor<Vec<u8>>>) -> Vec<u8> {
    zip.finish().unwrap().into_inner()
}

/// An `.mrpack` file with this index and these files in it.
fn pack(index: &Value, held: &[(&str, &str)]) -> Vec<u8> {
    let index = index.to_string();
    let files = [&[(INDEX, &*index)], held].concat();
    finished(zip_of(&files))
}

fn map(files: &[(&str, &str)]) -> BTreeMap<String, String> {
    let files = files.iter();
    files
        .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
        .collect()
}

/// A pack's version on Modrinth, with its file.
fn version(name: &str, pack: &[u8]) -> Value {
    json!({
        "id": "V1", "project_id": "P1", "version_number": "1.0", "version_type": "release",
        "date_published": "2026-01-10T10:00:00Z",
        "loaders": ["fabric"], "game_versions": ["1.21.1"],
        "files": [{
            "url": format!("{CDN}/pack"), "filename": name, "primary": true,
            "size": pack.len(), "hashes": { "sha512": sha512(pack) },
        }],
    })
}

fn parsed<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

#[tokio::test]
async fn a_pack_becomes_an_installation() {
    let depot = Depot::new().await;
    let lamps = ("mods/lamps.jar", "lamps");
    let extra = ("mods/extra.jar", "extra");
    let index = index(&[
        file(lamps.0, lamps.1),
        file_for("unsupported", "mods/server.jar", "server"),
        file_for("optional", extra.0, extra.1),
        file_for("required", "resourcepacks/Dark mode.zip", "dark"),
    ]);
    let dark = ("resourcepacks/Dark mode.zip", "dark");
    depot.serve_files(&[lamps, extra, dark]).await;
    let pack = pack(
        &index,
        &[
            ("client-overrides/config/b.txt", "the client's"),
            ("overrides/", ""),
            ("overrides/config/a.txt", "everybody's"),
            ("overrides/config/b.txt", "everybody's"),
            ("overrides/saves/", ""),
            ("overrides/mods/own.jar", "own"),
            ("server-overrides/config/a.txt", "the server's"),
            ("readme.txt", "hello"),
        ],
    );
    let made = depot.install(&pack).await.unwrap();
    let mut expected = map(&[
        lamps,
        dark,
        ("config/a.txt", "everybody's"),
        ("config/b.txt", "the client's"),
        ("mods/own.jar", "own"),
        ("saves/", ""),
    ]);
    assert_eq!(depot.files(&made), expected);
    let toml = fs::read_to_string(depot.store.folder(&made.id).join("installation.toml"));
    assert_eq!(
        toml.unwrap(),
        "format_version = 1\nname = \"Lamps and more\"\n\n\
         [[components]]\nuid = \"net.minecraft\"\nversion = \"1.21.1\"\n\n\
         [[components]]\nuid = \"net.fabricmc.fabric-loader\"\nversion = \"0.16.10\"\n"
    );
    assert_eq!(depot.store.get(&made.id).await.unwrap(), made);
    assert_eq!(depot.left(), [&*made.id]);

    // The same with the optional file, which nobody asked for before.
    let asked = |asked: Vec<String>| {
        let found = asked.iter().filter(|path| path.ends_with("mods-extra.jar"));
        found.count()
    };
    assert_eq!(asked(depot.asked().await), 0);
    let choices = Choices {
        optional: vec![extra.0.to_owned()],
        ..Choices::default()
    };
    let second = depot.install_with(&pack, choices).await.unwrap();
    expected.extend(map(&[extra]));
    assert_eq!(depot.files(&second), expected);
    assert_eq!(second.name, "Lamps and more (2)");
    assert_eq!(asked(depot.asked().await), 1);
    // The files cache had the rest.
    assert_eq!(depot.asked().await.len(), 3);
    let third = depot.install(&pack).await.unwrap();
    assert_eq!(third.name, "Lamps and more (3)");

    let choices = Choices {
        optional: vec!["mods/server.jar".to_owned()],
        ..Choices::default()
    };
    let failed = depot.install_with(&pack, choices).await.unwrap_err();
    assert_eq!(
        failed.sentence(),
        "This modpack has no optional file mods/server.jar."
    );
}

#[tokio::test]
async fn a_path_that_leads_out_of_the_game_folder_is_refused() {
    let depot = Depot::new().await;
    let sentence = |path: &str| {
        format!("This modpack tries to write outside its folder ({path}). Nothing was installed.")
    };
    for path in [
        "../x",
        "/x",
        "\\x",
        "C:/x",
        "mods/../../x",
        "mods\\..\\x",
        "mods/./x",
        "mods//x",
        "mods/CON.jar",
        "nul/x",
        "mods/com1",
        "mods/a.jar.",
        "mods /x",
        "",
    ] {
        let named = pack(&index(&[file(path, "x")]), &[]);
        assert_eq!(depot.refusal(&named).await, sentence(path));
        // One for a server alone is no better.
        let server = pack(&index(&[file_for("unsupported", path, "x")]), &[]);
        assert_eq!(depot.refusal(&server).await, sentence(path));
        if path.is_empty() {
            continue;
        }
        for layer in OVERRIDES {
            let held = format!("{layer}{path}");
            let holds = pack(&index(&[]), &[(&held, "x")]);
            assert_eq!(depot.refusal(&holds).await, sentence(&held));
        }
    }
    let other_slash = pack(&index(&[]), &[("overrides\\config\\x", "x")]);
    let words = sentence("overrides\\config\\x");
    assert_eq!(depot.refusal(&other_slash).await, words);
    assert_eq!(depot.left(), [""; 0]);

    let fine = ["mods/a..b.jar", "config/CONfig.txt", ".hidden/x"];
    for path in fine {
        let named = pack(
            &index(&[file(path, "x")]),
            &[(&format!("overrides/{path}"), "x")],
        );
        depot.open(&named).await.unwrap();
    }
}

/// With the link made, the file after it would land where it leads.
#[tokio::test]
async fn a_link_in_a_pack_is_left_out() {
    let depot = Depot::new().await;
    let elsewhere = depot.folder.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let index = index(&[]).to_string();
    let mut zip = zip_of(&[(INDEX, &index)]);
    let options = SimpleFileOptions::default();
    let target = elsewhere.to_str().unwrap();
    zip.add_symlink("overrides/config", target, options)
        .unwrap();
    zip.start_file("overrides/config/a.txt", options).unwrap();
    zip.write_all(b"a").unwrap();
    let made = depot.install(&finished(zip)).await.unwrap();
    assert_eq!(depot.files(&made), map(&[("config/a.txt", "a")]));
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
}

#[tokio::test]
async fn a_packs_dependencies_are_the_game_and_one_loader() {
    let depot = Depot::new().await;
    for (key, version, expected) in [
        ("fabric-loader", "0.16.10", (LoaderKind::Fabric, "0.16.10")),
        ("quilt-loader", "0.30.1", (LoaderKind::Quilt, "0.30.1")),
        ("forge", "1.20.1-47.2.0", (LoaderKind::Forge, "47.2.0")),
        ("forge", "47.2.0", (LoaderKind::Forge, "47.2.0")),
        ("neoforge", "47.1.106", (LoaderKind::NeoForge, "47.1.106")),
    ] {
        let index = needing(json!({ "minecraft": "1.20.1", key: version }));
        let plan = depot.open(&pack(&index, &[])).await.unwrap().plan;
        let (kind, version) = expected;
        assert_eq!(plan.loader, Some((kind, version.to_owned())));
        assert_eq!(plan.minecraft, "1.20.1");
    }
    let plain = pack(&needing(json!({ "minecraft": "1.20.1" })), &[]);
    let made = depot.install(&plain).await.unwrap();
    assert_eq!((made.minecraft(), made.loader()), ("1.20.1", None));

    for (dependencies, words) in [
        (
            json!({ "minecraft": "1.21.1", "liteloader": "1" }),
            "This modpack needs something called \"liteloader\", which Prism Rust doesn't know.",
        ),
        (
            json!({ "minecraft": "1.21.1", "fabric-loader": "1", "quilt-loader": "1" }),
            "This modpack asks for two mod loaders, fabric-loader and quilt-loader. An installation \
             has one.",
        ),
        (
            json!({ "minecraft": "1.6.4" }),
            "This modpack is for Minecraft 1.6.4, which Prism Rust doesn't support.",
        ),
        (
            json!({ "minecraft": "../9.9" }),
            "This modpack is for Minecraft ../9.9, which Prism Rust doesn't support.",
        ),
        (json!({ "fabric-loader": "1" }), UNREADABLE),
        (
            json!({ "minecraft": "1.21.1", "fabric-loader": "../../x" }),
            UNREADABLE,
        ),
    ] {
        let pack = pack(&needing(dependencies), &[]);
        assert_eq!(depot.refusal(&pack).await, words);
    }
}

#[tokio::test]
async fn what_isnt_a_pack_is_refused() {
    let depot = Depot::new().await;
    let words = "This file isn't a Modrinth modpack Prism Rust can read.";
    let changed = |key: &str, value: Value| {
        let mut index = index(&[file("mods/a.jar", "a")]);
        index[key] = value;
        pack(&index, &[])
    };
    let with_file = |key: &str, value: Value| {
        let mut file = file("mods/a.jar", "a");
        file[key] = value;
        pack(&index(&[file]), &[])
    };
    for bytes in [
        b"no archive".to_vec(),
        finished(zip_of(&[("manifest.json", "{}")])),
        finished(zip_of(&[(INDEX, "{")])),
        changed("formatVersion", json!(2)),
        changed("game", json!("chess")),
        changed("name", json!(" ")),
        with_file("downloads", json!([])),
        with_file("downloads", json!(["file:///etc/hosts"])),
        with_file("hashes", json!({ "sha1": "a", "sha512": "b" })),
    ] {
        assert_eq!(depot.refusal(&bytes).await, words);
    }
    let gone = depot.installer.open(depot.folder.path().join("gone")).await;
    assert_eq!(gone.unwrap_err().kind(), ErrorKind::Other);
}

#[tokio::test]
async fn another_host_is_asked_only_after_a_yes() {
    let depot = Depot::new().await;
    let base = depot.server.uri();
    let mut foreign = file("mods/lamps.jar", "lamps");
    foreign["downloads"] = json!([
        "https://mods.example/lamps.jar",
        format!("{base}/lamps.jar")
    ]);
    let mut extra = file_for("optional", "mods/extra.jar", "extra");
    extra["downloads"] = json!(["https://extra.example/extra.jar"]);
    let usual = USUAL_HOSTS.map(|host| format!("https://{host}/a.jar"));
    let mut known = file("mods/a.jar", "a");
    known["downloads"] = json!(usual);
    let bytes = pack(&index(&[known, foreign, extra]), &[]);
    let plan = depot.open(&bytes).await.unwrap().plan;
    let hosts = plan.foreign_hosts(&[]);
    assert_eq!(hosts, ["127.0.0.1", "mods.example"]);
    assert_eq!(
        plan.foreign_hosts(&["mods/extra.jar".to_owned()]),
        ["127.0.0.1", "extra.example", "mods.example"]
    );

    let question = "This modpack wants to download files from 127.0.0.1 and mods.example, which \
         aren't Modrinth's usual places. Download them anyway?";
    assert_eq!(PackPlan::hosts_question(&hosts), question);
    assert_eq!(
        depot.install(&bytes).await.unwrap_err().sentence(),
        question
    );
    let choices = Choices {
        hosts: vec!["127.0.0.1".to_owned()],
        ..Choices::default()
    };
    let failed = depot.install_with(&bytes, choices).await.unwrap_err();
    let one = question.replace("127.0.0.1 and ", "");
    assert_eq!(failed.sentence(), one);
    assert_eq!(depot.asked().await, [""; 0]);
    assert_eq!(depot.left(), [""; 0]);

    // The stand-in is itself such a host.
    let mut foreign = file("mods/lamps.jar", "lamps");
    foreign["downloads"] = json!([format!("{base}/lamps.jar")]);
    depot.serve("/lamps.jar", b"lamps").await;
    let choices = Choices {
        hosts: vec!["127.0.0.1".to_owned()],
        ..Choices::default()
    };
    let bytes = pack(&index(&[foreign]), &[]);
    let made = depot.install_with(&bytes, choices).await.unwrap();
    assert_eq!(depot.files(&made), map(&[("mods/lamps.jar", "lamps")]));
}

#[tokio::test]
async fn a_file_comes_from_the_first_mirror_that_has_it() {
    let depot = Depot::new().await;
    let mut lamps = file("mods/lamps.jar", "lamps");
    let mirrors = ["gone", "here", "never"].map(|name| format!("{CDN}/{name}"));
    lamps["downloads"] = json!(mirrors);
    depot.serve("/cdn.modrinth.com/data/here", b"lamps").await;
    let made = depot.install(&pack(&index(&[lamps]), &[])).await.unwrap();
    assert_eq!(depot.files(&made), map(&[("mods/lamps.jar", "lamps")]));
    let asked = depot.asked().await;
    let asked: Vec<&str> = asked.iter().filter_map(|path| path.get(23..)).collect();
    assert_eq!(asked, ["gone", "here"]);
}

#[tokio::test]
async fn a_damaged_file_leaves_no_installation() {
    let depot = Depot::new().await;
    let files = [("mods/a.jar", "a"), ("mods/lamps.jar", "lamps")];
    depot.serve_files(&files).await;
    let good = file(files[0].0, files[0].1);
    let mut other = file(files[1].0, "LAMPS");
    let mut longer = file(files[1].0, files[1].1);
    longer["fileSize"] = json!(6);
    other["fileSize"] = json!(5);
    for bad in [other, longer] {
        let bytes = pack(&index(&[good.clone(), bad]), &[("overrides/x", "x")]);
        let failed = depot.install(&bytes).await.unwrap_err();
        assert_eq!(
            failed.sentence(),
            "A file in this modpack didn't match its checksum (mods/lamps.jar). Nothing was \
             installed. Try again."
        );
        assert_eq!(depot.left(), [""; 0]);
    }
}

#[tokio::test]
async fn a_cancelled_install_leaves_nothing() {
    let depot = Depot::new().await;
    depot.serve_files(&[("mods/a.jar", "a")]).await;
    let late = ResponseTemplate::new(200).set_body_string("b");
    let late = late.set_delay(Duration::from_secs(600));
    depot
        .answer("/cdn.modrinth.com/data/mods-b.jar", late)
        .await;
    let files = [file("mods/a.jar", "a"), file("mods/b.jar", "b")];
    let pack = depot.open(&pack(&index(&files), &[])).await.unwrap();
    let job = depot.start(pack, Choices::default());
    let mut progress = job.progress.clone();
    let one_of_two = progress.wait_for(|progress| {
        (progress.stage, progress.files_done, progress.files_total) == (Stage::Downloading, 1, 2)
    });
    one_of_two.await.unwrap();
    assert_eq!(depot.left().len(), 1, "it is being built");
    assert_eq!(depot.store.list().await.unwrap(), [], "and isn't listed");
    job.cancel.cancel();
    assert_eq!(job.wait().await.unwrap_err().kind(), ErrorKind::Cancelled);
    assert_eq!(depot.left(), [""; 0]);
}

/// Nothing is downloaded for it, so the cancel is seen while the pack's own files are copied.
#[tokio::test]
async fn a_cancel_while_copying_leaves_nothing() {
    let depot = Depot::new().await;
    let pack = pack(&index(&[]), &[("overrides/x", "x")]);
    let pack = depot.open(&pack).await.unwrap();
    let job = depot.start(pack, Choices::default());
    // This test has one thread, so the job hasn't begun.
    job.cancel.cancel();
    assert_eq!(job.wait().await.unwrap_err().kind(), ErrorKind::Cancelled);
    assert_eq!(depot.left(), [""; 0]);
}

#[tokio::test]
async fn a_loader_this_build_doesnt_install_stops_before_any_download() {
    let depot = Depot::with(|_, _, _| LoaderSupport::NotYet).await;
    let words = "This modpack needs Forge for Minecraft 1.12.2, which this version of Prism Rust \
         can't install yet.";
    let index = needing(json!({ "minecraft": "1.12.2", "forge": "14.23.5.2860" }));
    let bytes = pack(&index, &[]);
    assert_eq!(depot.refusal(&bytes).await, words);

    let mut version = version("x.mrpack", &bytes);
    version["loaders"] = json!(["forge"]);
    version["game_versions"] = json!(["1.12.2"]);
    let failed = depot.fetch(parsed(version)).await.unwrap_err();
    assert_eq!(failed.sentence(), words);
    assert_eq!(depot.asked().await, [""; 0]);
    assert!(!depot.paths.installations().exists());
}

#[tokio::test]
async fn one_pair_of_game_and_loader_that_works_is_enough() {
    let manifest: VersionManifest = serde_json::from_str(MANIFEST).unwrap();
    let only_new_fabric: Support = |kind, side, game| match (kind, side, &*game.id) {
        (LoaderKind::Fabric, Side::Client, "1.21.1") => LoaderSupport::Yes,
        _ => LoaderSupport::NotYet,
    };
    let check = |loaders: &[&str], games: &[&str]| {
        let mut version = version("x.mrpack", b"");
        version["loaders"] = json!(loaders);
        version["game_versions"] = json!(games);
        let checked = check_version(&parsed(version), &manifest, only_new_fabric);
        checked.map_err(|err| err.sentence().to_owned())
    };
    assert_eq!(
        check(&["forge", "fabric"], &["1.6.4", "1.20.1", "1.21.1"]),
        Ok(())
    );
    assert_eq!(check(&[], &["1.20.1"]), Ok(()));
    assert_eq!(
        check(&["modloader"], &["1.21.1"]).unwrap_err(),
        "This modpack needs something called \"modloader\", which Prism Rust doesn't know."
    );
    assert_eq!(
        check(&["fabric"], &["1.6.4"]).unwrap_err(),
        "This modpack is for Minecraft 1.6.4, which Prism Rust doesn't support."
    );
}

/// A `:` in a file's name would write into a hidden part of another file on Windows.
#[tokio::test]
async fn a_pack_from_modrinth_never_takes_its_name_there() {
    let depot = Depot::new().await;
    let lamps = ("mods/lamps.jar", "lamps");
    depot.serve_files(&[lamps]).await;
    let bytes = pack(&index(&[file(lamps.0, lamps.1)]), &[("overrides/x", "x")]);
    depot.serve("/cdn.modrinth.com/data/pack", &bytes).await;
    let bingo = version("Yet Another Bingo: Ultimate-3.0.0.mrpack", &bytes);
    let fetched = depot.fetch(parsed(bingo.clone())).await.unwrap();
    assert_eq!(fetched.file.file_name().unwrap(), "pack.mrpack");
    let made = depot.start(fetched, Choices::default()).wait();
    let expected = map(&[lamps, ("x", "x")]);
    assert_eq!(depot.files(&made.await.unwrap()), expected);
    assert_eq!(depot.left().len(), 1, "the pack's file is gone");

    // Once more: neither the pack nor its mod is asked for again.
    let fetched = depot.fetch(parsed(bingo)).await.unwrap();
    let made = depot.start(fetched, Choices::default()).wait();
    assert_eq!(depot.files(&made.await.unwrap()), expected);
    assert_eq!(depot.asked().await.len(), 2);

    let mut damaged = version("x.mrpack", &bytes);
    damaged["files"][0]["hashes"]["sha512"] = json!(sha512(b"another"));
    let failed = depot.fetch(parsed(damaged)).await.unwrap_err();
    assert_eq!(
        failed.sentence(),
        "Modrinth sent a damaged modpack. Nothing was installed. Try again."
    );
    let a_mod = depot.fetch(parsed(version("lamps.jar", &bytes))).await;
    assert_eq!(a_mod.unwrap_err().sentence(), UNREADABLE);
    assert_eq!(depot.left().len(), 2);
}

/// The files cache and the installations can share a file: it has a name in each.
#[tokio::test]
async fn an_installation_changes_no_file_of_another() {
    let depot = Depot::new().await;
    let files = [("mods/lamps.jar", "lamps"), ("config/lamps.txt", "on")];
    depot.serve_files(&files).await;
    let index = index(&files.map(|(path, text)| file(path, text)));
    let first = depot.install(&pack(&index, &[])).await.unwrap();
    let patched = pack(&index, &[("overrides/mods/lamps.jar", "patched")]);
    let second = depot.install(&patched).await.unwrap();
    assert_eq!(depot.files(&second)["mods/lamps.jar"], "patched");
    // As the game does it, which writes into the file that is there.
    let config = depot.store.game_folder(&second.id).join("config/lamps.txt");
    fs::write(config, "off").unwrap();
    assert_eq!(depot.files(&first), map(&files));
    let third = depot.install(&pack(&index, &[])).await.unwrap();
    assert_eq!(depot.files(&third), map(&files));
}

/// Changes what the archive's own list says the unpacked size of these files is.
fn say_size(pack: &mut [u8], held: &str, size: u32) {
    const ENTRY: &[u8] = b"PK\x01\x02";
    let starts: Vec<usize> = (0..pack.len())
        .filter(|start| pack[*start..].starts_with(ENTRY))
        .filter(|start| pack[start + 46..].starts_with(held.as_bytes()))
        .collect();
    assert!(!starts.is_empty());
    for start in starts {
        pack[start + 24..start + 28].copy_from_slice(&size.to_le_bytes());
    }
}

#[tokio::test]
async fn a_pack_that_unpacks_to_far_more_is_refused() {
    let depot = Depot::new().await;
    let held = [
        ("overrides/a", "a"),
        ("overrides/b", "b"),
        ("overrides/c", "c"),
    ];
    let mut huge = pack(&index(&[]), &held);
    say_size(&mut huge, "overrides/", 3 * 1024 * 1024 * 1024);
    assert_eq!(
        depot.refusal(&huge).await,
        "This modpack holds more than 8 GB of files. Nothing was installed."
    );
    // One that holds more than it says would slip past that.
    let long = "0".repeat(100_000);
    let mut liar = pack(&index(&[]), &[("overrides/a", &long)]);
    say_size(&mut liar, "overrides/a", 10);
    let failed = depot.install(&liar).await.unwrap_err();
    assert_eq!(failed.sentence(), UNREADABLE);
    assert_eq!(depot.left(), [""; 0]);
}

#[tokio::test]
async fn the_next_start_deletes_what_a_cut_off_install_left() {
    let depot = Depot::new().await;
    delete_unfinished(&depot.paths);
    let made = depot.install(&pack(&index(&[]), &[])).await.unwrap();
    let folder = depot.paths.installations();
    fs::create_dir_all(folder.join(".pack-a1b2c3/game/mods")).unwrap();
    fs::write(folder.join(".pack-a1b2c3/game/mods/a.jar"), "a").unwrap();
    fs::create_dir(folder.join(".mine")).unwrap();
    delete_unfinished(&depot.paths);
    let mut left = depot.left();
    left.sort();
    assert_eq!(left, [".mine", &made.id]);
}

#[tokio::test]
async fn an_install_begun_after_the_leftovers_were_listed_keeps_its_folder() {
    let depot = Depot::new().await;
    let folder = depot.paths.installations();
    fs::create_dir_all(folder.join(".pack-old/game")).unwrap();
    let listed = unfinished(&depot.paths);
    fs::create_dir_all(folder.join(".pack-new/game")).unwrap();
    delete_listed(&listed);
    assert_eq!(depot.left(), [".pack-new"]);
}

#[tokio::test]
async fn a_packs_versions_start_with_the_newest_release() {
    let depot = Depot::new().await;
    let one = |id: &str, kind: &str, day: u8| {
        let mut one = version("x.mrpack", b"");
        one["id"] = json!(id);
        one["version_type"] = json!(kind);
        one["date_published"] = json!(format!("2026-01-{day}T10:00:00Z"));
        one
    };
    let all = json!([
        one("old", "release", 10),
        one("beta", "beta", 13),
        one("new", "release", 12),
    ]);
    let all = all.to_string();
    depot
        .serve("/api.modrinth.com/v2/project/lamps/version", all.as_bytes())
        .await;
    let ids = |versions: Vec<Version>| -> Vec<String> {
        versions.into_iter().map(|version| version.id).collect()
    };
    let versions = depot.installer.versions("lamps", None).await.unwrap();
    assert_eq!(ids(versions), ["new", "beta", "old"]);
    depot
        .installer
        .versions("lamps", Some("1.6.4"))
        .await
        .unwrap();

    let requests = depot.server.received_requests().await.unwrap();
    let games = requests.iter().filter_map(|request| {
        let mut pairs = request.url.query_pairs();
        let (_, games) = pairs.find(|(key, _)| key == "game_versions")?;
        Some(serde_json::from_str::<Vec<String>>(&games).unwrap())
    });
    let games: Vec<Vec<String>> = games.collect();
    let has = |game: &str| games[0].iter().any(|one| one == game);
    assert!(has("1.7.10") && has("26.4.1"), "{games:?}");
    assert!(!has("1.6.4") && !has("1.14 Pre-Release 1"), "{games:?}");
    assert_eq!(games[1], ["1.6.4"]);
}

#[test]
fn modrinths_own_answers_are_read() {
    let page: SearchPage = serde_json::from_str(SEARCH).unwrap();
    let hit = &page.hits[0];
    assert_eq!(
        (&*hit.slug, &*hit.author),
        ("fabulously-optimized", "robotkoer")
    );
    assert!(hit.versions.contains(&"1.16.5".to_owned()));
    assert!(hit.categories.contains(&"fabric".to_owned()));

    let versions: Vec<Version> = serde_json::from_str(VERSIONS).unwrap();
    let version = &versions[0];
    assert_eq!(version.version_number, "1.6");
    assert_eq!(version.loaders, ["fabric"]);
    assert_eq!(version.game_versions, ["1.21.1"]);
    assert!(version.files[0].filename.ends_with(".mrpack"));
    let manifest: VersionManifest = serde_json::from_str(MANIFEST).unwrap();
    check_version(version, &manifest, support).unwrap();
}

#[tokio::test]
#[ignore = "asks Modrinth"]
async fn live_mrpack_index() {
    let folder = tempfile::tempdir().unwrap();
    let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
    paths.ensure().unwrap();
    let options = ClientOptions::default();
    let client = Client::new(Endpoints::live().unwrap(), &user_agent(None), options).unwrap();
    let modrinth = Arc::new(Modrinth::new(client, &paths));
    let store = Arc::new(InstallationStore::new(&paths));
    let installer = Arc::new(PackInstaller::new(modrinth, store, &paths, support));

    let search = Search {
        kind: Kind::Modpack,
        text: "old school minecraft".to_owned(),
        game: Some("1.21.1".to_owned()),
        loaders: vec!["fabric"],
        offset: 0,
    };
    let page = installer.modrinth().search(&search).await.unwrap();
    let slug = "old-school-minecraft";
    assert!(page.hits.iter().any(|hit| hit.slug == slug));
    let mut versions = installer.versions(slug, Some("1.21.1")).await.unwrap();
    versions.retain(|version| version.loaders.iter().any(|name| name == "fabric"));
    let options = DownloadOptions::new(&paths, 4);
    let pack = installer.fetch(versions.remove(0), options, &Handle::current());
    let plan = pack.wait().await.unwrap().plan;
    let (kind, _) = plan.loader.clone().unwrap();
    assert_eq!((kind, &*plan.minecraft), (LoaderKind::Fabric, "1.21.1"));
    assert!(plan.files.len() > 5, "{} files", plan.files.len());
    let all: Vec<String> = plan.optional.iter().map(|one| one.path.clone()).collect();
    assert_eq!(plan.foreign_hosts(&all), [""; 0]);
}

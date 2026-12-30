use std::fs;
use std::io::Write as _;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use tokio::runtime::Handle;
use wiremock::matchers::path;
use wiremock::{Mock, MockGuard, MockServer, ResponseTemplate};

use super::*;
use crate::build_info::user_agent;
use crate::endpoints::Endpoints;
use crate::meta::manifest::VersionManifest;
use crate::net::client::ClientOptions;
use crate::net::download::{Hash, Verify};
use crate::task::{JobHandle, Stage, spawn_job};

macro_rules! fixture {
    ($name:literal) => {
        include_str!(concat!("../../tests/fixtures/", $name))
    };
}

const FABRIC_LIST: &str = "/meta.fabricmc.net/v2/versions/loader/1.20.1";
const QUILT_LIST: &str = "/meta.quiltmc.org/v3/versions/loader/1.20.1";
const FABRIC_PROFILE: &str = "/meta.fabricmc.net/v2/versions/loader/1.20.1/0.20.1/profile/json";
const QUILT_PROFILE: &str = "/meta.quiltmc.org/v3/versions/loader/1.20.1/0.30.1/profile/json";
const FABRIC_1_20_1: &str = fixture!("loader/fabric/profile-1.20.1.json");
const QUILT_1_20_1: &str = fixture!("loader/quilt/profile-1.20.1.json");
const FABRIC_JARS: [&str; 8] = [
    "maven.fabricmc.net/org/ow2/asm/asm/9.10.1/asm-9.10.1.jar",
    "maven.fabricmc.net/org/ow2/asm/asm-analysis/9.10.1/asm-analysis-9.10.1.jar",
    "maven.fabricmc.net/org/ow2/asm/asm-commons/9.10.1/asm-commons-9.10.1.jar",
    "maven.fabricmc.net/org/ow2/asm/asm-tree/9.10.1/asm-tree-9.10.1.jar",
    "maven.fabricmc.net/org/ow2/asm/asm-util/9.10.1/asm-util-9.10.1.jar",
    "maven.fabricmc.net/net/fabricmc/sponge-mixin/0.17.5+mixin.0.8.7/sponge-mixin-0.17.5+mixin.0.8.7.jar",
    "maven.fabricmc.net/net/fabricmc/intermediary/1.20.1/intermediary-1.20.1.jar",
    "maven.fabricmc.net/net/fabricmc/fabric-loader/0.20.1/fabric-loader-0.20.1.jar",
];
const QUILT_MAVEN: &str = "maven.quiltmc.org/repository/release";

/// Loaders' servers, a data folder and a client that knows only them.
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

    fn paths(&self) -> DataPaths {
        let paths = DataPaths::current(Some(self.folder.path().to_owned())).unwrap();
        paths.ensure().unwrap();
        paths
    }

    fn client(&self) -> Client {
        client(&self.server.uri())
    }

    /// Answers so for as long as the guard lives.
    async fn answer(&self, at: &str, status: u16, body: &str) -> MockGuard {
        let answer = ResponseTemplate::new(status).set_body_string(body);
        let mock = Mock::given(path(at)).respond_with(answer);
        mock.mount_as_scoped(&self.server).await
    }

    async fn serve(&self, at: &str, body: impl Into<Vec<u8>>) {
        let answer = ResponseTemplate::new(200).set_body_bytes(body);
        let mock = Mock::given(path(at)).respond_with(answer);
        mock.mount(&self.server).await;
    }

    async fn versions(&self, kind: LoaderKind) -> Result<Vec<LoaderVersion>, Error> {
        versions(kind, "1.20.1", &self.client(), &self.paths()).await
    }

    /// A server with this profile and a small jar for each of its libraries, which are at `jars`.
    /// A library whose profile has a hash gets the small jar's; for every other the repository has a
    /// `.sha1`.
    async fn serve_profile(&self, at: &str, profile: &str, jars: &[&str]) {
        let mut profile: Value = serde_json::from_str(profile).unwrap();
        let libraries = profile["libraries"].as_array_mut().unwrap();
        assert_eq!(libraries.len(), jars.len());
        for (library, jar) in libraries.iter_mut().zip(jars) {
            let body = small_jar(jar);
            if library.get("sha1").is_some() {
                library["sha1"] = sha1_of(&body).into();
                library["size"] = body.len().into();
            } else {
                self.serve(&format!("/{jar}.sha1"), sha1_of(&body)).await;
            }
            self.serve(&format!("/{jar}"), body).await;
        }
        self.serve(at, profile.to_string()).await;
    }

    fn start_install(&self, kind: LoaderKind, version: &'static str) -> JobHandle<()> {
        let (client, paths) = (self.client(), self.paths());
        spawn_job(&Handle::current(), move |ctx| async move {
            let options = InstallOptions {
                concurrency: 4,
                verify: Verify::Quick,
            };
            install(kind, version, "1.20.1", &client, &paths, &options, &ctx).await
        })
    }

    async fn install(&self, kind: LoaderKind, version: &'static str) -> Result<(), Error> {
        self.start_install(kind, version).wait().await
    }

    /// What was asked for since the last call, without the host's name of the server.
    async fn asked(&self) -> Vec<String> {
        let requests = self.server.received_requests().await.unwrap();
        self.server.reset().await;
        let paths = requests.iter().map(|request| request.url.path().to_owned());
        paths.collect()
    }

    fn library(&self, jar: &str) -> PathBuf {
        let place = jar
            .strip_prefix(QUILT_MAVEN)
            .or(jar.strip_prefix("maven.fabricmc.net"))
            .unwrap();
        self.paths().libraries().join(&place[1..])
    }

    fn profile_files(&self) -> usize {
        fs::read_dir(self.paths().versions()).map_or(0, Iterator::count)
    }
}

fn client(server: &str) -> Client {
    let options = ClientOptions {
        retry_delays: vec![Duration::from_millis(1); 3],
        ..ClientOptions::default()
    };
    Client::new(Endpoints::mock(server).unwrap(), &user_agent(None), options).unwrap()
}

fn small_jar(name: &str) -> Vec<u8> {
    format!("the jar {name}").into_bytes()
}

fn sha1_of(bytes: &[u8]) -> String {
    Hash::Sha1(Sha1::digest(bytes).into()).to_string()
}

fn numbers(versions: &[LoaderVersion]) -> Vec<&str> {
    versions.iter().map(|one| &*one.version).collect()
}

fn list_of(versions: &[&str]) -> String {
    let entries = versions
        .iter()
        .map(|version| json!({"loader": {"version": version}}));
    Value::from_iter(entries).to_string()
}

const FABRIC_UNREACHABLE: &str = "Can't reach Fabric's server to list its versions. Check your \
    connection. Installations already set up still start.";

#[test]
fn each_loader_has_prisms_uid_and_its_name() {
    use LoaderKind::{Fabric, Forge, NeoForge, Quilt};
    let named = [
        (Fabric, "net.fabricmc.fabric-loader", "Fabric"),
        (Quilt, "org.quiltmc.quilt-loader", "Quilt"),
        (Forge, "net.minecraftforge", "Forge"),
        (NeoForge, "net.neoforged", "NeoForge"),
    ];
    for (kind, uid, name) in named {
        assert_eq!((kind.uid(), kind.name()), (uid, name));
        assert_eq!(LoaderKind::from_uid(uid), Some(kind));
    }
    assert_eq!(LoaderKind::ALL, named.map(|(kind, ..)| kind));
    assert_eq!(LoaderKind::from_uid("net.minecraft"), None);
}

#[test]
fn forge_and_neoforge_go_on_a_players_game_and_on_a_server_from_a_version_on() {
    let manifest: VersionManifest =
        serde_json::from_str(fixture!("version_manifest_v2.json")).unwrap();
    // A player's Forge goes on every version that plays, and a server's from 1.17 on. NeoForge begins
    // with 1.20.1, for both.
    for (game, forges_server, neoforge) in [
        ("1.7.10", false, false),
        ("1.12.2", false, false),
        ("1.13-pre10", false, false),
        ("1.13", false, false),
        ("1.16.5", false, false),
        ("1.17-rc2", false, false),
        ("1.17", true, false),
        ("1.17.1", true, false),
        ("1.20", true, false),
        ("1.20.1-rc1", true, false),
        ("1.20.1", true, true),
        ("1.21.1", true, true),
        ("26.4.1", true, true),
    ] {
        let entry = manifest.find(game).unwrap();
        for (kind, on_a_client, on_a_server) in [
            (LoaderKind::Fabric, true, true),
            (LoaderKind::Quilt, true, true),
            (LoaderKind::Forge, true, forges_server),
            (LoaderKind::NeoForge, neoforge, neoforge),
        ] {
            for (side, wanted) in [(Side::Client, on_a_client), (Side::Server, on_a_server)] {
                let answer = support(kind, side, entry) == LoaderSupport::Yes;
                assert_eq!(answer, wanted, "{kind:?} on {game}, {side:?}");
            }
        }
    }
}

#[test]
fn a_loader_takes_its_own_mods_and_those_of_the_one_it_came_from() {
    for (kind, game, taken) in [
        (LoaderKind::Fabric, "1.20.1", &["fabric"][..]),
        (LoaderKind::Quilt, "1.20.1", &["quilt", "fabric"]),
        (LoaderKind::Forge, "1.20.1", &["forge"]),
        (LoaderKind::NeoForge, "1.20.1", &["neoforge", "forge"]),
        (LoaderKind::NeoForge, "1.20.2", &["neoforge"]),
        (LoaderKind::NeoForge, "26.4.1", &["neoforge"]),
    ] {
        assert_eq!(accepted_mod_loaders(kind, game), taken, "{kind:?} {game}");
    }
}

#[tokio::test]
async fn fabrics_list_stays_in_its_order_and_names_the_stable_one() {
    for (game, list) in [
        ("1.20.1", fixture!("loader/fabric/versions-1.20.1.json")),
        ("1.21.1", fixture!("loader/fabric/versions-1.21.1.json")),
        ("26.4.1", fixture!("loader/fabric/versions-26.4.1.json")),
    ] {
        let served = Served::new().await;
        let at = format!("/meta.fabricmc.net/v2/versions/loader/{game}");
        served.serve(&at, list).await;
        let listed = versions(LoaderKind::Fabric, game, &served.client(), &served.paths()).await;
        let listed = listed.unwrap();
        assert_eq!(listed.len(), 255, "{game}");
        assert_eq!(
            numbers(&listed[..4]),
            ["0.20.1", "0.20.0", "0.19.5", "0.19.4"]
        );
        let stable: Vec<_> = listed.iter().filter(|one| one.stable).collect();
        assert_eq!(stable, [&listed[0]], "only the newest finished one");
        // The others are finished too.
        assert!(!listed[1].is_beta());
        assert_eq!(default_version(&listed), Some(&listed[0]));
    }
}

#[tokio::test]
async fn quilts_list_comes_unsorted_and_leaves_newest_first() {
    let list = fixture!("loader/quilt/versions-1.20.1.json");
    let raw: Vec<Value> = serde_json::from_str(list).unwrap();
    assert_eq!(raw[0]["loader"]["version"], "0.20.0-beta.9");
    assert_eq!(raw[1]["loader"]["version"], "0.20.0-beta.7");

    let served = Served::new().await;
    served.serve(QUILT_LIST, list).await;
    let listed = served.versions(LoaderKind::Quilt).await.unwrap();
    assert_eq!(listed.len(), 313);
    assert_eq!(
        numbers(&listed[..13]),
        [
            "0.31.0-beta.9",
            "0.31.0-beta.8",
            "0.31.0-beta.7",
            "0.31.0-beta.6",
            "0.31.0-beta.5",
            "0.31.0-beta.4",
            "0.31.0-beta.3",
            "0.31.0-beta.2",
            "0.31.0-beta.1",
            "0.30.2",
            "0.30.2-beta.1",
            "0.30.1",
            "0.30.1-beta.4",
        ]
    );
    assert!(listed.iter().all(|one| one.stable != one.is_beta()));
    assert_eq!(default_version(&listed).unwrap().version, "0.30.2");
}

#[tokio::test]
async fn numbers_are_compared_as_numbers_and_a_beta_comes_before_its_version() {
    let served = Served::new().await;
    let unsorted = [
        "0.9.2",
        "0.20.0-beta.9",
        "0.20.0",
        "0.20.0-beta.10",
        "0.20",
        "0.20.0-alpha.11",
        "1.0.0-beta.1",
    ];
    served.serve(QUILT_LIST, list_of(&unsorted)).await;
    let listed = served.versions(LoaderKind::Quilt).await.unwrap();
    assert_eq!(
        numbers(&listed),
        [
            "1.0.0-beta.1",
            "0.20.0",
            "0.20.0-beta.10",
            "0.20.0-beta.9",
            "0.20.0-alpha.11",
            "0.20",
            "0.9.2",
        ]
    );
    assert_eq!(default_version(&listed).unwrap().version, "0.20.0");
}

#[tokio::test]
async fn with_no_stable_version_the_newest_is_the_one_to_take() {
    let served = Served::new().await;
    let betas = list_of(&["0.17.0-beta.2", "0.17.0-beta.4", "0.17.0-beta.3"]);
    served.serve(QUILT_LIST, betas).await;
    let listed = served.versions(LoaderKind::Quilt).await.unwrap();
    assert_eq!(default_version(&listed).unwrap().version, "0.17.0-beta.4");
    assert_eq!(default_version(&[]), None);
}

const QUILT_NOT_FOUND: &str =
    r#"{"code": "not_found", "message": "File with such name does not exist.", "status": 404}"#;

#[tokio::test]
async fn a_game_without_the_loader_is_an_empty_list_however_the_server_says_so() {
    for (kind, at, status, body) in [
        (LoaderKind::Fabric, FABRIC_LIST, 400, "[]"),
        (LoaderKind::Quilt, QUILT_LIST, 404, QUILT_NOT_FOUND),
        (LoaderKind::Quilt, QUILT_LIST, 200, "[]"),
    ] {
        let served = Served::new().await;
        let _answer = served.answer(at, status, body).await;
        // Again with the first answer on disk.
        for _ in 0..2 {
            let listed = served.versions(kind).await;
            assert_eq!(listed.unwrap(), [], "{status} {body}");
        }
    }
    assert_eq!(
        no_version(LoaderKind::Fabric, "1.12.2").sentence(),
        "Fabric has no version for Minecraft 1.12.2. Pick another Minecraft version or set the \
         loader to None."
    );
}

#[tokio::test]
async fn any_other_refusal_is_a_server_out_of_reach() {
    for (status, body) in [
        (400, "<html>Bad request</html>"),
        (404, r#"{"code": "gone"}"#),
        (404, "[]"),
        (403, "[]"),
        (503, "[]"),
    ] {
        let served = Served::new().await;
        let _answer = served.answer(FABRIC_LIST, status, body).await;
        let refused = served.versions(LoaderKind::Fabric).await.unwrap_err();
        assert_eq!(refused.sentence(), FABRIC_UNREACHABLE, "{status} {body}");
    }
    let served = Served::new().await;
    let _answer = served.answer(QUILT_LIST, 500, "").await;
    let refused = served.versions(LoaderKind::Quilt).await.unwrap_err();
    assert!(
        refused.sentence().starts_with("Can't reach Quilt's server"),
        "{refused}"
    );
}

#[tokio::test]
async fn a_list_that_was_read_once_is_there_without_the_server() {
    let served = Served::new().await;
    let answer = served.answer(FABRIC_LIST, 200, &list_of(&["0.20.1"])).await;
    served.versions(LoaderKind::Fabric).await.unwrap();
    drop(answer);
    let _down = served.answer(FABRIC_LIST, 503, "").await;
    let listed = served.versions(LoaderKind::Fabric).await.unwrap();
    assert_eq!(numbers(&listed), ["0.20.1"]);
}

#[tokio::test]
async fn fabric_is_installed_once_and_then_only_checked() {
    let served = Served::new().await;
    served
        .serve_profile(FABRIC_PROFILE, FABRIC_1_20_1, &FABRIC_JARS)
        .await;
    served.install(LoaderKind::Fabric, "0.20.1").await.unwrap();

    let mut asked = served.asked().await;
    asked.sort();
    let mut wanted: Vec<String> = FABRIC_JARS.iter().map(|jar| format!("/{jar}")).collect();
    // The two that Fabric's own answer has no hash for.
    wanted.extend(FABRIC_JARS[6..].iter().map(|jar| format!("/{jar}.sha1")));
    wanted.push(FABRIC_PROFILE.to_owned());
    wanted.sort();
    assert_eq!(asked, wanted);
    for jar in FABRIC_JARS {
        assert_eq!(fs::read(served.library(jar)).unwrap(), small_jar(jar));
    }

    let id = "fabric-loader-0.20.1-1.20.1";
    let file = served
        .paths()
        .versions()
        .join(id)
        .join(format!("{id}.json"));
    let stored: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    assert_eq!(
        stored["time"].as_str().unwrap().len(),
        24,
        "every key stays"
    );
    let libraries = stored["libraries"].as_array().unwrap();
    let hashes: Vec<_> = libraries
        .iter()
        .map(|one| one["sha1"].as_str().unwrap())
        .collect();
    assert_eq!(hashes, FABRIC_JARS.map(|jar| sha1_of(&small_jar(jar))));

    // The server knows nothing any more.
    served.install(LoaderKind::Fabric, "0.20.1").await.unwrap();
    assert_eq!(served.asked().await, [""; 0]);
    let paths = served.paths();
    let profile = stored_profile(LoaderKind::Fabric, "0.20.1", "1.20.1", &paths).await;
    assert_eq!(
        profile.unwrap().main_class,
        "net.fabricmc.loader.impl.launch.knot.KnotClient"
    );
}

#[tokio::test]
async fn every_library_of_quilt_is_checked_against_its_repository() {
    let quilts = |rest: &str| format!("{QUILT_MAVEN}/org/quiltmc/{rest}");
    let own = [
        quilts("quilt-json5/1.0.4+final/quilt-json5-1.0.4+final.jar"),
        quilts("quilt-config/1.3.3/quilt-config-1.3.3.jar"),
        quilts("quilt-loader/0.30.1/quilt-loader-0.30.1.jar"),
        quilts("hashed/1.20.1/hashed-1.20.1.jar"),
    ];
    let jars = [
        "maven.fabricmc.net/net/fabricmc/sponge-mixin/0.17.3+mixin.0.8.7/sponge-mixin-0.17.3+mixin.0.8.7.jar",
        &own[0],
        "maven.fabricmc.net/org/ow2/asm/asm/9.10.1/asm-9.10.1.jar",
        "maven.fabricmc.net/org/ow2/asm/asm-analysis/9.10.1/asm-analysis-9.10.1.jar",
        "maven.fabricmc.net/org/ow2/asm/asm-commons/9.10.1/asm-commons-9.10.1.jar",
        "maven.fabricmc.net/org/ow2/asm/asm-tree/9.10.1/asm-tree-9.10.1.jar",
        "maven.fabricmc.net/org/ow2/asm/asm-util/9.10.1/asm-util-9.10.1.jar",
        &own[1],
        &own[2],
        &own[3],
        "maven.fabricmc.net/net/fabricmc/intermediary/1.20.1/intermediary-1.20.1.jar",
    ];
    let served = Served::new().await;
    served
        .serve_profile(QUILT_PROFILE, QUILT_1_20_1, &jars)
        .await;
    served.install(LoaderKind::Quilt, "0.30.1").await.unwrap();
    let asked = served.asked().await;
    for jar in jars {
        assert!(asked.contains(&format!("/{jar}.sha1")), "{jar}");
        assert_eq!(fs::read(served.library(jar)).unwrap(), small_jar(jar));
    }
}

#[tokio::test]
async fn the_player_reads_which_loader_is_installed() {
    let served = Served::new().await;
    let slow = ResponseTemplate::new(200)
        .set_body_string(FABRIC_1_20_1)
        .set_delay(Duration::from_secs(60));
    let mock = Mock::given(path(FABRIC_PROFILE)).respond_with(slow);
    mock.mount(&served.server).await;
    let mut job = served.start_install(LoaderKind::Fabric, "0.20.1");
    let installs = Stage::InstallingLoader("Fabric");
    let seen = job.progress.wait_for(|now| now.stage == installs).await;
    assert_eq!(seen.unwrap().files_total, 0);
    // Cancel doesn't wait for the server.
    job.cancel.cancel();
    let stopped = job.wait().await.unwrap_err();
    assert_eq!(stopped.kind(), ErrorKind::Cancelled);
    assert_eq!(served.profile_files(), 0);
}

#[tokio::test]
async fn a_jar_that_isnt_the_one_the_repository_names_is_refused() {
    let served = Served::new().await;
    let intermediary = FABRIC_JARS[6];
    let _wrong = served
        .answer(&format!("/{intermediary}.sha1"), 200, &"0".repeat(40))
        .await;
    served
        .serve_profile(FABRIC_PROFILE, FABRIC_1_20_1, &FABRIC_JARS)
        .await;
    let refused = served.install(LoaderKind::Fabric, "0.20.1").await;
    assert_eq!(refused.unwrap_err().kind(), ErrorKind::Corrupted);
    assert!(!served.library(intermediary).exists());
}

#[tokio::test]
async fn without_a_checksum_nothing_is_installed() {
    for (status, body) in [(404, ""), (200, "<html></html>"), (200, "")] {
        let served = Served::new().await;
        let _none = served
            .answer(&format!("/{}.sha1", FABRIC_JARS[7]), status, body)
            .await;
        served
            .serve_profile(FABRIC_PROFILE, FABRIC_1_20_1, &FABRIC_JARS)
            .await;
        let refused = served.install(LoaderKind::Fabric, "0.20.1").await;
        assert_eq!(
            refused.unwrap_err().sentence(),
            "Fabric's server didn't give a checksum for fabric-loader-0.20.1.jar. Try again later."
        );
        assert_eq!(served.profile_files(), 0);
        assert!(!served.library(FABRIC_JARS[7]).exists());
    }
}

#[tokio::test]
async fn a_profile_for_something_else_is_refused_and_not_stored() {
    let other_game =
        FABRIC_1_20_1.replace(r#""inheritsFrom": "1.20.1""#, r#""inheritsFrom": "1.21""#);
    let no_game = FABRIC_1_20_1.replace("inheritsFrom", "inherits");
    let other_loader = FABRIC_1_20_1.replace("fabric-loader-0.20.1-", "fabric-loader-0.20.0-");
    let another_game = "Fabric sent a profile for another Minecraft version. Try again later.";
    let missing = "Fabric's server doesn't have Fabric 0.20.1 for Minecraft 1.20.1. Pick another \
                   Fabric version.";
    let damaged = ErrorKind::Corrupted.sentence();
    for (status, body, words) in [
        (200, &*other_game, another_game),
        (200, &*no_game, another_game),
        (200, &*other_loader, damaged),
        (200, "<html></html>", damaged),
        (400, "no loader version found for 0.20.1", missing),
        (404, QUILT_NOT_FOUND, missing),
        (503, "", ErrorKind::ServerDown.sentence()),
    ] {
        let served = Served::new().await;
        let _answer = served.answer(FABRIC_PROFILE, status, body).await;
        let refused = served.install(LoaderKind::Fabric, "0.20.1").await;
        assert_eq!(refused.unwrap_err().sentence(), words, "{status}");
        assert_eq!(served.profile_files(), 0);
    }
}

#[tokio::test]
async fn a_stored_profile_that_is_damaged_or_lacks_a_hash_is_fetched_again() {
    for on_disk in ["{", "", FABRIC_1_20_1] {
        let served = Served::new().await;
        served
            .serve_profile(FABRIC_PROFILE, FABRIC_1_20_1, &FABRIC_JARS)
            .await;
        let id = "fabric-loader-0.20.1-1.20.1";
        let folder = served.paths().versions().join(id);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(format!("{id}.json")), on_disk).unwrap();
        served.install(LoaderKind::Fabric, "0.20.1").await.unwrap();
        assert!(served.asked().await.contains(&FABRIC_PROFILE.to_owned()));
    }
}

#[tokio::test]
async fn a_version_that_would_leave_the_folder_is_refused() {
    let served = Served::new().await;
    let (client, paths) = (served.client(), served.paths());
    let listed = versions(LoaderKind::Fabric, "../1.20.1", &client, &paths).await;
    assert_eq!(listed.unwrap_err().kind(), ErrorKind::Invalid);
    let refused = served.install(LoaderKind::Fabric, "../0.20.1").await;
    assert_eq!(refused.unwrap_err().kind(), ErrorKind::Invalid);
    let stored = stored_profile(LoaderKind::Quilt, "..\\0.30.1", "1.20.1", &paths).await;
    assert_eq!(stored.unwrap_err().kind(), ErrorKind::Invalid);
    assert_eq!(served.asked().await, [""; 0]);
}

#[tokio::test]
#[ignore = "asks Fabric's and Quilt's servers and downloads about 25 MB"]
async fn live_fabric_quilt() {
    let folder = tempfile::tempdir().unwrap();
    let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
    paths.ensure().unwrap();
    let endpoints = Endpoints::live().unwrap();
    let client = Client::new(endpoints, &user_agent(None), ClientOptions::default()).unwrap();
    for (kind, version) in [
        (LoaderKind::Fabric, "0.20.1"),
        (LoaderKind::Quilt, "0.30.1"),
    ] {
        for game in ["1.20.1", "1.21.1", "26.4.1"] {
            let listed = versions(kind, game, &client, &paths).await.unwrap();
            assert!(numbers(&listed).contains(&version), "{kind:?} {game}");
            let (job_client, job_paths) = (client.clone(), paths.clone());
            let job = spawn_job(&Handle::current(), move |ctx| async move {
                let options = InstallOptions {
                    concurrency: 6,
                    verify: Verify::Quick,
                };
                let (client, paths) = (&job_client, &job_paths);
                install(kind, version, game, client, paths, &options, &ctx).await
            });
            job.wait().await.unwrap();
            let profile = stored_profile(kind, version, game, &paths).await.unwrap();
            for library in &profile.libraries {
                // The hash the engine compared, against the file it left.
                let place = crate::install::libraries::from_name(library, None)
                    .unwrap()
                    .path;
                let jar = fs::read(paths.libraries().join(place)).unwrap();
                assert_eq!(library.sha1.unwrap().to_string(), sha1_of(&jar));
            }
            let recommended = default_version(&listed).unwrap();
            writeln!(
                std::io::stderr(),
                "{} {version} for {game}: {} libraries, their hashes match; {} versions, {} recommended",
                kind.name(),
                profile.libraries.len(),
                listed.len(),
                recommended.version
            )
            .unwrap();
        }
    }
    for kind in [LoaderKind::Fabric, LoaderKind::Quilt] {
        let none = versions(kind, "1.12.2", &client, &paths).await.unwrap();
        assert_eq!(none, []);
    }
}

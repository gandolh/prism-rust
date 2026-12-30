//! The loaders' servers are a stand-in on this computer, and nothing is started.

use tokio::runtime::Handle;
use wiremock::matchers::path as at;
use wiremock::{Mock, MockServer, ResponseTemplate};
use zip::CompressionMethod;

use super::*;
use crate::build_info::user_agent;
use crate::endpoints::Endpoints;
use crate::net::client::ClientOptions;
use crate::server::NewServer;
use crate::task::spawn_job;

const VERSIONS: &str = include_str!("../../../tests/fixtures/version_manifest_v2.json");
const INSTALLERS: &str = include_str!("../../../tests/fixtures/server/fabric-installers.json");
const QUILT_1_21_1: &str = include_str!("../../../tests/fixtures/server/quilt-1.21.1.json");
const FABRICS_LIST: &str = "/meta.fabricmc.net/v2/versions/installer";
const FABRICS_JAR: &str = "/meta.fabricmc.net/v2/versions/loader/1.21.1/0.16.10/2.0.1/server/jar";
const QUILTS_ANSWER: &str = "/meta.quiltmc.org/v3/versions/loader/1.21.1/0.30.1/server/json";
const SMALL_ANSWER: &str = r#"{"inheritsFrom": "1.21.1", "launcherMainClass": "a.b.Launcher",
    "libraries": [{"name": "org.a:one:1.0", "url": "https://maven.quiltmc.org/repository/release/"},
        {"name": "org.b:two:2.0+x", "url": "https://maven.fabricmc.net/"}]}"#;
const ONE: &str = "/maven.quiltmc.org/repository/release/org/a/one/1.0/one-1.0.jar";
const TWO: &str = "/maven.fabricmc.net/org/b/two/2.0+x/two-2.0+x.jar";
/// SHA-1 of "one" and of "two".
const SHA1_OF_ONE: &str = "fe05bcdcdc4928012781a5f1a2a77cbb5398e106";
const SHA1_OF_TWO: &str = "ad782ecdac770fc6eb9a62e44f90873fb97fb26b";

struct Served {
    server: MockServer,
    dir: tempfile::TempDir,
}

impl Served {
    async fn new() -> Self {
        Self {
            server: MockServer::start().await,
            dir: tempfile::tempdir().unwrap(),
        }
    }

    async fn serve(&self, place: &str, bytes: impl Into<Vec<u8>>) {
        let answer = ResponseTemplate::new(200).set_body_bytes(bytes);
        let mock = Mock::given(at(place)).respond_with(answer);
        mock.mount(&self.server).await;
    }

    async fn asked(&self) -> usize {
        self.server.received_requests().await.unwrap().len()
    }

    fn folder(&self) -> std::path::PathBuf {
        self.dir.path().join("server")
    }

    fn read(&self, name: &str) -> Vec<u8> {
        fs::read(self.folder().join(name)).unwrap()
    }

    /// What a start does before it, for a server of 1.21.1.
    async fn prepare(&self, kind: LoaderKind, version: &str) -> Result<(), String> {
        let paths = DataPaths::current(Some(self.dir.path().join("data"))).unwrap();
        paths.ensure().unwrap();
        let folder = self.folder();
        fs::create_dir_all(&folder).unwrap();
        let options = ClientOptions {
            retry_delays: Vec::new(),
            ..ClientOptions::default()
        };
        let endpoints = Endpoints::mock(&self.server.uri()).unwrap();
        let client = Client::new(endpoints, &user_agent(None), options).unwrap();
        let server = server(Some((kind, version)));
        let job = spawn_job(&Handle::current(), move |ctx| async move {
            prepare(&server, &folder, &paths, &client, &ctx).await
        });
        job.wait().await.map_err(|err| err.sentence().to_owned())
    }
}

fn server(loader: Option<(LoaderKind, &str)>) -> Server {
    let new = NewServer {
        name: "Friends".to_owned(),
        minecraft: "1.21.1".to_owned(),
        loader: loader.map(|(kind, version)| (kind, version.to_owned())),
        memory_mb: None,
        port: 25565,
        operator: None,
    };
    Server::new(new).unwrap()
}

/// As Fabric's server makes it, for these versions.
fn fabrics(loader: &str, game: &str) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let text = format!("fabric-loader-version={loader}\ngame-version={game}\n");
    let as_it_is = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    zip.start_file(FABRICS_VERSIONS, as_it_is).unwrap();
    zip.write_all(text.as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}

#[test]
fn a_manifests_long_line_goes_on_after_a_space() {
    let names = |names: &[&str]| {
        names
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<Vec<_>>()
    };
    let paths = names(&[
        "libraries/net/fabricmc/intermediary/1.21.1/intermediary-1.21.1.jar",
        "libraries/a.jar",
    ]);
    // The first line of the class path has 72 bytes.
    let expected = "Manifest-Version: 1.0\r\n\
        Main-Class: a.b.Main\r\n\
        Class-Path: libraries/net/fabricmc/intermediary/1.21.1/intermediary-1.21\r\n \
        .1.jar libraries/a.jar\r\n\
        \r\n";
    let written = String::from_utf8(manifest("a.b.Main", &paths)).unwrap();
    assert_eq!(written, expected);

    // 12 bytes for the key, and then: a full line, a full line and a full next one, one byte more.
    for (length, lines) in [(60, vec![60]), (131, vec![60, 71]), (132, vec![60, 71, 1])] {
        let written = manifest("M", &["x".repeat(length)]);
        let written = String::from_utf8(written).unwrap();
        let of_path = written.lines().skip(2).filter(|line| !line.is_empty());
        let own: Vec<usize> = of_path.map(|line| line.matches('x').count()).collect();
        assert_eq!(own, lines, "{length}");
    }
}

#[test]
fn a_name_that_would_end_a_manifests_line_is_refused() {
    let paths = ["libraries/a.jar\r\nPremain-Class: x".to_owned()];
    launch_jar("a.b.Main", &paths).unwrap_err();
    launch_jar("a.b.Main", &["two parts.jar".to_owned()]).unwrap_err();
}

#[test]
fn which_loaders_a_server_can_have() {
    let versions: VersionManifest = serde_json::from_str(VERSIONS).unwrap();
    let said_for = |game, kind, version| {
        let checked = check_loader(kind, version, versions.find(game).unwrap());
        checked.err().map(|err| err.sentence().to_owned())
    };
    let said = |kind, version| said_for("1.21.1", kind, version);
    let too_old = "Fabric servers need Fabric Loader 0.12 or newer. Pick a newer loader version.";
    for (version, words) in [
        ("0.11.7", Some(too_old)),
        ("0.4.8+build.155", Some(too_old)),
        ("0.12.0", None),
        ("0.16.10", None),
        ("1.0.0", None),
    ] {
        assert_eq!(
            said(LoaderKind::Fabric, version).as_deref(),
            words,
            "{version}"
        );
    }
    assert_eq!(said(LoaderKind::Quilt, "0.5.0"), None);
    assert_eq!(said(LoaderKind::Forge, "52.0.1"), None);
    assert_eq!(said(LoaderKind::NeoForge, "21.1.1"), None);
    assert_eq!(
        said_for("1.16.5", LoaderKind::NeoForge, "21.1.1").unwrap(),
        "This version of Prism Rust can't make NeoForge servers for Minecraft 1.16.5 yet."
    );
    // It becomes a part of a path.
    assert_eq!(
        said(LoaderKind::Forge, "../52.0.1").unwrap(),
        "../52.0.1 isn't a version of Forge."
    );
}

#[test]
fn a_server_with_a_loader_gets_4_gb_when_the_game_leaves_them() {
    assert_eq!(server(None).memory(), 2048);
    let mut modded = server(Some((LoaderKind::Quilt, "0.30.1")));
    assert_eq!(modded.memory(), 4096);
    modded.memory_mb = Some(3000);
    assert_eq!(modded.memory(), 3000);
    // 7000 free and 4096 for the game leave 2904.
    for (free, given) in [(16_000, 4096), (7000, 2904), (5000, 2048), (0, 2048)] {
        assert_eq!(usual_memory_mb(free, 4096), given, "{free}");
    }
}

#[tokio::test]
async fn fabrics_jar_is_downloaded_once_and_only_for_these_versions() {
    let served = Served::new().await;
    served.serve(FABRICS_LIST, INSTALLERS).await;
    let jar = fabrics("0.16.10", "1.21.1");
    // Of the newest installer that is finished.
    served.serve(FABRICS_JAR, jar.clone()).await;
    served.prepare(LoaderKind::Fabric, "0.16.10").await.unwrap();
    assert_eq!(served.read("fabric-server-launch.jar"), jar);
    assert_eq!(served.asked().await, 2);

    served.prepare(LoaderKind::Fabric, "0.16.10").await.unwrap();
    assert_eq!(served.asked().await, 2, "what is right needs no network");

    let own = served.folder().join("fabric-server-launch.jar");
    let mut damaged = jar.clone();
    // A letter of the versions' text, so that its sum is wrong.
    let place = jar.windows(7).position(|part| part == b"0.16.10").unwrap();
    damaged[place] = b'9';
    for wrong in [
        fabrics("0.16.9", "1.21.1"),
        fabrics("0.16.10", "1.21"),
        damaged,
        b"cut".to_vec(),
    ] {
        fs::write(&own, wrong).unwrap();
        served.prepare(LoaderKind::Fabric, "0.16.10").await.unwrap();
        assert_eq!(served.read("fabric-server-launch.jar"), jar);
    }
}

#[tokio::test]
async fn a_wrong_jar_from_fabrics_server_isnt_kept() {
    let served = Served::new().await;
    served.serve(FABRICS_LIST, INSTALLERS).await;
    served
        .serve(FABRICS_JAR, fabrics("0.16.10", "1.20.1"))
        .await;
    let refused = served.prepare(LoaderKind::Fabric, "0.16.10").await;
    let words = "Fabric's server sent something Prism Rust can't use. Try again later.";
    assert_eq!(refused.unwrap_err(), words);
    assert!(!served.folder().join("fabric-server-launch.jar").exists());
}

#[tokio::test]
async fn quilts_jar_leads_to_libraries_that_were_checked() {
    let served = Served::new().await;
    served.serve(QUILTS_ANSWER, SMALL_ANSWER).await;
    served.serve(ONE, "one").await;
    served.serve(&format!("{ONE}.sha1"), SHA1_OF_ONE).await;
    served.serve(TWO, "two").await;
    let with_name = format!("{SHA1_OF_TWO}  two-2.0+x.jar\n");
    served.serve(&format!("{TWO}.sha1"), with_name).await;
    served.prepare(LoaderKind::Quilt, "0.30.1").await.unwrap();

    let one = "libraries/org/a/one/1.0/one-1.0.jar";
    assert_eq!(served.read(one), b"one");
    assert_eq!(
        served.read("libraries/org/b/two/2.0+x/two-2.0+x.jar"),
        b"two"
    );
    let jar = served.read("quilt-server-launch.jar");
    let mut jar = ZipArchive::new(Cursor::new(jar)).unwrap();
    assert_eq!(jar.len(), 1, "nothing but the manifest");
    let mut text = String::new();
    let mut manifest = jar.by_name("META-INF/MANIFEST.MF").unwrap();
    manifest.read_to_string(&mut text).unwrap();
    // 72 bytes, and the rest.
    let expected = "Manifest-Version: 1.0\r\nMain-Class: a.b.Launcher\r\n\
        Class-Path: libraries/org/a/one/1.0/one-1.0.jar libraries/org/b/two/2.0+\r\n \
        x/two-2.0+x.jar\r\n\r\n";
    assert_eq!(text, expected);

    let asked = served.asked().await;
    served.prepare(LoaderKind::Quilt, "0.30.1").await.unwrap();
    assert_eq!(
        served.asked().await,
        asked,
        "what is right needs no network"
    );
    fs::write(served.folder().join(one), "cut").unwrap();
    served.prepare(LoaderKind::Quilt, "0.30.1").await.unwrap();
    assert_eq!(served.read(one), b"one");
}

#[tokio::test]
async fn a_library_without_a_checksum_stops_a_quilt_server() {
    let served = Served::new().await;
    let refused = served.prepare(LoaderKind::Quilt, "0.30.1").await;
    let words = "Quilt's server doesn't have Quilt 0.30.1 for Minecraft 1.21.1. Pick another Quilt \
                 version.";
    assert_eq!(refused.unwrap_err(), words);
    served.serve(QUILTS_ANSWER, SMALL_ANSWER).await;
    served.serve(&format!("{ONE}.sha1"), "not a sum").await;
    let refused = served.prepare(LoaderKind::Quilt, "0.30.1").await;
    let words = "Quilt's server didn't give a checksum for org.a:one:1.0. Try again later.";
    assert_eq!(refused.unwrap_err(), words);
    assert!(!served.folder().join("quilt-server-launch.jar").exists());
}

#[test]
fn quilts_real_answer_can_be_read() {
    let server: QuiltServer = serde_json::from_str(QUILT_1_21_1).unwrap();
    assert_eq!(
        server.launcher_main_class,
        "org.quiltmc.loader.impl.launch.server.QuiltServerLauncher"
    );
    let has_loader = |one: &Library| one.name == "org.quiltmc:quilt-loader:0.30.1";
    assert!(server.libraries.iter().any(has_loader));
    assert_eq!(server.libraries.len(), 11);
}

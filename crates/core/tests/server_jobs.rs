//! Making and starting a server from end to end, with Mojang's servers faked and a script as the
//! Java they send. Linux only: the script has to be a program there.
//!
//! One test at a time, which a file of its own allows: `stop_all` stops every server of the process,
//! and Linux refuses to start a program that another test's new process still holds open.
#![cfg(test)]
#![cfg(target_os = "linux")]

use std::fs;
use std::io::{Cursor, Write as _};
use std::net::TcpListener;
use std::path::PathBuf;

use prism_rust_core::build_info::user_agent;
use prism_rust_core::endpoints::Endpoints;
use prism_rust_core::error::Error;
use prism_rust_core::launch::GameExit;
use prism_rust_core::loader::LoaderKind;
use prism_rust_core::net::client::{Client, ClientOptions};
use prism_rust_core::paths::DataPaths;
use prism_rust_core::server::{
    EndReason, NewServer, RunningServer, Server, ServerStore, StartMode, State, accept_eula,
    create, is_running, set_pvp, start, stop_all,
};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use tokio::runtime::Handle;
use tokio::sync::{Mutex, MutexGuard};
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

static ONE_AT_A_TIME: Mutex<()> = Mutex::const_new(());

/// Does what a server does with its files, and notes its arguments. The jar says how old it is: an
/// old one doesn't know `--initSettings`.
const JAVA: &str = r#"#!/bin/sh
echo "$*" >> runs.txt
settings() {
    [ -e server.properties ] ||
        printf '#Minecraft server properties\nmotd=A server\nwhite-list=false\n' > server.properties
    [ -e eula.txt ] || printf '#Read the EULA\neula=false\n' > eula.txt
}
case "$*" in *--initSettings*)
    if grep -q old server.jar; then echo 'initSettings is not a recognized option' >&2; exit 1; fi
    settings
    exit 0 ;;
esac
settings
if ! grep -q '^eula=true' eula.txt; then
    echo '[12:00:00] [ServerMain/WARN]: You need to agree to the EULA in order to run the server. Go to eula.txt for more info.'
    exit 0
fi
echo '[12:00:01] [Server thread/INFO]: Done (0.5s)! For help, type "help"'
while read -r line; do
    echo "> $line"
    [ "$line" = stop ] && exit 0
done
exit 7
"#;

struct Mojang {
    server: MockServer,
    dir: tempfile::TempDir,
    paths: DataPaths,
    client: Client,
    store: ServerStore,
    _turn: MutexGuard<'static, ()>,
}

fn sha1(bytes: &[u8]) -> String {
    let sum = Sha1::digest(bytes);
    sum.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn file(url: &str, bytes: &[u8]) -> Value {
    json!({"url": url, "sha1": sha1(bytes), "size": bytes.len()})
}

impl Mojang {
    async fn new() -> Self {
        let turn = ONE_AT_A_TIME.lock().await;
        let server = MockServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(dir.path().to_owned())).unwrap();
        paths.ensure().unwrap();
        let endpoints = Endpoints::mock(&server.uri()).unwrap();
        let mojang = Self {
            client: Client::new(endpoints, &user_agent(None), ClientOptions::default()).unwrap(),
            store: ServerStore::new(&paths),
            server,
            dir,
            paths,
            _turn: turn,
        };
        let java = mojang
            .offers("piston-data.mojang.com/java", JAVA.as_bytes())
            .await;
        let runtime = json!({"files": {
            "bin": {"type": "directory"},
            "bin/java": {"type": "file", "executable": true, "downloads": {"raw": java}},
        }});
        let runtime = runtime.to_string();
        let manifest = "piston-meta.mojang.com/runtime.json";
        let manifest = mojang.offers(manifest, runtime.as_bytes()).await;
        let index = json!({"linux": {"java-runtime-delta": [
            {"manifest": manifest, "version": {"name": "21.0.3"}}
        ]}});
        let place = "launchermeta.mojang.com/v1/products/java-runtime/\
                     2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
        mojang.offers(place, index.to_string().as_bytes()).await;

        let mut listed = Vec::new();
        for (id, kind, released, jar) in [
            (
                "1.21.9",
                "release",
                "2025-09-30T11:58:43+00:00",
                Some("new"),
            ),
            (
                "25w35a",
                "snapshot",
                "2025-08-26T11:51:22+00:00",
                Some("new"),
            ),
            (
                "1.21.1",
                "release",
                "2024-08-08T12:24:45+00:00",
                Some("new"),
            ),
            (
                "1.20.1",
                "release",
                "2023-06-12T13:25:51+00:00",
                Some("old"),
            ),
            ("1.19", "release", "2022-06-07T09:42:18+00:00", None),
            // Its log4j file isn't there.
            (
                "1.16.5",
                "release",
                "2021-01-14T16:05:32+00:00",
                Some("new"),
            ),
            ("1.6.4", "release", "2013-09-19T15:52:37+00:00", Some("old")),
        ] {
            let mut version = json!({
                "id": id, "type": kind, "releaseTime": released, "mainClass": "a.B",
                "libraries": [], "downloads": {},
                "javaVersion": {"component": "java-runtime-delta", "majorVersion": 21},
            });
            if let Some(jar) = jar {
                let place = format!("piston-data.mojang.com/{id}/server.jar");
                version["downloads"]["server"] = mojang.offers(&place, jar.as_bytes()).await;
            }
            let place = format!("piston-meta.mojang.com/{id}.json");
            let mut entry = mojang.offers(&place, version.to_string().as_bytes()).await;
            entry["id"] = id.into();
            entry["type"] = kind.into();
            entry["time"] = released.into();
            entry["releaseTime"] = released.into();
            listed.push(entry);
        }
        let list =
            json!({"latest": {"release": "1.21.9", "snapshot": "1.21.9"}, "versions": listed});
        let place = "piston-meta.mojang.com/mc/game/version_manifest_v2.json";
        mojang.offers(place, list.to_string().as_bytes()).await;
        mojang
    }

    /// Puts a file on its host, and says of it what Mojang's lists say.
    async fn offers(&self, place: &str, bytes: &[u8]) -> Value {
        Mock::given(path(format!("/{place}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
            .mount(&self.server)
            .await;
        file(&format!("https://{place}"), bytes)
    }

    async fn create(&self, minecraft: &str, with_snapshots: bool) -> Result<Server, Error> {
        let new = NewServer {
            name: "Friends".to_owned(),
            minecraft: minecraft.to_owned(),
            loader: None,
            memory_mb: None,
            port: free_port(),
            operator: None,
        };
        let (paths, client) = (&self.paths, &self.client);
        let handle = Handle::current();
        create(new, with_snapshots, &self.store, paths, client, &handle)
            .wait()
            .await
    }

    async fn start(&self, id: &str, mode: StartMode) -> Result<RunningServer, Error> {
        let (paths, client) = (&self.paths, &self.client);
        start(id, mode, &self.store, paths, client, &Handle::current())
            .wait()
            .await
    }

    /// Made, accepted and ready. The EULA here is the script's.
    async fn running(&self, minecraft: &str) -> RunningServer {
        let made = self.create(minecraft, false).await.unwrap();
        accept_eula(&self.store, &made.id).await.unwrap();
        let server = self.start(&made.id, StartMode::Play).await.unwrap();
        let mut state = server.state();
        let ready = state.wait_for(|state| *state != State::Starting).await;
        assert_eq!(*ready.unwrap(), State::Running);
        server
    }

    fn read(&self, id: &str, name: &str) -> String {
        fs::read_to_string(self.store.folder(id).join(name)).unwrap()
    }

    /// The folders in `servers/`, hidden ones too.
    fn folders(&self) -> Vec<PathBuf> {
        let found = fs::read_dir(self.dir.path().join("servers"));
        found
            .into_iter()
            .flatten()
            .map(|found| found.unwrap().path())
            .collect()
    }
}

/// Free a moment ago, which is all a test can have.
fn free_port() -> u16 {
    let taken = TcpListener::bind("0.0.0.0:0").unwrap();
    taken.local_addr().unwrap().port()
}

#[tokio::test]
async fn a_server_is_made_without_its_eula_and_starts_only_with_it() {
    let mojang = Mojang::new().await;
    let made = mojang.create("1.21.1", false).await.unwrap();
    let id = &made.id;
    assert_eq!(mojang.folders(), [mojang.store.folder(id)]);
    let settings = format!(
        "#Minecraft server properties\nmotd=A server\nwhite-list=true\nserver-port={}\n",
        made.port
    );
    assert_eq!(mojang.read(id, "server.properties"), settings);
    assert_eq!(mojang.read(id, "eula.txt"), "#Read the EULA\neula=false\n");
    assert_eq!(mojang.read(id, "server.jar"), "new");
    let first = "-jar server.jar --initSettings nogui\n";
    assert_eq!(mojang.read(id, "runs.txt"), first);

    let refused = mojang.start(id, StartMode::Play).await.unwrap_err();
    let words = "Accept Mojang's EULA to start this server.";
    assert_eq!(refused.sentence(), words);
    assert!(!is_running(id));
    assert_eq!(mojang.read(id, "runs.txt"), first, "nothing ran");

    let proof = mojang.start(id, StartMode::UntilEula).await.unwrap();
    let ended = proof.wait().await;
    assert_eq!(
        (ended.reason, ended.exit),
        (EndReason::NeedsEula, GameExit::Code(0))
    );
    let play = "-Xms2048M -Xmx2048M -jar server.jar nogui\n";
    assert_eq!(mojang.read(id, "runs.txt"), format!("{first}{play}"));

    accept_eula(&mojang.store, id).await.unwrap();
    let refused = mojang.start(id, StartMode::UntilEula).await.unwrap_err();
    let words = "This server's EULA is accepted, so it wouldn't stop there.";
    assert_eq!(refused.sentence(), words);

    let taken = TcpListener::bind("0.0.0.0:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    // By hand, as a player might: `server.toml` doesn't know it yet.
    let by_hand = settings.replace(&made.port.to_string(), &port.to_string());
    fs::write(mojang.store.folder(id).join("server.properties"), by_hand).unwrap();
    let refused = mojang.start(id, StartMode::Play).await.unwrap_err();
    let words = format!("Port {port} is already in use. Port ");
    assert!(
        refused.sentence().starts_with(&words),
        "{}",
        refused.sentence()
    );
    assert_eq!(mojang.read(id, "runs.txt"), format!("{first}{play}"));
    assert_eq!(mojang.store.get(id).await.unwrap().port, port);

    drop(taken);
    let server = mojang.start(id, StartMode::Play).await.unwrap();
    let again = mojang.start(id, StartMode::Play).await.unwrap_err();
    assert_eq!(again.sentence(), "This server is already running.");
    server.stop();
    assert_eq!(server.wait().await.reason, EndReason::Stopped);
    assert_eq!(mojang.read(id, "runs.txt"), format!("{first}{play}{play}"));
}

/// The game's own jar writes the settings, so that no mod runs before the player has accepted the EULA.
#[tokio::test]
async fn a_server_with_fabric_starts_from_fabrics_jar() {
    let mojang = Mojang::new().await;
    let installers = r#"[{"version": "2.0.1", "stable": true}]"#;
    let place = "meta.fabricmc.net/v2/versions/installer";
    mojang.offers(place, installers.as_bytes()).await;
    let mut jar = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    jar.start_file("install.properties", options).unwrap();
    jar.write_all(b"fabric-loader-version=0.16.10\ngame-version=1.21.1\n")
        .unwrap();
    let jar = jar.finish().unwrap().into_inner();
    let place = "meta.fabricmc.net/v2/versions/loader/1.21.1/0.16.10/2.0.1/server/jar";
    mojang.offers(place, &jar).await;

    let new = NewServer {
        name: "Friends".to_owned(),
        minecraft: "1.21.1".to_owned(),
        loader: Some((LoaderKind::Fabric, "0.16.10".to_owned())),
        memory_mb: Some(3000),
        port: free_port(),
        operator: None,
    };
    let (paths, client) = (&mojang.paths, &mojang.client);
    let made = create(new, false, &mojang.store, paths, client, &Handle::current());
    let id = made.wait().await.unwrap().id;
    let read = mojang.store.get(&id).await.unwrap();
    assert_eq!(read.loader(), Some((LoaderKind::Fabric, "0.16.10")));
    assert_eq!(mojang.read(&id, ".fabric/server/1.21.1-server.jar"), "new");
    assert_eq!(mojang.read(&id, "eula.txt"), "#Read the EULA\neula=false\n");
    let first = "-jar .fabric/server/1.21.1-server.jar --initSettings nogui\n";
    assert_eq!(mojang.read(&id, "runs.txt"), first);

    let proof = mojang.start(&id, StartMode::UntilEula).await.unwrap();
    assert_eq!(proof.wait().await.reason, EndReason::NeedsEula);
    let play = "-Xms3000M -Xmx3000M -jar fabric-server-launch.jar nogui\n";
    assert_eq!(mojang.read(&id, "runs.txt"), format!("{first}{play}"));
}

#[tokio::test]
async fn an_old_version_writes_its_settings_on_a_start_that_ends_at_the_eula() {
    let mojang = Mojang::new().await;
    let made = mojang.create("1.20.1", false).await.unwrap();
    let runs = "-jar server.jar --initSettings nogui\n-jar server.jar nogui\n";
    assert_eq!(mojang.read(&made.id, "runs.txt"), runs);
    let settings = mojang.read(&made.id, "server.properties");
    assert!(settings.contains("\nwhite-list=true\n"), "{settings}");
    assert_eq!(
        mojang.read(&made.id, "eula.txt"),
        "#Read the EULA\neula=false\n"
    );
}

#[tokio::test]
async fn a_server_that_cant_be_made_leaves_nothing() {
    let mojang = Mojang::new().await;
    let snapshot = "Minecraft 25w35a is a snapshot. Allow snapshots to use it.";
    for (version, words) in [
        ("25w35a", snapshot),
        ("1.19", "Minecraft 1.19 has no server download."),
        ("9.9", "Minecraft 9.9 isn't in Mojang's version list."),
    ] {
        let refused = mojang.create(version, false).await.unwrap_err();
        assert_eq!(refused.sentence(), words);
    }
    // Older than any version that can be played.
    mojang.create("1.6.4", true).await.unwrap_err();
    let refused = mojang.create("1.16.5", false).await.unwrap_err();
    let what = refused.to_string();
    assert!(what.contains("log4j2_112-116.xml"), "{what}");
    assert_eq!(mojang.folders(), [""; 0].map(PathBuf::from));

    mojang.create("25w35a", true).await.unwrap();
    assert_eq!(mojang.folders().len(), 1);
}

#[tokio::test]
async fn pvp_is_a_setting_of_older_servers_and_a_command_for_newer_ones() {
    let mojang = Mojang::new().await;
    let pvp = async |id: &str, is_on| {
        let (paths, client) = (&mojang.paths, &mojang.client);
        set_pvp(id, is_on, &mojang.store, paths, client)
            .await
            .map_err(|err| err.sentence().to_owned())
    };
    let old = mojang.running("1.21.1").await;
    let words = "Stop the server before changing its settings.";
    assert_eq!(pvp(old.id(), false).await.unwrap_err(), words);
    old.stop();
    old.wait().await;
    pvp(old.id(), false).await.unwrap();
    let settings = mojang.read(old.id(), "server.properties");
    assert!(settings.ends_with("\npvp=false\n"), "{settings}");

    let new = mojang.running("1.21.9").await;
    pvp(new.id(), true).await.unwrap();
    new.stop();
    new.wait().await;
    let printed = new.console().since(0).0;
    assert_eq!(printed[1..], ["> gamerule pvp true", "> stop"]);
    let words = "From Minecraft 1.21.9 on, PvP is changed while the server runs.";
    assert_eq!(pvp(new.id(), true).await.unwrap_err(), words);
    assert!(!mojang.read(new.id(), "server.properties").contains("pvp"));
}

#[tokio::test]
async fn stop_all_ends_every_server_politely() {
    let mojang = Mojang::new().await;
    let servers = [
        mojang.running("1.21.1").await,
        mojang.running("1.21.9").await,
    ];
    stop_all().await;
    for server in servers {
        assert!(!is_running(server.id()));
        assert_eq!(server.wait().await.reason, EndReason::Stopped);
        assert_eq!(server.console().since(0).0[1..], ["> stop"]);
    }
    stop_all().await;
}

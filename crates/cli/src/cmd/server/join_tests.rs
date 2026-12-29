//! `server start --join` from its command line to the end of both programs. One script stands for the
//! server and for the game, as the Java that a server in Mojang's place sends.

use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::Parser as _;
use prism_rust_core::net::client::Client;
use prism_rust_core::paths::DataPaths;
use prism_rust_core::server::{Server, accept_eula};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;

const VERSION: &str = "1.21.1";
const JAVA_INDEX: &str = "launchermeta.mojang.com/v1/products/java-runtime/\
    2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
/// Both note what happens in one file, beside this one. The server takes a while to get ready, so
/// that a game that doesn't wait for it comes first.
const SERVER: &str = r#"#!/bin/sh
notes="${0%/*}/notes.txt"
case "$*" in *"-jar server.jar"*)
    sleep 1
    echo 'server: ready' >> "$notes"
    echo '[12:00:01] [Server thread/INFO]: Done (0.5s)! For help, type "help"'
    while read -r line; do
        echo "server: $line" >> "$notes"
        [ "$line" = stop ] && exit 0
    done
    exit 7 ;;
esac
"#;
const GAME_THAT_CLOSES: &str = r#"echo "game: $*" >> "$notes""#;
const GAME_THAT_STAYS: &str = r#"
trap 'echo "game: asked to close" >> "$notes"; exit 0' TERM
echo 'game: open' >> "$notes"
while :; do sleep 0.05; done"#;

#[derive(clap::Parser)]
struct Line {
    #[command(flatten)]
    args: Args,
}

struct Mojang {
    server: MockServer,
    _dir: tempfile::TempDir,
    context: Context,
    port: u16,
    server_id: String,
    installation_id: String,
}

impl Mojang {
    /// With a server and an installation of [`VERSION`]. `game` is the script's other half.
    async fn new(game: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(dir.path().to_owned())).unwrap();
        paths.ensure().unwrap();
        let taken = TcpListener::bind("0.0.0.0:0").unwrap();
        let port = taken.local_addr().unwrap().port();
        let store = ServerStore::new(&paths);
        let new = Server::new(NewServer {
            name: "Friends".to_owned(),
            minecraft: VERSION.to_owned(),
            loader: None,
            memory_mb: None,
            port,
            operator: None,
        });
        let made = store.create(new.unwrap(), |_, _| async { Ok(()) }).await;
        let server_id = made.unwrap().id;
        // The script's EULA, not Mojang's: no server of theirs is here.
        accept_eula(&store, &server_id).await.unwrap();
        let installations = InstallationStore::new(&paths);
        let made = installations.create("Survival", VERSION, None).await;
        let mojang = Self {
            server: MockServer::start().await,
            _dir: dir,
            context: Context { paths },
            port,
            server_id,
            installation_id: made.unwrap().id,
        };
        mojang.offer_everything(&format!("{SERVER}{game}\n")).await;
        mojang
    }

    async fn offer_everything(&self, java: &str) {
        let java = self.offer("piston-data.mojang.com/java", java.as_bytes());
        let java = json!({"files": {"bin/java":
            {"type": "file", "executable": true, "downloads": {"raw": java.await}}}});
        let java = self.offer_json("piston-meta.mojang.com/java.json", &java);
        let runtime = json!([{"manifest": java.await, "version": {"name": "21"}}]);
        let index = json!({"linux": {"java-runtime-delta": runtime}});
        self.offer_json(JAVA_INDEX, &index).await;

        let mut assets = self
            .offer_json("piston-meta.mojang.com/17.json", &json!({"objects": {}}))
            .await;
        assets["id"] = "17".into();
        let client = self.offer("piston-data.mojang.com/client.jar", b"the game");
        let server = self.offer("piston-data.mojang.com/server.jar", b"the server");
        let released = "2024-08-08T12:24:45+00:00";
        let version = json!({
            "id": VERSION, "type": "release", "releaseTime": released,
            "mainClass": "net.minecraft.Main",
            "javaVersion": {"component": "java-runtime-delta", "majorVersion": 21},
            "arguments": {"jvm": [], "game": ["--username", "${auth_player_name}", {
                "rules": [{"action": "allow", "features": {"is_quick_play_multiplayer": true}}],
                "value": ["--quickPlayMultiplayer", "${quickPlayMultiplayer}"]
            }]},
            "libraries": [], "assetIndex": assets,
            "downloads": {"client": client.await, "server": server.await},
        });
        let place = "piston-meta.mojang.com/1.21.1.json";
        let mut listed = self.offer_json(place, &version).await;
        for (key, value) in [("id", VERSION), ("type", "release"), ("time", released)] {
            listed[key] = value.into();
        }
        listed["releaseTime"] = released.into();
        let latest = json!({"release": VERSION, "snapshot": VERSION});
        let list = json!({"latest": latest, "versions": [listed]});
        let place = "piston-meta.mojang.com/mc/game/version_manifest_v2.json";
        self.offer_json(place, &list).await;
    }

    /// Puts a file on its host, and says of it what Mojang's lists say.
    async fn offer(&self, place: &str, bytes: &[u8]) -> Value {
        Mock::given(path(format!("/{place}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
            .mount(&self.server)
            .await;
        let sum = Sha1::digest(bytes);
        let sum: String = sum.iter().map(|byte| format!("{byte:02x}")).collect();
        json!({"url": format!("https://{place}"), "sha1": sum, "size": bytes.len()})
    }

    async fn offer_json(&self, place: &str, body: &Value) -> Value {
        self.offer(place, body.to_string().as_bytes()).await
    }

    /// `server start <the server> <more>`, as it is typed.
    async fn start(&self, more: &[&str]) -> anyhow::Result<()> {
        let words = ["server", "start", &self.server_id];
        let line = Line::try_parse_from(words.iter().chain(more)).unwrap();
        let client = || {
            let endpoints = Endpoints::mock(&self.server.uri())?;
            Ok(Client::new(
                endpoints,
                &user_agent(None),
                ClientOptions::default(),
            )?)
        };
        act(line.args.action, client, &self.context).await
    }

    fn notes_file(&self) -> PathBuf {
        find(&self.context.paths.runtimes(), "notes.txt").unwrap_or_default()
    }

    fn notes(&self) -> Vec<String> {
        let notes = fs::read_to_string(self.notes_file()).unwrap_or_default();
        notes.lines().map(str::to_owned).collect()
    }
}

fn find(folder: &Path, name: &str) -> Option<PathBuf> {
    fs::read_dir(folder).ok()?.flatten().find_map(|found| {
        let own = found.path();
        if own.is_dir() {
            find(&own, name)
        } else {
            own.ends_with(name).then_some(own)
        }
    })
}

#[tokio::test]
async fn the_game_joins_once_the_server_has_its_commands_and_its_end_stops_the_server() {
    let mojang = Mojang::new(GAME_THAT_CLOSES).await;
    let installation = &mojang.installation_id;
    let more = [
        "--send",
        "whitelist add Steve",
        "--send",
        "/list",
        "--join",
        installation,
        "--offline",
        "Steve",
    ];
    mojang.start(&more).await.unwrap();
    let port = mojang.port;
    let game = format!("--username Steve --quickPlayMultiplayer localhost:{port}");
    let notes = mojang.notes();
    assert_eq!(notes.len(), 5, "{notes:?}");
    let told = [
        "server: ready",
        "server: whitelist add Steve",
        "server: list",
    ];
    assert_eq!(notes[..3], told);
    assert!(
        notes[3].starts_with("game: ") && notes[3].ends_with(&game),
        "{notes:?}"
    );
    assert_eq!(notes[4], "server: stop");
}

#[tokio::test]
async fn stop_after_closes_the_game_and_then_the_server() {
    let mojang = Mojang::new(GAME_THAT_STAYS).await;
    // A task that blocks keeps the test's clock from running ahead by itself.
    let (release, held) = std::sync::mpsc::channel::<()>();
    tokio::task::spawn_blocking(move || held.recv());
    tokio::time::pause();
    let wait_for = |line: &'static str| {
        let paths = mojang.context.paths.clone();
        tokio::task::spawn_blocking(move || {
            let start = std::time::Instant::now();
            loop {
                let notes = find(&paths.runtimes(), "notes.txt").map(fs::read_to_string);
                if notes.is_some_and(|text| text.unwrap().lines().any(|noted| noted == line)) {
                    return;
                }
                assert!(start.elapsed() < Duration::from_secs(60), "no {line:?}");
                std::thread::sleep(Duration::from_millis(10));
            }
        })
    };
    let clock = async {
        wait_for("server: ready").await.unwrap();
        // Counted from the game's start, not from the server's.
        wait_for("game: open").await.unwrap();
        // The dev CLI has heard of the game by the time its count can be over.
        for _ in 0..1_000 {
            tokio::task::yield_now().await;
        }
        tokio::time::advance(Duration::from_secs(59)).await;
        for _ in 0..1_000 {
            tokio::task::yield_now().await;
        }
        assert_eq!(mojang.notes(), ["server: ready", "game: open"]);
        tokio::time::advance(Duration::from_secs(2)).await;
        wait_for("server: stop").await.unwrap();
        drop(release);
        tokio::time::resume();
    };
    let installation = &mojang.installation_id;
    let more = [
        "--join",
        installation,
        "--offline",
        "Steve",
        "--stop-after",
        "60",
    ];
    let (started, ()) = tokio::join!(mojang.start(&more), clock);
    started.unwrap();
    let end = [
        "server: ready",
        "game: open",
        "game: asked to close",
        "server: stop",
    ];
    assert_eq!(mojang.notes(), end);
}

#[test]
fn a_join_has_a_name_and_a_name_a_join() {
    let line = |more: &[&str]| Line::try_parse_from(["server", "start", "1a"].iter().chain(more));
    assert!(line(&["--join", "2b"]).is_err());
    assert!(line(&["--offline", "Steve"]).is_err());
    assert!(line(&["--join", "2b", "--offline", "Steve"]).is_ok());
}

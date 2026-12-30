//! Whole servers with Forge from local servers, with a shell script in Java's place: it does what the
//! installer's programs do with their files, and ends at the EULA as a server does.
//!
//! One test at a time: Linux refuses to start a program that another test's new process still holds
//! open.
#![cfg(test)]
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Write as _};
use std::net::TcpListener;
use std::path::Path;
use std::time::Duration;

use prism_rust_core::build_info::user_agent;
use prism_rust_core::endpoints::Endpoints;
use prism_rust_core::error::{Error, ErrorKind};
use prism_rust_core::loader::LoaderKind;
use prism_rust_core::net::client::{Client, ClientOptions};
use prism_rust_core::paths::DataPaths;
use prism_rust_core::server::{
    EndReason, NewServer, RunningServer, ServerStore, StartMode, create, start,
};
use prism_rust_core::task::{JobHandle, Stage};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use tokio::runtime::Handle;
use tokio::sync::{Mutex, MutexGuard};
use tokio::time::timeout;
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

static ONE_AT_A_TIME: Mutex<()> = Mutex::const_new(());

const META: &str = "piston-meta.mojang.com";
const DATA: &str = "piston-data.mojang.com";
const MAVEN: &str = "maven.minecraftforge.net";
const INSTALLER: &str = "net/minecraftforge/forge/26.9-70.0.1/forge-26.9-70.0.1-installer.jar";
const GAME_JAR: &str = "libraries/net/minecraft/server/26.9/server-26.9-bundled.jar";
const ARGS: &str = "libraries/net/minecraftforge/forge/26.9-70.0.1/unix_args.txt";
const PATCHED: &str = "libraries/net/minecraftforge/forge/26.9-70.0.1/forge-26.9-70.0.1-server.jar";
/// In Mojang's jar.
const BUNDLED: &str = "libraries/org/b/two/2.0/two-2.0.jar";
/// In Mojang's jar too, and a library that the programs run with.
const SHARED: &str = "libraries/a/dep/1/dep-1.jar";
const SHIM: &str = "forge-26.9-70.0.1-shim.jar";
const MARKER: &str = "processors-server.toml";
const START: &str =
    "@user_jvm_args.txt @libraries/net/minecraftforge/forge/26.9-70.0.1/unix_args.txt nogui";
/// Longer than any of these takes, so that a fault ends the test and doesn't hang it.
const LIMIT: Duration = Duration::from_secs(60);

/// As the installer's programs, it notes its main class in the data folder. Files there tell it what
/// goes wrong, each for one task. As a server, it notes its arguments in the server's folder.
const JAVA: &str = r##"#!/bin/sh
data=$(cd ../.. && pwd)
if [ "$1" != -cp ]; then
  echo "$*" >> runs.txt
  [ -e server.properties ] || echo 'motd=A server' > server.properties
  [ -e eula.txt ] || echo 'eula=false' > eula.txt
  case "$*" in *--initSettings*) exit 0 ;; esac
  # Forge puts the name of the class in a third bracket.
  echo '[12:00:00] [main/INFO] [minecraft/Main]: You need to agree to the EULA in order to run the server.'
  exit 0
fi
IFS=:
for jar in $2; do [ -s "$jar" ] || { echo "no $jar"; exit 9; }; done
unset IFS
shift 3
task=$2
echo "$task" >> "$data/calls.txt"
[ -e "$data/slow" ] && sleep 0.3
case $task in
EXTRACT_FILES)
  optional=
  for arg in "$@"; do
    [ "$last" = --optional ] && optional=$arg
    last=$arg
  done
  while [ $# -gt 0 ]; do
    [ "$1" = --from ] && from=$2
    if [ "$1" = --to ] && ! { [ "$2" = "$optional" ] && [ -e "$2" ]; }; then
      mkdir -p "$(dirname "$2")"
      echo "# from $from" > "$2"
    fi
    shift
  done ;;
BUNDLER_EXTRACT)
  mkdir -p libraries/org/b/two/2.0
  printf two > libraries/org/b/two/2.0/two-2.0.jar ;;
*)
  while [ $# -gt 0 ]; do
    [ "$1" = --output ] && printf 'made by %s' "$task" > "$2"
    shift
  done ;;
esac
if [ -e "$data/wait-$task" ]; then
  echo $$ > "$data/waiting"
  exec sleep 600
fi
[ ! -e "$data/fail-$task" ] || exit 3
"##;

fn sha1(bytes: &[u8]) -> String {
    let sum = Sha1::digest(bytes);
    sum.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn jar(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in entries {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// The body goes on the server, and what a list says about it comes back.
async fn serve(server: &MockServer, host: &str, name: &str, body: &[u8]) -> Value {
    Mock::given(path(format!("/{host}/{name}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
        .mount(server)
        .await;
    json!({"url": format!("https://{host}/{name}"), "sha1": sha1(body), "size": body.len()})
}

/// The game, 26.9, whose server's jar holds two libraries.
async fn serve_game(server: &MockServer) {
    let list = "00\torg.b:two:2.0\torg/b/two/2.0/two-2.0.jar\n00\ta:dep:1\ta/dep/1/dep-1.jar\n";
    let game = jar(&[("META-INF/libraries.list", list)]);
    let game = serve(server, DATA, "server.jar", &game).await;
    let java = serve(server, DATA, "java", JAVA.as_bytes()).await;
    let java = json!({"files": {"bin/java":
        {"type": "file", "executable": true, "downloads": {"raw": java}}}});
    let java = serve(server, META, "java.json", java.to_string().as_bytes()).await;
    let index = json!({"linux": {"jre-test": [{"manifest": java, "version": {"name": "9"}}]}});
    let place = "v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
    let host = "launchermeta.mojang.com";
    serve(server, host, place, index.to_string().as_bytes()).await;
    let time = "2026-12-22T00:00:00+00:00";
    let version = json!({"id": "26.9", "type": "release", "releaseTime": time, "mainClass": "a.B",
        "javaVersion": {"component": "jre-test", "majorVersion": 9}, "libraries": [],
        "downloads": {"server": game}});
    let mut listed = serve(server, META, "26.9.json", version.to_string().as_bytes()).await;
    for (key, value) in [("id", "26.9"), ("type", "release"), ("time", time)] {
        listed[key] = value.into();
    }
    listed["releaseTime"] = time.into();
    let list = json!({"latest": {"release": "26.9", "snapshot": "26.9"}, "versions": [listed]});
    let place = "mc/game/version_manifest_v2.json";
    serve(server, META, place, list.to_string().as_bytes()).await;
}

/// Forge 70.0.1 for 26.9, in the shape of the real ones for 1.18 and newer.
async fn serve_forge(server: &MockServer) {
    let mut libraries = Vec::new();
    for name in ["tool", "dep"] {
        let body = jar(&[("META-INF/MANIFEST.MF", "Main-Class: a.Tool\r\n")]);
        let place = format!("a/{name}/1/{name}-1.jar");
        let mut listed = serve(server, MAVEN, &place, &body).await;
        listed["path"] = place.into();
        libraries.push(json!({"name": format!("a:{name}:1"), "downloads": {"artifact": listed}}));
    }
    let program = |args: &[&str]| json!({"sides": ["server"], "jar": "a:tool:1", "classpath": ["a:dep:1"], "args": args});
    let own = "{ROOT}/libraries/net/minecraftforge/forge/26.9-70.0.1";
    let (unix, win) = (
        format!("{own}/unix_args.txt"),
        format!("{own}/win_args.txt"),
    );
    let profile = json!({"spec": 1, "minecraft": "26.9", "json": "/version.json",
        "path": "net.minecraftforge:forge:26.9-70.0.1:shim",
        "serverJarPath":
            "{LIBRARY_DIR}/net/minecraft/server/{MINECRAFT_VERSION}/server-{MINECRAFT_VERSION}-bundled.jar",
        "data": {
            "NAMES": {"client": "[net.minecraft:client:26.9:names@txt]",
                      "server": "[net.minecraft:server:26.9:names@txt]"},
            "PATCHED": {"client": "[net.minecraftforge:forge:26.9-70.0.1:client]",
                        "server": "[net.minecraftforge:forge:26.9-70.0.1:server]"}
        },
        "processors": [
            program(&["--task", "EXTRACT_FILES", "--archive", "{INSTALLER}",
                "--from", "data/run.sh", "--to", "{ROOT}/run.sh", "--exec", "{ROOT}/run.sh",
                "--from", "data/user_jvm_args.txt", "--to", "{ROOT}/user_jvm_args.txt",
                "--optional", "{ROOT}/user_jvm_args.txt",
                "--from", "data/win_args.txt", "--to", &win, "--from", "data/unix_args.txt", "--to", &unix]),
            program(&["--task", "BUNDLER_EXTRACT", "--input", "{MINECRAFT_JAR}",
                "--output", "{ROOT}/libraries/", "--libraries"]),
            program(&["--task", "DOWNLOAD_MOJMAPS", "--output", "{NAMES}"]),
            program(&["--task", "PATCH", "--clean", "{MINECRAFT_JAR}", "--output", "{PATCHED}"])
        ],
        "libraries": libraries});
    // Only a player's programs make this one.
    let clients = "net/minecraftforge/forge/26.9-70.0.1/forge-26.9-70.0.1-client.jar";
    let version = json!({"id": "26.9-forge-70.0.1", "inheritsFrom": "26.9", "mainClass": "a.Main",
        "libraries": [{"name": "net.minecraftforge:forge:26.9-70.0.1:client",
            "downloads": {"artifact": {"path": clients, "url": "", "sha1": sha1(b"x"), "size": 1}}}]});
    let installer = jar(&[
        ("install_profile.json", &profile.to_string()),
        ("version.json", &version.to_string()),
        (
            "maven/net/minecraftforge/forge/26.9-70.0.1/forge-26.9-70.0.1-shim.jar",
            "the shim",
        ),
    ]);
    serve_installer(server, &installer).await;
}

/// The only version of Forge there is, with this installer.
async fn serve_installer(server: &MockServer, installer: &[u8]) {
    serve(server, MAVEN, INSTALLER, installer).await;
    let sha1 = sha1(installer);
    let place = format!("{INSTALLER}.sha1");
    serve(server, MAVEN, &place, sha1.as_bytes()).await;
    let list = "<versions><version>26.9-70.0.1</version></versions>";
    let place = "net/minecraftforge/forge/maven-metadata.xml";
    serve(server, MAVEN, place, list.as_bytes()).await;
}

struct Desk {
    server: MockServer,
    /// The data folder has a space in its path.
    _dir: tempfile::TempDir,
    paths: DataPaths,
    client: Client,
    store: ServerStore,
    _turn: MutexGuard<'static, ()>,
}

fn client(address: &str) -> Client {
    let options = ClientOptions {
        retry_delays: Vec::new(),
        ..ClientOptions::default()
    };
    Client::new(
        Endpoints::mock(address).unwrap(),
        &user_agent(None),
        options,
    )
    .unwrap()
}

impl Desk {
    async fn new() -> Self {
        Self::with(async |server| serve_forge(server).await).await
    }

    /// With an installer of an older kind.
    async fn old(kind: Old) -> Self {
        Self::with(async |server| serve_old_forge(server, kind).await).await
    }

    async fn with(forge: impl AsyncFnOnce(&MockServer)) -> Self {
        let turn = ONE_AT_A_TIME.lock().await;
        let server = MockServer::start().await;
        serve_game(&server).await;
        forge(&server).await;
        let dir = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(dir.path().join("My Data"))).unwrap();
        paths.ensure().unwrap();
        Self {
            client: client(&server.uri()),
            store: ServerStore::new(&paths),
            server,
            _dir: dir,
            paths,
            _turn: turn,
        }
    }

    async fn create(&self) -> Result<String, Error> {
        let port = TcpListener::bind("0.0.0.0:0").unwrap();
        let new = NewServer {
            name: "Friends".to_owned(),
            minecraft: "26.9".to_owned(),
            loader: Some((LoaderKind::Forge, "70.0.1".to_owned())),
            memory_mb: Some(3000),
            port: port.local_addr().unwrap().port(),
            operator: None,
        };
        let (paths, client) = (&self.paths, &self.client);
        let made = create(new, false, &self.store, paths, client, &Handle::current());
        let made = timeout(LIMIT, made.wait()).await.unwrap();
        made.map(|server| server.id)
    }

    /// A server that is there with a world, from before it had this Forge.
    fn with_world(&self) -> String {
        let folder = self.store.folder("1a2b3c4d");
        let parts = "[[components]]\nuid = \"net.minecraft\"\nversion = \"26.9\"\n\
                     [[components]]\nuid = \"net.minecraftforge\"\nversion = \"70.0.1\"\n";
        let toml = format!("name = \"Friends\"\nmemory_mb = 3000\n{parts}");
        for (name, text) in [
            ("server.toml", &*toml),
            ("eula.txt", "eula=false\n"),
            ("server.properties", "level-name=world\n"),
            ("user_jvm_args.txt", "-Dmine=1\n"),
            ("mods/lamps.jar", "a mod"),
            ("world/level.dat", "the world"),
            ("world/region/r.0.0.mca", "a region"),
            // Neither is on any list of the installer.
            ("libraries/mine/own.jar", "the player's"),
        ] {
            let file = folder.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        "1a2b3c4d".to_owned()
    }

    fn start(&self, id: &str) -> JobHandle<RunningServer> {
        let (paths, client) = (&self.paths, &self.client);
        let mode = StartMode::UntilEula;
        start(id, mode, &self.store, paths, client, &Handle::current())
    }

    /// Up to the EULA, which the script asks for.
    async fn run(&self, id: &str) -> Result<(), Error> {
        let server = timeout(LIMIT, self.start(id).wait()).await.unwrap()?;
        let ended = timeout(LIMIT, server.wait()).await.unwrap();
        assert_eq!(ended.reason, EndReason::NeedsEula);
        Ok(())
    }

    fn tell(&self, what: &str) {
        fs::write(self.paths.root.join(what), "").unwrap();
    }

    fn forget(&self, what: &str) {
        fs::remove_file(self.paths.root.join(what)).unwrap();
    }

    /// The installer's programs that ran since the last call.
    fn ran(&self) -> Vec<String> {
        let calls = self.paths.root.join("calls.txt");
        let ran = fs::read_to_string(&calls).unwrap_or_default();
        let _ = fs::remove_file(calls);
        ran.lines().map(str::to_owned).collect()
    }

    fn read(&self, id: &str, name: &str) -> String {
        let file = self.store.folder(id).join(name);
        fs::read_to_string(&file).unwrap_or_else(|err| panic!("{}: {err}", file.display()))
    }

    /// Every file in the server's folder with what it holds.
    fn files(&self, id: &str) -> BTreeMap<String, Vec<u8>> {
        fn look(folder: &Path, inside: &str, found: &mut BTreeMap<String, Vec<u8>>) {
            let entries: Vec<_> = fs::read_dir(folder).unwrap().map(Result::unwrap).collect();
            if entries.is_empty() {
                found.insert(inside.to_owned(), b"an empty folder".to_vec());
            }
            for one in entries {
                let name = format!("{inside}{}", one.file_name().to_str().unwrap());
                if one.path().is_dir() {
                    look(&one.path(), &format!("{name}/"), found);
                } else {
                    found.insert(name, fs::read(one.path()).unwrap());
                }
            }
        }
        let mut found = BTreeMap::new();
        look(&self.store.folder(id), "", &mut found);
        found
    }

    async fn asked_for(&self, what: &str) -> usize {
        let asked = self.server.received_requests().await.unwrap();
        let asked = asked.iter().map(|request| request.url.path());
        asked.filter(|asked| asked.ends_with(what)).count()
    }
}

const ALL: [&str; 4] = [
    "EXTRACT_FILES",
    "BUNDLER_EXTRACT",
    "DOWNLOAD_MOJMAPS",
    "PATCH",
];

#[tokio::test]
async fn a_server_is_made_by_the_installers_programs_and_starts_from_their_files() {
    let desk = Desk::new().await;
    let id = desk.create().await.unwrap();
    assert_eq!(desk.ran(), ALL);
    assert_eq!(desk.read(&id, ARGS), "# from data/unix_args.txt\n");
    assert_eq!(desk.read(&id, PATCHED), "made by PATCH");
    assert_eq!(desk.read(&id, BUNDLED), "two");
    assert_eq!(desk.read(&id, SHIM), "the shim");
    assert_eq!(desk.read(&id, "eula.txt"), "eula=false\n");
    // The game's own jar writes the settings, so no mod runs before the EULA.
    let first = format!("-jar {GAME_JAR} --initSettings nogui\n");
    assert_eq!(desk.read(&id, "runs.txt"), first);

    let marker = desk.read(&id, MARKER);
    let sum = sha1(&fs::read(desk.paths.libraries().join(INSTALLER)).unwrap());
    assert!(marker.contains(&format!("installer = \"{sum}\"\nside = \"server\"")));
    let mut made: Vec<&str> = marker
        .lines()
        .filter_map(|line| line.strip_prefix("path = \"")?.strip_suffix('"'))
        .collect();
    made.sort_unstable();
    let names = "libraries/net/minecraft/server/26.9/server-26.9-names.txt";
    let wanted = [names, PATCHED, ARGS, BUNDLED].map(|path| &path["libraries/".len()..]);
    assert_eq!(made, wanted);

    // Every server answers 404 now.
    desk.server.reset().await;
    desk.run(&id).await.unwrap();
    assert_eq!(desk.ran(), Vec::<String>::new());
    assert_eq!(desk.read(&id, "runs.txt"), format!("{first}{START}\n"));
    let args = "# from data/user_jvm_args.txt\n\
                # prism-rust begin\n-Xms3000M\n-Xmx3000M\n# prism-rust end\n";
    assert_eq!(desk.read(&id, "user_jvm_args.txt"), args);
    assert_eq!(desk.read(&id, MARKER), marker);
}

#[tokio::test]
async fn two_servers_share_the_download_and_nothing_else() {
    let desk = Desk::new().await;
    let one = desk.create().await.unwrap();
    let other = desk.create().await.unwrap();
    assert_eq!(desk.ran(), [ALL, ALL].concat());
    assert_eq!(desk.asked_for("-installer.jar").await, 1);
    fs::remove_dir_all(desk.store.folder(&one)).unwrap();
    desk.run(&other).await.unwrap();
    assert_eq!(desk.ran(), Vec::<String>::new());
}

#[tokio::test]
async fn a_missing_or_changed_file_is_made_again_before_the_start() {
    let desk = Desk::new().await;
    let id = desk.create().await.unwrap();
    desk.ran();
    let whole = desk.files(&id);
    let in_folder = |name: &str| desk.store.folder(&id).join(name);
    for name in [ARGS, PATCHED, BUNDLED, MARKER] {
        fs::remove_file(in_folder(name)).unwrap();
        desk.run(&id).await.unwrap();
        assert_eq!(desk.ran(), ALL, "{name}");
        if name != MARKER {
            assert_eq!(&desk.read(&id, name).into_bytes(), &whole[name], "{name}");
        }
        desk.run(&id).await.unwrap();
        assert_eq!(desk.ran(), Vec::<String>::new(), "after {name}");
    }
    fs::write(in_folder(PATCHED), "cut").unwrap();
    desk.tell("slow");
    let job = desk.start(&id);
    let mut progress = job.progress.clone();
    let prepares = progress.wait_for(|now| now.stage == Stage::PreparingLoader("Forge"));
    timeout(LIMIT, prepares).await.unwrap().unwrap();
    timeout(LIMIT, job.wait())
        .await
        .unwrap()
        .unwrap()
        .wait()
        .await;
    assert_eq!(desk.ran(), ALL);
    assert_eq!(desk.read(&id, PATCHED), "made by PATCH");

    // These are only checked against the installer and the downloads.
    for name in [SHIM, GAME_JAR, SHARED] {
        fs::write(in_folder(name), "cut").unwrap();
        desk.run(&id).await.unwrap();
        assert_eq!(fs::read(in_folder(name)).unwrap(), whole[name], "{name}");
        assert_eq!(desk.ran(), Vec::<String>::new(), "{name}");
    }
}

#[tokio::test]
async fn a_failed_setup_takes_back_what_it_wrote_and_leaves_the_world() {
    let desk = Desk::new().await;
    let id = desk.with_world();
    let before = desk.files(&id);
    let log = desk.paths.logs().join("26.9-forge-70.0.1-server.log");
    for (step, task) in ALL.iter().enumerate() {
        let fails = format!("fail-{task}");
        desk.tell(&fails);
        let refused = desk.run(&id).await.unwrap_err();
        let words = format!(
            "The Forge server could not be set up. Setting up Forge failed at step {} of 4. Details \
             are in {}. Nothing was changed in your world.",
            step + 1,
            log.display()
        );
        assert_eq!(refused.sentence(), words);
        assert_eq!(desk.files(&id), before, "{task}");
        desk.forget(&fails);
    }
    desk.ran();
    desk.run(&id).await.unwrap();
    assert_eq!(desk.ran(), ALL);
    let after = desk.files(&id);
    for (name, bytes) in &before {
        if name != "user_jvm_args.txt" {
            assert_eq!(after.get(name), Some(bytes), "{name}");
        }
    }
    let args = desk.read(&id, "user_jvm_args.txt");
    assert!(args.starts_with("-Dmine=1\n# prism-rust begin\n"), "{args}");

    // The same once it was whole: only what the programs make is gone.
    fs::remove_file(desk.store.folder(&id).join(PATCHED)).unwrap();
    desk.tell("fail-PATCH");
    desk.run(&id).await.unwrap_err();
    let after = desk.files(&id);
    for (name, bytes) in &before {
        if name != "user_jvm_args.txt" {
            assert_eq!(after.get(name), Some(bytes), "{name}");
        }
    }
    assert!(!after.contains_key(MARKER) && !after.contains_key(ARGS));
}

#[tokio::test]
async fn a_download_that_fails_leaves_the_folder_as_it_was() {
    let desk = Desk::new().await;
    let id = desk.with_world();
    let before = desk.files(&id);
    // One of the last downloads, after the shim and the game's jar are there.
    let gone = ResponseTemplate::new(404);
    Mock::given(path(format!("/{MAVEN}/a/tool/1/tool-1.jar")))
        .respond_with(gone)
        .with_priority(1)
        .mount(&desk.server)
        .await;
    let refused = desk.run(&id).await.unwrap_err();
    let words = refused.sentence();
    assert!(words.starts_with("The Forge server could not be set up. "));
    assert!(words.ends_with(" Nothing was changed in your world."));
    assert_eq!(desk.asked_for("/server.jar").await, 1, "it got that far");
    assert_eq!(desk.files(&id), before);
}

#[tokio::test]
async fn a_cancel_ends_the_program_and_leaves_the_folder_as_it_was() {
    let desk = Desk::new().await;
    let id = desk.with_world();
    let before = desk.files(&id);
    desk.tell("wait-PATCH");
    let job = desk.start(&id);
    let waiting = desk.paths.root.join("waiting");
    let started = async {
        while fs::read_to_string(&waiting).map_or(0, |text| text.len()) < 2 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(LIMIT, started).await.unwrap();
    assert_ne!(desk.files(&id), before);
    job.cancel.cancel();
    let err = timeout(LIMIT, job.wait()).await.unwrap().unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Cancelled);
    assert_eq!(desk.files(&id), before);
}

#[tokio::test]
async fn a_new_server_that_cant_be_set_up_leaves_nothing() {
    let desk = Desk::new().await;
    desk.tell("fail-PATCH");
    desk.create().await.unwrap_err();
    let left = fs::read_dir(desk.paths.servers()).unwrap().count();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn without_the_internet_the_setup_says_what_it_needs() {
    let mut desk = Desk::new().await;
    let id = desk.create().await.unwrap();
    fs::remove_file(desk.store.folder(&id).join(PATCHED)).unwrap();
    // Nobody answers at that port, and the program that downloads the names fails.
    desk.client = client("http://127.0.0.1:9");
    desk.tell("fail-DOWNLOAD_MOJMAPS");
    let refused = desk.run(&id).await.unwrap_err();
    assert_eq!(
        refused.sentence(),
        "The Forge server could not be set up. This Forge version needs a network connection to finish \
         setting up the server. Nothing was changed in your world."
    );
}

/// The jar that starts an older server, and the one of Mojang's that it looks for.
const OLD_JAR: &str = "forge-26.9-70.0.1.jar";
const UNIVERSAL: &str = "forge-26.9-70.0.1-universal.jar";
const OLD_GAME_JAR: &str = "minecraft_server.26.9.jar";
/// In the libraries folder of an older server.
const NEEDED: &str = "libraries/a/need/1/need-1.jar";
const MOJANGS: &str = "libraries/b/mojang/1/mojang-1.jar";

/// The kinds of the installers for 1.16.5 and older. The version of the game would never tell.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Old {
    /// `spec: 0` with programs, as for 1.13 to 1.16.5.
    Programs,
    /// `spec: 0` without any, as the last builds for 1.12.2.
    NoPrograms,
    /// `install` and `versionInfo`.
    Oldest,
}

async fn serve_old_forge(server: &MockServer, kind: Old) {
    let name = "net.minecraftforge:forge:26.9-70.0.1";
    let own = format!("maven/net/minecraftforge/forge/26.9-70.0.1/{OLD_JAR}");
    let mut listed = Vec::new();
    for (name, body) in [
        ("tool", "Main-Class: a.Tool\r\n"),
        ("dep", "Main-Class: a.Tool\r\n"),
    ] {
        let body = jar(&[("META-INF/MANIFEST.MF", body)]);
        let place = format!("a/{name}/1/{name}-1.jar");
        let mut artifact = serve(server, MAVEN, &place, &body).await;
        artifact["path"] = place.into();
        listed.push(json!({"name": format!("a:{name}:1"), "downloads": {"artifact": artifact}}));
    }
    let installer = if kind == Old::Oldest {
        let maven = format!("https://{MAVEN}/");
        serve(server, MAVEN, "a/need/1/need-1.jar", b"needed").await;
        let mojangs = "b/mojang/1/mojang-1.jar";
        serve(server, "libraries.minecraft.net", mojangs, b"mojang's").await;
        let libraries = json!([
            {"name": name, "url": maven},
            {"name": "a:need:1", "url": maven, "serverreq": true,
                "checksums": [sha1(b"packed"), sha1(b"needed")]},
            {"name": "b:mojang:1", "serverreq": true},
            {"name": "a:players:1", "url": maven, "clientreq": true},
        ]);
        let profile = json!({
            "install": {"minecraft": "26.9", "path": name, "filePath": UNIVERSAL},
            "versionInfo": {"id": "26.9-forge-70.0.1", "inheritsFrom": "26.9", "jar": "26.9",
                "mainClass": "a.Main", "libraries": libraries},
            "optionals": []});
        jar(&[
            ("install_profile.json", &profile.to_string()),
            (UNIVERSAL, "universal"),
        ])
    } else {
        let program = |side: &str, task: &str, output: &str| {
            json!({"sides": [side], "jar": "a:tool:1", "classpath": ["a:dep:1"],
                "args": ["--task", task, "--input", "{MINECRAFT_JAR}", "--output", output]})
        };
        let (data, processors, libraries) = if kind == Old::Programs {
            let data = json!({
                "SLIM": {"client": "[net.minecraft:client:26.9:slim]",
                         "server": "[net.minecraft:server:26.9:slim]"},
                "PATCHED": {"client": "[net.minecraftforge:forge:26.9-70.0.1:client]",
                            "server": "[net.minecraftforge:forge:26.9-70.0.1:server]"}});
            let processors = json!([
                program("server", "SPLIT", "{SLIM}"),
                program("client", "PLAYERS", "{SLIM}"),
                program("server", "PATCH", "{PATCHED}"),
            ]);
            (data, processors, listed.clone())
        } else {
            // Nothing reads it, and no server has it.
            let unread = json!({"name": "a:unread:1", "url": format!("https://{MAVEN}/")});
            (json!({}), json!([]), vec![unread])
        };
        let profile = json!({"spec": 0, "minecraft": "26.9", "json": "/version.json",
            "path": name, "data": data, "processors": processors, "libraries": libraries});
        let forge = json!({"name": name, "downloads": {"artifact":
            {"path": own["maven/".len()..], "url": "", "sha1": sha1(b"forge's"), "size": 7}}});
        let version = json!({"id": "26.9-forge-70.0.1", "inheritsFrom": "26.9",
            "mainClass": "a.Main", "libraries": [forge, listed[1]]});
        jar(&[
            ("install_profile.json", &profile.to_string()),
            ("version.json", &version.to_string()),
            (&own, "forge's"),
        ])
    };
    serve_installer(server, &installer).await;
}

/// How an older server starts: its own jar, and no file with arguments.
fn starts(jar: &str) -> String {
    format!("-jar {OLD_GAME_JAR} --initSettings nogui\n-Xms3000M -Xmx3000M -jar {jar} nogui\n")
}

#[tokio::test]
async fn a_server_with_programs_for_an_older_forge_runs_those_of_a_server_in_order() {
    let desk = Desk::old(Old::Programs).await;
    let id = desk.create().await.unwrap();
    assert_eq!(desk.ran(), ["SPLIT", "PATCH"]);
    assert_eq!(desk.read(&id, OLD_JAR), "forge's");
    assert!(desk.files(&id).contains_key(OLD_GAME_JAR));
    assert_eq!(desk.read(&id, PATCHED), "made by PATCH");
    let marker = desk.read(&id, MARKER);
    assert!(marker.contains("side = \"server\""), "{marker}");

    desk.server.reset().await;
    desk.run(&id).await.unwrap();
    assert_eq!(desk.ran(), Vec::<String>::new());
    assert_eq!(desk.read(&id, "runs.txt"), starts(OLD_JAR));
    assert!(!desk.files(&id).contains_key("user_jvm_args.txt"));
}

#[tokio::test]
async fn a_server_of_the_last_forge_for_a_version_without_programs_has_no_marker() {
    let desk = Desk::old(Old::NoPrograms).await;
    let id = desk.create().await.unwrap();
    assert_eq!(desk.ran(), Vec::<String>::new());
    assert_eq!(desk.read(&id, OLD_JAR), "forge's");
    assert_eq!(
        desk.read(&id, "runs.txt"),
        starts(OLD_JAR).lines().next().unwrap().to_owned() + "\n"
    );
    assert_eq!(desk.asked_for("/unread-1.jar").await, 0);
    let whole = desk.files(&id);
    assert!(!whole.contains_key(MARKER));
    for name in [OLD_JAR, OLD_GAME_JAR, SHARED] {
        fs::remove_file(desk.store.folder(&id).join(name)).unwrap();
        desk.run(&id).await.unwrap();
        assert_eq!(
            fs::read(desk.store.folder(&id).join(name)).unwrap(),
            whole[name],
            "{name}"
        );
    }
}

#[tokio::test]
async fn a_server_of_the_oldest_kind_has_forges_jar_and_the_libraries_of_a_server() {
    let desk = Desk::old(Old::Oldest).await;
    let id = desk.create().await.unwrap();
    assert_eq!(desk.ran(), Vec::<String>::new());
    assert_eq!(desk.read(&id, UNIVERSAL), "universal");
    assert_eq!(desk.read(&id, NEEDED), "needed");
    assert_eq!(desk.read(&id, MOJANGS), "mojang's");
    let whole = desk.files(&id);
    assert!(whole.contains_key(OLD_GAME_JAR));
    let libraries: Vec<&str> = whole
        .keys()
        .filter(|name| name.starts_with("libraries/"))
        .map(String::as_str)
        .collect();
    assert_eq!(libraries, [NEEDED, MOJANGS]);
    assert!(!whole.contains_key(MARKER));
    assert_eq!(desk.asked_for("/players-1.jar").await, 0);

    for name in [NEEDED, UNIVERSAL] {
        fs::remove_file(desk.store.folder(&id).join(name)).unwrap();
        desk.run(&id).await.unwrap();
        assert_eq!(
            fs::read(desk.store.folder(&id).join(name)).unwrap(),
            whole[name],
            "{name}"
        );
    }
    desk.server.reset().await;
    desk.run(&id).await.unwrap();
    let runs = desk.read(&id, "runs.txt");
    let start = format!("-Xms3000M -Xmx3000M -jar {UNIVERSAL} nogui");
    assert_eq!(runs.lines().last(), Some(&*start));
}

#[tokio::test]
async fn a_failed_setup_of_an_older_server_leaves_the_eula_and_the_world() {
    {
        let desk = Desk::old(Old::Programs).await;
        let id = desk.with_world();
        let before = desk.files(&id);
        desk.tell("fail-PATCH");
        desk.run(&id).await.unwrap_err();
        assert_eq!(desk.ran(), ["SPLIT", "PATCH"]);
        assert_eq!(desk.files(&id), before);
    }
    let desk = Desk::old(Old::Oldest).await;
    let id = desk.with_world();
    let before = desk.files(&id);
    // After Forge's jar and the game's are there.
    Mock::given(path(format!("/{MAVEN}/a/need/1/need-1.jar")))
        .respond_with(ResponseTemplate::new(404))
        .with_priority(1)
        .mount(&desk.server)
        .await;
    let refused = desk.run(&id).await.unwrap_err();
    assert!(
        refused
            .sentence()
            .ends_with(" Nothing was changed in your world.")
    );
    assert_eq!(desk.asked_for("/server.jar").await, 1, "it got that far");
    assert_eq!(desk.files(&id), before);
}

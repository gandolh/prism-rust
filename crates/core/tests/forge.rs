//! Whole installs of Forge from local servers, with a shell script in Java's place. They are here
//! and not beside the code because a child process holds the files its parent has open for a moment,
//! which breaks the test of the data folder's lock.
#![cfg(test)]
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use std::{env, fs};

use prism_rust_core::build_info::user_agent;
use prism_rust_core::endpoints::Endpoints;
use prism_rust_core::error::{Error, ErrorKind};
use prism_rust_core::install::InstallOptions;
use prism_rust_core::installation::InstallationStore;
use prism_rust_core::launch::crash::Reason;
use prism_rust_core::launch::{LaunchProfile, PlayRequest, play};
use prism_rust_core::loader::forge::installed;
use prism_rust_core::loader::{LoaderKind, install};
use prism_rust_core::net::client::{Client, ClientOptions};
use prism_rust_core::net::download::{Hash, Verify};
use prism_rust_core::paths::DataPaths;
use prism_rust_core::settings::Settings;
use prism_rust_core::task::{JobHandle, Stage, spawn_job};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use tokio::runtime::Handle;
use tokio::time::timeout;
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

const META: &str = "piston-meta.mojang.com";
const DATA: &str = "piston-data.mojang.com";
const MAVEN: &str = "maven.minecraftforge.net";
const JAVA_INDEX: &str =
    "v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
const INSTALLER: &str = "net/minecraftforge/forge/26.9-70.0.1/forge-26.9-70.0.1-installer.jar";
const NAMES: &str = "libraries/net/minecraft/client/26.9/client-26.9-names.txt";
const PATCHED: &str = "libraries/net/minecraftforge/forge/26.9-70.0.1/forge-26.9-70.0.1-client.jar";
const MARKER: &str = "versions/26.9-forge-70.0.1/processors-client.toml";
const PROFILE: &str = "versions/26.9-forge-70.0.1/26.9-forge-70.0.1.json";
const LOG: &str = "logs/26.9-forge-70.0.1.log";
const OPTIONS: &str = "JAVA_TOOL_OPTIONS";
/// Longer than any of these takes, so that a fault ends the test and doesn't hang it.
const LIMIT: Duration = Duration::from_secs(60);

/// Writes down how it was started, in the folder it runs in, and makes the file after `--output`. The
/// game runs in a folder of its own.
/// Files in that folder tell it what goes wrong, each for one main class.
const JAVA: &str = r#"#!/bin/sh
printf '%s\n' "$@" > args.txt
classpath=$2
main=$3
shift 3
{
  echo "main $main"
  echo "in $(pwd)"
  echo "options $JAVA_TOOL_OPTIONS"
  echo "classpath $classpath"
  for arg in "$@"; do echo "arg $arg"; done
} >> calls.txt
echo "$main prints"
echo "$main complains" >&2
[ -e slow ] && sleep 0.3
while [ $# -gt 0 ]; do
  if [ "$1" = --output ]; then
    if [ -e "wrong-$main" ]; then echo spoilt > "$2"; else printf 'made by %s' "$main" > "$2"; fi
  fi
  if [ "$1" = --apply ]; then echo "changes $(cat "$2")" >> calls.txt; fi
  shift
done
if [ -e "wait-$main" ]; then
  echo $$ > waiting
  exec sleep 600
fi
[ ! -e "fail-$main" ] || exit 3
"#;

fn sha1_of(body: &[u8]) -> String {
    Hash::Sha1(Sha1::digest(body).into()).to_string()
}

fn read(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path.as_ref())
        .unwrap_or_else(|err| panic!("{}: {err}", path.as_ref().display()))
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
    json!({"url": format!("https://{host}/{name}"), "sha1": sha1_of(body), "size": body.len()})
}

async fn serve_json(server: &MockServer, host: &str, name: &str, body: &Value) -> Value {
    serve(server, host, name, body.to_string().as_bytes()).await
}

/// The game, 26.9, with a Java that is a script.
async fn serve_game(server: &MockServer) {
    let arguments =
        json!({"jvm": ["-cp", "${classpath}"], "game": ["--username", "${auth_player_name}"]});
    serve_game_with(server, "arguments", arguments).await;
}

/// The same with its arguments under this name.
async fn serve_game_with(server: &MockServer, name: &str, arguments: Value) {
    let client = serve(server, DATA, "client.jar", b"the game").await;
    let mut assets = serve_json(server, META, "7.json", &json!({"objects": {}})).await;
    assets["id"] = "7".into();
    let java = serve(server, DATA, "java", JAVA.as_bytes()).await;
    let java = json!({"files": {"bin/java":
        {"type": "file", "executable": true, "downloads": {"raw": java}}}});
    let java = serve_json(server, META, "java.json", &java).await;
    let index = json!({"linux": {"jre-test": [{"manifest": java, "version": {"name": "9"}}]}});
    serve_json(server, "launchermeta.mojang.com", JAVA_INDEX, &index).await;
    let mut version = json!({"id": "26.9", "type": "release", "mainClass": "net.minecraft.Main",
        "javaVersion": {"component": "jre-test", "majorVersion": 9}, "libraries": [],
        "downloads": {"client": client}, "assetIndex": assets});
    version[name] = arguments;
    let listed = serve_json(server, META, "26.9.json", &version).await;
    let time = "2026-12-22T00:00:00+00:00";
    let list = json!({"latest": {"release": "26.9", "snapshot": "26.9"},
        "versions": [{"id": "26.9", "type": "release", "url": listed["url"],
                      "sha1": listed["sha1"], "time": time, "releaseTime": time}]});
    serve_json(server, META, "mc/game/version_manifest_v2.json", &list).await;
}

/// Forge 70.0.1 for 26.9: a processor for the server, one that downloads the names, and one whose jar
/// has to have a given SHA-1.
async fn serve_forge(server: &MockServer, note: &str) {
    let mut libraries = Vec::new();
    for name in ["tool", "patcher", "dep"] {
        let manifest = format!("Main-Class: a.{name}\r\n");
        let body = jar(&[("META-INF/MANIFEST.MF", &manifest)]);
        let place = format!("a/{name}/1/{name}-1.jar");
        let mut listed = serve(server, MAVEN, &place, &body).await;
        listed["path"] = place.into();
        libraries.push(json!({"name": format!("a:{name}:1"), "downloads": {"artifact": listed}}));
    }
    let patched = sha1_of(b"made by a.patcher");
    let profile = json!({"spec": 1, "minecraft": "26.9", "json": "/version.json",
        "data": {
            "NAMES": {"client": "[net.minecraft:client:26.9:names@txt]",
                      "server": "[net.minecraft:server:26.9:names@txt]"},
            "CHANGES": {"client": "/data/client.lzma", "server": "/data/server.lzma"},
            "PATCHED": {"client": "[net.minecraftforge:forge:26.9-70.0.1:client]",
                        "server": "[net.minecraftforge:forge:26.9-70.0.1:server]"},
            "PATCHED_SHA": {"client": format!("'{patched}'"), "server": "''"}
        },
        "processors": [
            {"sides": ["server"], "jar": "a:tool:1", "classpath": [], "args": ["--server"]},
            {"jar": "a:tool:1", "classpath": ["a:dep:1"],
             "args": ["--task", "DOWNLOAD_MOJMAPS", "--side", "{SIDE}", "--output", "{NAMES}",
                      "'two words'"]},
            {"sides": ["client"], "jar": "a:patcher:1", "classpath": [],
             "args": ["--clean", "{MINECRAFT_JAR}", "--output", "{PATCHED}", "--apply", "{CHANGES}"],
             "outputs": {"{PATCHED}": "{PATCHED_SHA}"}}
        ],
        "libraries": libraries});
    let place = &PATCHED["libraries/".len()..];
    let version = json!({"id": "26.9-forge-70.0.1", "inheritsFrom": "26.9",
        "mainClass": "net.minecraftforge.Main",
        "arguments": {
            "jvm": ["-DignoreList=a-,${version_name}.jar", "-DlibraryDirectory=${library_directory}", "-p",
                    "${library_directory}/a/dep.jar${classpath_separator}${library_directory}/b.jar"],
            "game": ["--launchTarget", "forge_client"]
        },
        "libraries": [
            {"name": "net.minecraftforge:forge:26.9-70.0.1:client", "downloads": {"artifact":
                {"path": place, "url": "", "sha1": patched, "size": 17}}}]});
    let installer = jar(&[
        ("install_profile.json", &profile.to_string()),
        ("version.json", &version.to_string()),
        ("data/client.lzma", "for a player"),
        ("data/server.lzma", "for a server"),
        ("note", note),
    ]);
    serve_installer(server, &installer).await;
}

/// Forge's list with 70.0.1 for 26.9, and that version's installer.
async fn serve_installer(server: &MockServer, installer: &[u8]) {
    serve(server, MAVEN, INSTALLER, installer).await;
    let sha1 = sha1_of(installer);
    let sha1_file = format!("{INSTALLER}.sha1");
    serve(server, MAVEN, &sha1_file, sha1.as_bytes()).await;
    let list = "<versions><version>26.9-70.0.1</version></versions>";
    let at = "net/minecraftforge/forge/maven-metadata.xml";
    serve(server, MAVEN, at, list.as_bytes()).await;
}

/// The servers and a data folder with a space in its path.
struct Forge {
    server: MockServer,
    _folder: tempfile::TempDir,
    paths: DataPaths,
    client: Client,
}

impl Forge {
    async fn new() -> Self {
        let server = MockServer::start().await;
        serve_game(&server).await;
        serve_forge(&server, "first").await;
        let folder = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(folder.path().join("My Data"))).unwrap();
        paths.ensure().unwrap();
        let options = ClientOptions {
            retry_delays: vec![Duration::from_millis(1); 3],
            ..ClientOptions::default()
        };
        let endpoints = Endpoints::mock(&server.uri()).unwrap();
        Self {
            client: Client::new(endpoints, &user_agent(None), options).unwrap(),
            server,
            _folder: folder,
            paths,
        }
    }

    fn start(&self, verify: Verify) -> JobHandle<()> {
        let (client, paths) = (self.client.clone(), self.paths.clone());
        spawn_job(&Handle::current(), move |ctx| async move {
            let options = InstallOptions {
                concurrency: 4,
                verify,
            };
            let kind = LoaderKind::Forge;
            install(kind, "70.0.1", "26.9", &client, &paths, &options, &ctx).await
        })
    }

    async fn install(&self) -> Result<(), Error> {
        timeout(LIMIT, self.start(Verify::Quick).wait())
            .await
            .unwrap()
    }

    fn file(&self, name: &str) -> PathBuf {
        self.paths.root.join(name)
    }

    /// The main classes that ran since the last call.
    fn ran(&self) -> Vec<String> {
        let calls = fs::read_to_string(self.file("calls.txt")).unwrap_or_default();
        let _ = fs::remove_file(self.file("calls.txt"));
        let mains = calls.lines().filter_map(|line| line.strip_prefix("main "));
        mains.map(str::to_owned).collect()
    }

    /// What was asked of Forge's servers since the last call.
    async fn asked_forge(&self) -> usize {
        let requests = self.server.received_requests().await.unwrap();
        let forge = requests.iter().filter(|request| {
            let host = format!("/{MAVEN}/");
            request.url.path().starts_with(&host)
        });
        forge.count()
    }

    fn assert_nothing_is_left(&self) {
        for name in [NAMES, PATCHED, MARKER] {
            assert!(!self.file(name).exists(), "{name}");
        }
        let left = fs::read_dir(&self.paths.root).unwrap();
        let mut left = left.map(|entry| entry.unwrap().file_name());
        assert!(
            left.all(|name| !name.to_string_lossy().starts_with("processors-")),
            "the temporary folder"
        );
    }
}

/// Java's own variable has to be set before the launcher starts, so this test runs itself again with
/// it, as a program of its own.
#[tokio::test]
async fn an_install_runs_the_players_processors_and_the_next_one_does_nothing() {
    if env::var_os(OPTIONS).is_none() {
        let name = "an_install_runs_the_players_processors_and_the_next_one_does_nothing";
        let ran = Command::new(env::current_exe().unwrap())
            .args(["--exact", "--nocapture", name])
            .env(OPTIONS, "-Dfrom=another.program")
            .output()
            .unwrap();
        let printed = String::from_utf8_lossy(&ran.stdout);
        assert!(ran.status.success(), "{printed}");
        return;
    }
    let forge = Forge::new().await;
    forge.install().await.unwrap();

    let root = forge.paths.root.display();
    let calls = read(forge.file("calls.txt"));
    let mut lines: Vec<&str> = calls.lines().collect();
    // The file with the changes has a name of its own in every run.
    let changes = lines.iter().position(|line| *line == "arg --apply");
    let changes = lines.remove(changes.unwrap() + 1);
    assert!(
        changes.starts_with(&format!("arg {root}/processors-")),
        "{changes}"
    );
    assert_eq!(
        lines,
        [
            "main a.tool",
            &format!("in {root}"),
            "options ",
            &format!(
                "classpath {root}/libraries/a/tool/1/tool-1.jar:{root}/libraries/a/dep/1/dep-1.jar"
            ),
            "arg --task",
            "arg DOWNLOAD_MOJMAPS",
            "arg --side",
            "arg client",
            "arg --output",
            &format!("arg {root}/{NAMES}"),
            "arg two words",
            "main a.patcher",
            &format!("in {root}"),
            "options ",
            &format!("classpath {root}/libraries/a/patcher/1/patcher-1.jar"),
            "arg --clean",
            &format!("arg {root}/versions/26.9/26.9.jar"),
            "arg --output",
            &format!("arg {root}/{PATCHED}"),
            "arg --apply",
            "changes for a player",
        ]
    );
    assert_eq!(read(forge.file(PATCHED)), "made by a.patcher");
    assert!(read(forge.file(PROFILE)).contains("net.minecraftforge.Main"));
    let marker = read(forge.file(MARKER));
    for (path, body) in [(NAMES, "made by a.tool"), (PATCHED, "made by a.patcher")] {
        let path = &path["libraries/".len()..];
        assert!(marker.contains(&format!("path = \"{path}\"")), "{marker}");
        let sha1 = sha1_of(body.as_bytes());
        assert!(marker.contains(&format!("sha1 = \"{sha1}\"")), "{marker}");
    }
    assert_eq!(marker.matches("[[files]]").count(), 2, "{marker}");

    let log = read(forge.file(LOG));
    for line in [
        "Step 1 of 2: a:tool:1",
        "a.tool prints",
        "a.tool complains",
        "Step 1 of 2 ended: exit status: 0",
        "Step 2 of 2 ended: exit status: 0",
    ] {
        assert!(log.lines().any(|one| one == line), "{line} isn't in {log}");
    }
    let own = installed(LoaderKind::Forge, "70.0.1", "26.9", &forge.paths).await;
    let own = own.unwrap();
    assert_eq!(own.profile_id, "26.9-forge-70.0.1");
    assert_eq!(own.log, forge.file(LOG));

    forge.ran();
    let asked = forge.asked_forge().await;
    forge.install().await.unwrap();
    assert_eq!(forge.ran(), Vec::<String>::new());
    assert_eq!(forge.asked_forge().await, asked, "nothing was asked for");
    assert_eq!(read(forge.file(LOG)), log);
    assert_eq!(read(forge.file(MARKER)), marker);
}

#[tokio::test]
async fn an_installed_forge_needs_no_network() {
    let forge = Forge::new().await;
    forge.install().await.unwrap();
    forge.ran();
    // Every server answers 404 now.
    forge.server.reset().await;
    forge.install().await.unwrap();
    assert_eq!(forge.ran(), Vec::<String>::new());
}

/// The game's own jar is there under Forge's name, which Forge leaves out by it.
#[tokio::test]
async fn an_installation_with_forge_starts_it_and_the_next_start_runs_no_processor() {
    let forge = Forge::new().await;
    let store = InstallationStore::new(&forge.paths);
    let loader = Some((LoaderKind::Forge, "70.0.1"));
    let made = store.create_with_loader("Mods", "26.9", loader, Some(700));
    let made = made.await.unwrap();
    let in_data = |name: &str| forge.file(name).display().to_string();
    let own_jar = "versions/26.9-forge-70.0.1/26.9-forge-70.0.1.jar";
    let wanted = [
        "-cp",
        &format!("{}:{}", in_data(PATCHED), in_data(own_jar)),
        "-DignoreList=a-,26.9-forge-70.0.1.jar",
        &format!("-DlibraryDirectory={}", in_data("libraries")),
        "-p",
        &format!(
            "{}:{}",
            in_data("libraries/a/dep.jar"),
            in_data("libraries/b.jar")
        ),
        "-Xmx700M",
        "net.minecraftforge.Main",
        "--username",
        "Steve",
        "--launchTarget",
        "forge_client",
    ];
    let both = ["a.tool", "a.patcher"].as_slice();
    for processors in [both, &[]] {
        let steve = LaunchProfile::Offline {
            name: "Steve".to_owned(),
        };
        let settings = Settings::default();
        let request = PlayRequest::from_installation(made.clone(), &store, &settings, steve);
        let job = play(request, &forge.paths, &forge.client, &Handle::current());
        let game = timeout(LIMIT, job.wait()).await.unwrap().unwrap();
        let ended = timeout(LIMIT, game.wait()).await.unwrap();
        assert_eq!(ended.reason, Reason::Normal);
        let given = read(store.game_folder(&made.id).join("args.txt"));
        assert_eq!(given.lines().collect::<Vec<_>>(), wanted);
        assert_eq!(forge.ran(), processors);
        assert_eq!(read(forge.file(own_jar)), "the game");
    }
}

/// An installer of the oldest kind, for a game whose arguments are one string.
#[tokio::test]
async fn old_forge_starts_with_its_own_arguments_and_the_next_start_downloads_nothing() {
    let forge = Forge::new().await;
    forge.server.reset().await;
    let arguments = "--username ${auth_player_name} --version ${version_name}";
    serve_game_with(&forge.server, "minecraftArguments", arguments.into()).await;
    let dep = serve(&forge.server, MAVEN, "a/dep/1/dep-1.jar", b"dep").await;
    let maven = format!("https://{MAVEN}/");
    let own_name = "net.minecraftforge:forge:26.9-70.0.1";
    let profile = json!({
        "install": {"minecraft": "26.9", "path": own_name, "filePath": "forge-universal.jar"},
        "versionInfo": {"id": "26.9-Forge70.0.1", "inheritsFrom": "26.9", "jar": "26.9",
            "type": "release", "releaseTime": "1960-01-01T00:00:00-0700",
            "mainClass": "net.minecraft.launchwrapper.Launch",
            "minecraftArguments": format!("{arguments} --tweakClass a.FMLTweaker"),
            "libraries": [{"name": own_name, "url": maven},
                          {"name": "a:dep:1", "url": maven, "checksums": [dep["sha1"]]}]}});
    let installer = jar(&[
        ("install_profile.json", &profile.to_string()),
        ("forge-universal.jar", "forge itself"),
    ]);
    serve_installer(&forge.server, &installer).await;

    let store = InstallationStore::new(&forge.paths);
    let loader = Some((LoaderKind::Forge, "70.0.1"));
    let made = store.create_with_loader("Mods", "26.9", loader, None);
    let made = made.await.unwrap();
    let own_jar = "libraries/net/minecraftforge/forge/26.9-70.0.1/forge-26.9-70.0.1.jar";
    let jars = [
        own_jar,
        "libraries/a/dep/1/dep-1.jar",
        "versions/26.9/26.9.jar",
    ];
    let jars = jars.map(|jar| forge.file(jar).display().to_string());
    let mut asked = Vec::new();
    for _ in 0..2 {
        let steve = LaunchProfile::Offline {
            name: "Steve".to_owned(),
        };
        let settings = Settings::default();
        let request = PlayRequest::from_installation(made.clone(), &store, &settings, steve);
        let job = play(request, &forge.paths, &forge.client, &Handle::current());
        let game = timeout(LIMIT, job.wait()).await.unwrap().unwrap();
        let ended = timeout(LIMIT, game.wait()).await.unwrap();
        assert_eq!(ended.reason, Reason::Normal);
        let given = read(store.game_folder(&made.id).join("args.txt"));
        let given: Vec<&str> = given.lines().collect();
        let classpath = given.iter().position(|arg| *arg == "-cp").unwrap() + 1;
        assert_eq!(given[classpath], jars.join(":"));
        let main = given.iter().position(|arg| arg.ends_with(".Launch"));
        assert_eq!(
            given[main.unwrap()..],
            [
                "net.minecraft.launchwrapper.Launch",
                "--username",
                "Steve",
                "--version",
                "26.9-Forge70.0.1",
                "--tweakClass",
                "a.FMLTweaker"
            ]
        );
        assert_eq!(read(forge.file(own_jar)), "forge itself");
        asked.push(forge.asked_forge().await);
    }
    assert_eq!(asked[0], asked[1]);
    let folder = fs::read_dir(forge.file("versions/26.9-Forge70.0.1")).unwrap();
    let left: Vec<_> = folder.map(|entry| entry.unwrap().file_name()).collect();
    assert_eq!(
        left,
        ["26.9-Forge70.0.1.json"],
        "no program ran, so no marker"
    );
}

#[tokio::test]
async fn a_deleted_file_sends_the_processors_to_run_again() {
    let forge = Forge::new().await;
    forge.install().await.unwrap();
    assert_eq!(forge.ran(), ["a.tool", "a.patcher"]);
    fs::remove_file(forge.file(NAMES)).unwrap();
    fs::write(forge.file("slow"), "").unwrap();

    let job = forge.start(Verify::Quick);
    let mut progress = job.progress.clone();
    let prepares = progress.wait_for(|now| now.stage == Stage::PreparingLoader("Forge"));
    timeout(LIMIT, prepares).await.unwrap().unwrap();
    timeout(LIMIT, job.wait()).await.unwrap().unwrap();
    // The jar was there, with the SHA-1 its processor promises.
    assert_eq!(forge.ran(), ["a.tool"]);
    assert_eq!(read(forge.file(NAMES)), "made by a.tool");
    let skipped = "Step 2 of 2 was skipped: its files are there.";
    let log = read(forge.file(LOG));
    assert!(log.contains(skipped), "{log}");
    assert!(forge.file(MARKER).exists());

    forge.install().await.unwrap();
    assert_eq!(forge.ran(), Vec::<String>::new());
}

#[tokio::test]
async fn another_installer_runs_its_own_processors() {
    let forge = Forge::new().await;
    forge.install().await.unwrap();
    forge.ran();
    let before = read(forge.file(MARKER));
    forge.server.reset().await;
    serve_game(&forge.server).await;
    serve_forge(&forge.server, "second").await;
    let repaired = forge.start(Verify::Full).wait();
    timeout(LIMIT, repaired).await.unwrap().unwrap();
    assert_eq!(forge.ran(), ["a.tool"]);
    assert_ne!(read(forge.file(MARKER)), before);
}

#[tokio::test]
async fn a_processor_that_fails_stops_the_install_and_leaves_nothing_it_made() {
    let forge = Forge::new().await;
    let fail = forge.file("fail-a.patcher");
    fs::write(&fail, "").unwrap();
    let err = forge.install().await.unwrap_err();
    assert_eq!(
        err.sentence(),
        format!(
            "Setting up Forge failed at step 2 of 2. Details are in {}.",
            forge.file(LOG).display()
        )
    );
    let log = read(forge.file(LOG));
    assert!(log.contains("Step 2 of 2 ended: exit status: 3"), "{log}");
    forge.assert_nothing_is_left();
    assert!(!forge.file(PROFILE).exists());

    fs::remove_file(fail).unwrap();
    forge.ran();
    forge.install().await.unwrap();
    assert_eq!(forge.ran(), ["a.tool", "a.patcher"]);
}

#[tokio::test]
async fn a_file_with_the_wrong_checksum_is_deleted() {
    let forge = Forge::new().await;
    fs::write(forge.file("wrong-a.patcher"), "").unwrap();
    let err = forge.install().await.unwrap_err();
    assert_eq!(
        err.sentence(),
        "Forge's setup made a file that doesn't match its checksum. It runs again next time."
    );
    forge.assert_nothing_is_left();
}

#[tokio::test]
async fn without_the_internet_the_download_of_the_names_says_so() {
    let mut forge = Forge::new().await;
    fs::write(forge.file("fail-a.tool"), "").unwrap();
    let err = forge.install().await.unwrap_err();
    let sentence = err.sentence();
    assert!(
        sentence.starts_with("Setting up Forge failed at step 1 of 2."),
        "the server is up: {sentence}"
    );

    // Everything else is on disk by now. Nobody answers at that port.
    let endpoints = Endpoints::mock("http://127.0.0.1:9").unwrap();
    let options = ClientOptions {
        retry_delays: Vec::new(),
        ..ClientOptions::default()
    };
    forge.client = Client::new(endpoints, &user_agent(None), options).unwrap();
    let err = forge.install().await.unwrap_err();
    assert_eq!(
        err.sentence(),
        "Setting up Forge needs the internet once: it downloads Mojang's mappings."
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_installs_at_once_run_the_processors_once() {
    let forge = Forge::new().await;
    fs::write(forge.file("slow"), "").unwrap();
    // Long enough for the other to ask too, if it didn't wait.
    let slowly = ResponseTemplate::new(200)
        .set_body_bytes(JAVA)
        .set_delay(Duration::from_millis(300));
    Mock::given(path(format!("/{DATA}/java")))
        .respond_with(slowly)
        .with_priority(1)
        .mount(&forge.server)
        .await;
    let (one, other) = (forge.start(Verify::Quick), forge.start(Verify::Quick));
    timeout(LIMIT, one.wait()).await.unwrap().unwrap();
    timeout(LIMIT, other.wait()).await.unwrap().unwrap();
    assert_eq!(forge.ran(), ["a.tool", "a.patcher"]);
    let requests = forge.server.received_requests().await.unwrap();
    let asked = requests.iter().map(|request| request.url.path());
    let java = asked.filter(|asked| asked.ends_with("/java"));
    assert_eq!(java.count(), 1, "one install after the other");
}

#[tokio::test]
async fn a_cancel_ends_the_processor_and_leaves_nothing_it_made() {
    let forge = Forge::new().await;
    fs::write(forge.file("wait-a.patcher"), "").unwrap();
    let job = forge.start(Verify::Quick);
    let waiting = forge.file("waiting");
    let started = async {
        while fs::read_to_string(&waiting).map_or(0, |text| text.len()) < 2 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(LIMIT, started).await.unwrap();
    let process = PathBuf::from("/proc").join(read(&waiting).trim());
    assert!(process.exists());
    job.cancel.cancel();
    let err = timeout(LIMIT, job.wait()).await.unwrap().unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Cancelled);
    assert!(!process.exists());
    forge.assert_nothing_is_left();
}

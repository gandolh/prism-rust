//! Starts real programs in the place of Java. They are here and not beside the code because a child
//! process holds the files its parent has open for a moment, which breaks the test of the data
//! folder's lock.
//!
//! Unix only: a shell script stands in for Java, and Windows has none. On Windows the game itself is
//! the check.
#![cfg(test)]
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, fs};

use prism_rust_core::auth::Secret;
use prism_rust_core::launch::args::LaunchCommand;
use prism_rust_core::launch::crash::Reason;
use prism_rust_core::launch::mask::Mask;
use prism_rust_core::launch::{GameExit, process};
use uuid::Uuid;

fn read(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path.as_ref())
        .unwrap_or_else(|err| panic!("{}: {err}", path.as_ref().display()))
}

/// The script goes to `sh` as text: running a file that was just written can fail on Linux.
fn shell(script: &str, folder: &Path) -> LaunchCommand {
    LaunchCommand {
        program: PathBuf::from("/bin/sh"),
        args: vec!["-c".to_owned(), script.to_owned()],
        args_in_file: 0,
        cwd: folder.to_owned(),
        env_remove: Vec::new(),
        mask: Mask::default(),
    }
}

#[tokio::test]
async fn an_exit_is_noticed_while_a_child_of_the_game_holds_its_output() {
    let folder = tempfile::tempdir().unwrap();
    let natives = folder.path().join("natives");
    fs::create_dir(&natives).unwrap();
    // More lines than a pipe holds: a pipe nobody reads would stop the script here.
    let script = r#"
        seq 1 20000
        echo '<log4j:Event logger="a.B" timestamp="1" level="INFO" thread="main">'
        echo '  <log4j:Message><![CDATA[Setting user: Steve]]></log4j:Message>'
        echo '</log4j:Event>'
        echo 'from the other pipe' >&2
        printf 'no line end'
        sleep 30 &
        exit 3"#;
    let started = Instant::now();
    let output = folder.path().join("out.log");
    let game = process::start(&shell(script, folder.path()), natives.clone(), output, None)
        .await
        .unwrap();
    let ended = game.wait().await;
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "waited for `sleep`"
    );
    assert_eq!(ended.exit, GameExit::Code(3));
    assert_eq!(ended.reason, Reason::GameCrashed { has_mods: false });
    assert_eq!(game.wait().await, ended, "asked again");
    assert!(!natives.exists());

    let printed = read(&game.output_path);
    let mut lines: Vec<&str> = printed.lines().collect();
    // The two pipes are read side by side.
    let other = lines.iter().position(|line| *line == "from the other pipe");
    lines.remove(other.unwrap());
    assert_eq!(lines.len(), 20_002);
    assert_eq!(
        lines[19_998..],
        [
            "19999",
            "20000",
            "[main/INFO]: Setting user: Steve",
            "no line end"
        ]
    );
}

#[tokio::test]
async fn a_game_that_a_signal_ended_says_which() {
    let folder = tempfile::tempdir().unwrap();
    let natives = folder.path().join("natives");
    fs::create_dir(&natives).unwrap();
    let command = shell("kill -KILL $$", folder.path());
    let game = process::start(&command, natives, folder.path().join("out.log"), None)
        .await
        .unwrap();
    let ended = game.wait().await;
    assert_eq!(ended.exit, GameExit::Signal(9));
    assert_eq!(ended.reason, Reason::StoppedBySystem);
}

/// `cat` stands in for Java: a folder named `@` leads it to the file that Java finds behind the `@`.
#[tokio::test]
async fn arguments_too_long_for_a_command_line_are_in_a_file_until_the_game_ends() {
    let folder = tempfile::tempdir().unwrap();
    let natives = folder.path().join("natives");
    fs::create_dir(&natives).unwrap();
    std::os::unix::fs::symlink("/", folder.path().join("@")).unwrap();
    fs::write(folder.path().join("a.Main"), "the main class\n").unwrap();
    let args = [
        "-cp",
        r"C:\My Games\a.jar;C:\b.jar",
        r#"-Dq="x" #1"#,
        "",
        "a.Main",
    ];
    let command = LaunchCommand {
        program: PathBuf::from("/bin/cat"),
        args: args.map(str::to_owned).to_vec(),
        args_in_file: 4,
        ..shell("", folder.path())
    };
    let output = folder.path().join("out.log");
    let game = process::start(&command, natives.clone(), output, None)
        .await
        .unwrap();
    game.wait().await;
    let wanted = r#""-cp"
"C:\\My Games\\a.jar;C:\\b.jar"
"-Dq=\"x\" #1"
""
the main class
"#;
    assert_eq!(read(&game.output_path), wanted);
    assert!(!natives.exists());
}

/// The report's time is far ahead, so that a clock that is set back can't make it an old one.
#[tokio::test]
async fn why_the_game_crashed_comes_from_its_folder_and_its_last_words() {
    let folder = tempfile::tempdir().unwrap();
    let natives = folder.path().join("natives");
    fs::create_dir(&natives).unwrap();
    let script = r#"
        mkdir crash-reports
        echo '---- Minecraft Crash Report ----' > crash-reports/crash-now-client.txt
        touch -t 210001010000 crash-reports/crash-now-client.txt
        printf 'java.lang.OutOfMemoryError: Java heap space' >&2
        exit 1"#;
    let output = folder.path().join("out.log");
    let game = process::start(&shell(script, folder.path()), natives, output.clone(), None)
        .await
        .unwrap();
    let ended = game.wait().await;
    assert_eq!(ended.reason, Reason::OutOfMemory);
    let report = folder.path().join("crash-reports/crash-now-client.txt");
    assert_eq!(
        (ended.crash_file, ended.output_file),
        (Some(report), output)
    );
}

#[tokio::test]
async fn a_report_of_javas_with_the_token_is_not_the_one_to_open() {
    let folder = tempfile::tempdir().unwrap();
    let natives = folder.path().join("natives");
    fs::create_dir(&natives).unwrap();
    let script = r#"
        echo 'java_command: a.Main --accessToken made-up.access-token.not-a-real-one' > hs_err_pid1.log
        touch -t 210001010000 hs_err_pid1.log
        exit 1"#;
    let token = Secret::new("made-up.access-token.not-a-real-one");
    let command = LaunchCommand {
        mask: Mask::new(Uuid::nil(), Some(&token)),
        ..shell(script, folder.path())
    };
    let output = folder.path().join("out.log");
    let game = process::start(&command, natives, output, None)
        .await
        .unwrap();
    let copy = folder.path().join("launcher-crash.log");
    assert_eq!(game.wait().await.crash_file, Some(copy.clone()));
    assert_eq!(
        read(copy),
        "java_command: a.Main --accessToken <ACCESS TOKEN>\n"
    );
}

/// From nothing on disk to a running game and its end, with a local server in Mojang's place.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod whole_start {
    use std::io::{Cursor, Write};
    use std::process::Command;
    use std::sync::{Arc, Mutex};
    use std::time::SystemTime;

    use prism_rust_core::auth::Secret;
    use prism_rust_core::auth::accounts::{AccountList, OfflinePolicy};
    use prism_rust_core::auth::chain::{Profile, SignedIn};
    use prism_rust_core::auth::fake::{
        CLIENT_ID, Call, FakeServices, PLAYER_ID, PLAYER_NAME, Trouble,
    };
    use prism_rust_core::auth::secret_store::MemoryStore;
    use prism_rust_core::build_info::user_agent;
    use prism_rust_core::endpoints::Endpoints;
    use prism_rust_core::error::ErrorKind;
    use prism_rust_core::installation::InstallationStore;
    use prism_rust_core::launch::{
        LaunchProfile, PlayRequest, Source, is_running, play, play_with_accounts,
    };
    use prism_rust_core::loader::LoaderKind;
    use prism_rust_core::modplatform::modrinth::{
        InstallPlan, ModInstaller, ModUpdater, Modrinth, PresentMod,
    };
    use prism_rust_core::mods::{Allow, ModStore};
    use prism_rust_core::net::client::{Client, ClientOptions};
    use prism_rust_core::net::download::{DownloadOptions, Hash};
    use prism_rust_core::paths::DataPaths;
    use prism_rust_core::settings::Settings;
    use prism_rust_core::task::JobEvent;
    use serde_json::{Value, json};
    use sha1::{Digest, Sha1};
    use tokio::runtime::Handle;
    use tracing::level_filters::LevelFilter;
    use tracing::subscriber::set_default;
    use uuid::Uuid;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};
    use zip::ZipWriter;
    use zip::result::ZipResult;
    use zip::write::SimpleFileOptions;

    use super::*;

    const META: &str = "piston-meta.mojang.com";
    const DATA: &str = "piston-data.mojang.com";
    const JAVA_INDEX: &str =
        "v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
    const INSIDE: &str = "PRISM_RUST_TEST_INSIDE";
    const CLEARED: [&str; 8] = [
        "JAVA_TOOL_OPTIONS",
        "_JAVA_OPTIONS",
        "JAVA_OPTIONS",
        "JAVA_HOME",
        "JRE_HOME",
        "CLASSPATH",
        "JAVA_ARGS",
        "CONFIGPATH",
    ];
    /// Leaves what it was given in its own folder, where the test reads it.
    const JAVA: &str = r#"#!/bin/sh
printf '%s\n' "$@" > args.txt
env > env.txt
ls natives > natives.txt
echo '<log4j:Event level="INFO" thread="main"><log4j:Message><![CDATA[hello]]></log4j:Message></log4j:Event>'
"#;

    /// Runs until the test puts a file named `stop` in its folder.
    const JAVA_THAT_WAITS: &str = r#"#!/bin/sh
printf '%s\n' "$@" > args.txt
tries=0
while [ ! -e stop ] && [ $tries -lt 1200 ]; do sleep 0.05; tries=$((tries + 1)); done
"#;

    /// Repeats what it was given on both pipes, and the player's id the way Java writes it.
    const JAVA_THAT_TALKS: &str = r#"#!/bin/sh
printf '%s\n' "$@" > args.txt
echo "(Session ID is $4)"
echo "$*" >&2
id=$(echo "$6" | sed -E 's/(.{8})(.{4})(.{4})(.{4})/\1-\2-\3-\4-/')
echo "<log4j:Event level=\"INFO\" thread=\"main\"><log4j:Message><![CDATA[UUID of player is $id, token:$2:$id]]></log4j:Message></log4j:Event>"
"#;

    /// The body goes on the server, and what a version file says about it comes back.
    async fn serve(server: &MockServer, host: &str, name: &str, body: &[u8]) -> Value {
        Mock::given(path(format!("/{host}/{name}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
            .mount(server)
            .await;
        let sha1 = Hash::Sha1(Sha1::digest(body).into()).to_string();
        json!({"url": format!("https://{host}/{name}"), "sha1": sha1, "size": body.len()})
    }

    async fn serve_json(server: &MockServer, host: &str, name: &str, body: &Value) -> Value {
        serve(server, host, name, body.to_string().as_bytes()).await
    }

    fn with(mut listed: Value, key: &str, value: &str) -> Value {
        listed[key] = value.into();
        listed
    }

    fn jar_with(name: &str) -> ZipResult<Vec<u8>> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(b"native code")?;
        Ok(zip.finish()?.into_inner())
    }

    /// A version with one library, one natives jar and a Java that is a script.
    async fn mojang(natives_jar: &[u8], java: &str) -> MockServer {
        let arguments = json!({
            "jvm": ["-Dnatives=${natives_directory}", "-cp", "${classpath}"],
            "game": ["--username", "${auth_player_name}", "--gameDir", "${game_directory}"]
        });
        mojang_with(natives_jar, java, &arguments).await
    }

    async fn mojang_with(natives_jar: &[u8], java: &str, arguments: &Value) -> MockServer {
        let server = MockServer::start().await;
        let libraries = "libraries.minecraft.net";
        let native = serve(&server, libraries, "b-natives.jar", natives_jar).await;
        let plain = serve(&server, libraries, "a.jar", b"a library").await;
        let client = serve(&server, DATA, "client.jar", b"the game").await;
        let assets = serve_json(&server, META, "7.json", &json!({"objects": {}})).await;

        let java = serve(&server, DATA, "java", java.as_bytes()).await;
        let java = json!({"files": {"bin/java":
            {"type": "file", "executable": true, "downloads": {"raw": java}}}});
        let java = serve_json(&server, META, "java.json", &java).await;
        let index = json!({"linux": {"jre-test": [{"manifest": java, "version": {"name": "9"}}]}});
        serve_json(&server, "launchermeta.mojang.com", JAVA_INDEX, &index).await;

        let version = json!({
            "id": "26.9",
            "type": "release",
            "mainClass": "net.minecraft.Main",
            "javaVersion": {"component": "jre-test", "majorVersion": 9},
            "arguments": arguments,
            "libraries": [
                {"name": "a:a:1", "downloads": {"artifact": with(plain, "path", "a.jar")}},
                {"name": "b:b:1", "natives": {"linux": "natives"},
                 "downloads": {"classifiers": {"natives": with(native, "path", "b.jar")}}}
            ],
            "downloads": {"client": client},
            "assetIndex": with(assets, "id", "7")
        });
        let listed = serve_json(&server, META, "26.9.json", &version).await;
        let time = "2026-12-22T00:00:00+00:00";
        let list = json!({
            "latest": {"release": "26.9", "snapshot": "26.9"},
            "versions": [{"id": "26.9", "type": "release", "url": listed["url"],
                          "sha1": listed["sha1"], "time": time, "releaseTime": time}]
        });
        serve_json(&server, META, "mc/game/version_manifest_v2.json", &list).await;
        server
    }

    /// One of these tests as a program of its own, which finds [`INSIDE`] set.
    fn alone(test: &str) -> Command {
        let mut command = Command::new(env::current_exe().unwrap());
        command
            .args(["--exact", "--nocapture"])
            .arg(format!("whole_start::{test}"))
            .env(INSIDE, "1");
        command
    }

    /// The variables have to be set before the launcher starts, so this test runs itself again with
    /// them, as a program of its own.
    #[tokio::test]
    async fn the_game_starts_in_its_folder_with_a_clean_environment() {
        if env::var_os(INSIDE).is_none() {
            let ran = alone("the_game_starts_in_its_folder_with_a_clean_environment")
                .envs(CLEARED.map(|name| (name, "from another program")))
                .env("LD_LIBRARY_PATH", "/the/players/own")
                .output()
                .unwrap();
            let printed = String::from_utf8_lossy(&ran.stdout);
            assert!(ran.status.success(), "{printed}");
            return;
        }
        let natives_jar = jar_with("liblwjgl.so").unwrap();
        let server = mojang(&natives_jar, JAVA).await;
        let folder = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(folder.path().join("data"))).unwrap();
        paths.ensure().unwrap();
        let endpoints = Endpoints::mock(&server.uri()).unwrap();
        let client = Client::new(endpoints, &user_agent(None), ClientOptions::default()).unwrap();
        let game_dir = folder.path().join("My Games");
        let request = PlayRequest {
            source: Source::Version("26.9".to_owned()),
            game_dir: game_dir.clone(),
            profile: LaunchProfile::Offline {
                name: "Steve".to_owned(),
            },
            memory_mb: Some(512),
            join: None,
        };
        let job = play(request, &paths, &client, &Handle::current());
        let game = job.wait().await.unwrap();
        assert_eq!(game.wait().await.reason, Reason::Normal);

        let shown = |path: PathBuf| path.display().to_string();
        let libraries = shown(paths.libraries().join("a.jar"));
        let jar = shown(paths.versions().join("26.9").join("26.9.jar"));
        let args = [
            &format!("-Dnatives={}/natives", game_dir.display()),
            "-cp",
            &format!("{libraries}:{jar}"),
            "-Xmx512M",
            "net.minecraft.Main",
            "--username",
            "Steve",
            "--gameDir",
            &shown(game_dir.clone()),
        ];
        // Written to the current folder, so the game folder was that.
        let given = read(game_dir.join("args.txt"));
        assert_eq!(given.lines().collect::<Vec<_>>(), args);

        let given = read(game_dir.join("env.txt"));
        let value = |name: &str| given.lines().find_map(|line| line.strip_prefix(name));
        for name in CLEARED {
            assert_eq!(value(&format!("{name}=")), None, "{name}");
        }
        assert_eq!(value("LD_LIBRARY_PATH="), Some("/the/players/own"));

        assert_eq!(
            read(game_dir.join("natives.txt")),
            "java\njna\nliblwjgl.so\nlwjgl\nnetty\n"
        );
        assert!(!game_dir.join("natives").exists());
        assert_eq!(game.output_path, game_dir.join("logs/launcher-output.log"));
        assert_eq!(read(&game.output_path), "[main/INFO]: hello\n");
    }

    #[tokio::test]
    async fn an_installation_runs_until_wait_returns_and_cant_be_deleted_before() {
        let natives_jar = jar_with("liblwjgl.so").unwrap();
        let server = mojang(&natives_jar, JAVA_THAT_WAITS).await;
        let folder = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(folder.path().join("data"))).unwrap();
        paths.ensure().unwrap();
        let endpoints = Endpoints::mock(&server.uri()).unwrap();
        let client = Client::new(endpoints, &user_agent(None), ClientOptions::default()).unwrap();
        let store = InstallationStore::new(&paths);
        let made = store.create("Survival", "26.9", None).await.unwrap();
        let other = store.create("Creative", "26.9", Some(900)).await.unwrap();
        let settings = Settings {
            default_memory_mb: Some(700),
            ..Settings::default()
        };
        let steve = || LaunchProfile::Offline {
            name: "Steve".to_owned(),
        };
        let own = PlayRequest::from_installation(other, &store, &settings, steve());
        assert_eq!(own.memory_mb, Some(900));

        let request = PlayRequest::from_installation(made.clone(), &store, &settings, steve());
        assert!(!is_running(&made.id));
        let job = play(request, &paths, &client, &Handle::current());
        let game = job.wait().await.unwrap();
        assert!(is_running(&made.id));
        let refused = store.delete(&made.id).await.unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::GameRunning);
        assert_eq!(store.get(&made.id).await.unwrap(), made);

        let game_dir = store.game_folder(&made.id);
        fs::write(game_dir.join("stop"), "").unwrap();
        assert_eq!(game.wait().await.reason, Reason::Normal);
        assert!(!is_running(&made.id));
        assert!(
            read(game_dir.join("args.txt"))
                .lines()
                .any(|arg| arg == "-Xmx700M")
        );
        store.delete(&made.id).await.unwrap();
        assert!(!store.folder(&made.id).exists());
    }

    /// The game finds the mods in its folder, and until it has ended they stay as they are.
    #[tokio::test]
    async fn mods_are_the_games_while_it_runs() {
        const JAVA: &str = r#"#!/bin/sh
ls mods > mods.txt
tries=0
while [ ! -e stop ] && [ $tries -lt 1200 ]; do sleep 0.05; tries=$((tries + 1)); done
"#;
        let natives_jar = jar_with("liblwjgl.so").unwrap();
        let server = mojang(&natives_jar, JAVA).await;
        let installed = Installed::new(&server);
        let made = installed.store.create("Mods", "26.9", None).await.unwrap();
        let store = Arc::new(InstallationStore::new(&installed.paths));
        let mods = Arc::new(ModStore::new(store));
        let modrinth = Modrinth::new(installed.client.clone(), &installed.paths);
        let installer = Arc::new(ModInstaller::new(Arc::new(modrinth), Arc::clone(&mods)));
        let yes = Allow {
            replace: true,
            misfit: true,
        };
        for name in ["lamps.jar", "wires.jar"] {
            let source = installed.folder.path().join(name);
            fs::write(&source, jar_with("a.class").unwrap()).unwrap();
            mods.add_file(&made, &source, yes).await.unwrap();
        }
        let off = mods.set_enabled(&made, "wires.jar", false).await.unwrap();

        let steve = LaunchProfile::Offline {
            name: "Steve".to_owned(),
        };
        let settings = Settings::default();
        let request =
            PlayRequest::from_installation(made.clone(), &installed.store, &settings, steve);
        let job = play(
            request,
            &installed.paths,
            &installed.client,
            &Handle::current(),
        );
        let game = job.wait().await.unwrap();
        let game_dir = installed.store.game_folder(&made.id);
        let source = installed.folder.path().join("wires.jar");
        let wires = PresentMod {
            title: "Wires".to_owned(),
            file_name: off.clone(),
        };
        let plan = InstallPlan {
            installation: made.clone(),
            title: "Wires".to_owned(),
            add: Vec::new(),
            already_there: Vec::new(),
            switch_on: vec![wires],
        };
        let options = DownloadOptions::new(&installed.paths, 1);
        let install = installer.run_install(plan, options.clone(), &Handle::current());
        let updater = ModUpdater::new(Arc::clone(&installer), Arc::clone(&mods));
        let update = updater.apply(made.clone(), Vec::new(), options, &Handle::current());
        for refused in [
            install.wait().await.err(),
            update.wait().await.err(),
            mods.set_enabled(&made, "lamps.jar", false).await.err(),
            mods.set_enabled(&made, &off, true).await.err(),
            mods.remove(&made, "lamps.jar").await.err(),
            mods.add_file(&made, &source, yes).await.err(),
        ] {
            assert_eq!(refused.unwrap().kind(), ErrorKind::GameRunning);
        }
        let listed = mods.list(&made).await.unwrap();
        let files: Vec<_> = listed.iter().map(|one| &*one.file_name).collect();
        assert_eq!(files, ["lamps.jar", "wires.jar.disabled"]);

        fs::write(game_dir.join("stop"), "").unwrap();
        assert_eq!(game.wait().await.reason, Reason::Normal);
        assert_eq!(
            read(game_dir.join("mods.txt")),
            "lamps.jar\nwires.jar.disabled\n"
        );
        mods.remove(&made, "lamps.jar").await.unwrap();
    }

    /// A folder with installations and nothing downloaded, and what a start of one needs.
    struct Installed {
        folder: tempfile::TempDir,
        paths: DataPaths,
        client: Client,
        store: InstallationStore,
    }

    impl Installed {
        fn new(server: &MockServer) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let paths = DataPaths::current(Some(folder.path().join("data"))).unwrap();
            paths.ensure().unwrap();
            let endpoints = Endpoints::mock(&server.uri()).unwrap();
            let options = ClientOptions::default();
            Self {
                store: InstallationStore::new(&paths),
                client: Client::new(endpoints, &user_agent(None), options).unwrap(),
                paths,
                folder,
            }
        }

        /// Starts it, waits for its end and says what Java was given.
        async fn arguments_of(&self, id: &str) -> Vec<String> {
            let steve = LaunchProfile::Offline {
                name: "Steve".to_owned(),
            };
            let settings = Settings {
                default_memory_mb: Some(700),
                ..Settings::default()
            };
            let installation = self.store.get(id).await.unwrap();
            let request =
                PlayRequest::from_installation(installation, &self.store, &settings, steve);
            let job = play(request, &self.paths, &self.client, &Handle::current());
            let game = job.wait().await.unwrap();
            assert_eq!(game.wait().await.reason, Reason::Normal);
            let given = read(self.store.game_folder(id).join("args.txt"));
            given.lines().map(str::to_owned).collect()
        }

        fn shown(&self, path: &str) -> String {
            self.folder
                .path()
                .join("data")
                .join(path)
                .display()
                .to_string()
        }
    }

    /// The whole merge at once: a profile that lost to the game's file would start the game without
    /// its loader, and nothing would say so.
    #[tokio::test]
    async fn an_installation_with_fabric_starts_the_loader() {
        let natives_jar = jar_with("liblwjgl.so").unwrap();
        let server = mojang(&natives_jar, JAVA).await;
        let maven = "maven.fabricmc.net";
        let loader = "net/fabricmc/fabric-loader/0.20.1/fabric-loader-0.20.1.jar";
        let served = serve(&server, maven, loader, b"the loader").await;
        let sha1 = served["sha1"].as_str().unwrap().as_bytes();
        serve(&server, maven, &format!("{loader}.sha1"), sha1).await;
        let newer = serve(&server, maven, "a/a/2/a-2.jar", b"a newer library").await;
        let repository = "https://maven.fabricmc.net/";
        let profile = json!({
            "id": "fabric-loader-0.20.1-26.9",
            "inheritsFrom": "26.9",
            "type": "release",
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "arguments": {"game": [], "jvm": ["-DFabricMcEmu= net.minecraft.client.main.Main "]},
            "libraries": [
                {"name": "a:a:2", "url": repository, "sha1": newer["sha1"], "size": newer["size"]},
                {"name": "net.fabricmc:fabric-loader:0.20.1", "url": repository}
            ]
        });
        let at = "v2/versions/loader/26.9/0.20.1/profile/json";
        serve_json(&server, "meta.fabricmc.net", at, &profile).await;

        let installed = Installed::new(&server);
        let loader = Some((LoaderKind::Fabric, "0.20.1"));
        let made = installed
            .store
            .create_with_loader("Mods", "26.9", loader, None);
        let id = made.await.unwrap().id;
        let game_dir = format!("installations/{id}/minecraft");
        let classpath = [
            "libraries/a/a/2/a-2.jar",
            "libraries/net/fabricmc/fabric-loader/0.20.1/fabric-loader-0.20.1.jar",
            "versions/26.9/26.9.jar",
        ];
        let wanted = [
            &*format!("-Dnatives={}/natives", installed.shown(&game_dir)),
            "-cp",
            &classpath.map(|jar| installed.shown(jar)).join(":"),
            "-DFabricMcEmu= net.minecraft.client.main.Main ",
            "-Xmx700M",
            "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "--username",
            "Steve",
            "--gameDir",
            &installed.shown(&game_dir),
        ];
        assert_eq!(installed.arguments_of(&id).await, wanted);

        // Nothing but Mojang's list is asked for again.
        server.reset().await;
        assert_eq!(installed.arguments_of(&id).await, wanted);
        let asked = server.received_requests().await.unwrap();
        let asked: Vec<_> = asked.iter().map(|one| one.url.path()).collect();
        assert!(
            !asked.iter().any(|path| path.contains("fabric")),
            "{asked:?}"
        );
    }

    #[tokio::test]
    async fn an_installation_from_before_loaders_plays_as_it_did() {
        let natives_jar = jar_with("liblwjgl.so").unwrap();
        let server = mojang(&natives_jar, JAVA).await;
        let installed = Installed::new(&server);
        let old = include_str!("fixtures/installations/before-loaders.toml");
        let old = old.replace("1.20.1", "26.9");
        let file = installed.store.folder("0000000a").join("installation.toml");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, &old).unwrap();

        let game_dir = installed.shown("installations/0000000a/minecraft");
        let classpath = ["libraries/a.jar", "versions/26.9/26.9.jar"];
        assert_eq!(
            installed.arguments_of("0000000a").await,
            [
                &*format!("-Dnatives={game_dir}/natives"),
                "-cp",
                &classpath.map(|jar| installed.shown(jar)).join(":"),
                "-Xmx3072M",
                "net.minecraft.Main",
                "--username",
                "Steve",
                "--gameDir",
                &game_dir,
            ]
        );
        assert_eq!(read(&file), old);
        let folders = fs::read_dir(installed.paths.versions()).unwrap();
        assert_eq!(folders.count(), 1);
    }

    /// The stand-in's player, whose Minecraft token is too old to play with.
    async fn accounts(services: &FakeServices, paths: &DataPaths) -> AccountList {
        let policy = OfflinePolicy::NeedsOwnedAccount;
        let store = MemoryStore::default();
        let loaded = AccountList::load(paths, services.config(), policy, store).await;
        let accounts = loaded.unwrap().accounts;
        let signed_in = SignedIn {
            profile: Profile {
                uuid: Uuid::try_parse(PLAYER_ID).unwrap(),
                name: PLAYER_NAME.to_owned(),
            },
            minecraft_token: Secret::new("an-old-token"),
            expires_at: SystemTime::now(),
            refresh_token: services.refresh_token(),
            client_id: Secret::new(CLIENT_ID),
        };
        accounts.add_microsoft(signed_in).await.unwrap();
        accounts
    }

    /// Alone too: a line of the log that another test reaches first, with nobody listening, is off for
    /// the whole program.
    #[tokio::test]
    async fn the_game_gets_the_players_sign_in_and_no_file_of_ours_shows_it() {
        if env::var_os(INSIDE).is_none() {
            let test = "the_game_gets_the_players_sign_in_and_no_file_of_ours_shows_it";
            let ran = alone(test).output().unwrap();
            let printed = String::from_utf8_lossy(&ran.stderr);
            assert!(ran.status.success(), "{printed}");
            return;
        }
        // `$2`, `$4` and `$6` of the script: the version's own Java arguments come first.
        let arguments = json!({
            "default-user-jvm": ["--accessToken", "${auth_access_token}",
                                 "--session", "${auth_session}", "--uuid", "${auth_uuid}"],
            "jvm": [],
            "game": ["--username", "${auth_player_name}", "--userType", "${user_type}"]
        });
        let natives_jar = jar_with("liblwjgl.so").unwrap();
        let server = mojang_with(&natives_jar, JAVA_THAT_TALKS, &arguments).await;
        let folder = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(folder.path().join("data"))).unwrap();
        paths.ensure().unwrap();
        let endpoints = Endpoints::mock(&server.uri()).unwrap();
        let client = Client::new(endpoints, &user_agent(None), ClientOptions::default()).unwrap();

        let services = FakeServices::start().await;
        let accounts = accounts(&services, &paths).await;

        let written = Arc::new(Mutex::new(Vec::new()));
        let log = tracing_subscriber::fmt()
            .with_max_level(LevelFilter::TRACE)
            .with_ansi(false)
            .with_writer(Written(Arc::clone(&written)));
        let _log = set_default(log.finish());
        let start = async |name: &str| {
            let request = PlayRequest {
                source: Source::Version("26.9".to_owned()),
                game_dir: folder.path().join(name),
                profile: accounts.active_profile().unwrap(),
                memory_mb: None,
                join: None,
            };
            let handle = Handle::current();
            let job = play_with_accounts(request, &accounts, &paths, &client, &handle);
            let game = job.wait().await.unwrap();
            assert_eq!(game.wait().await.reason, Reason::Normal);
            let given = read(folder.path().join(name).join("args.txt"));
            let given: Vec<String> = given.lines().map(str::to_owned).collect();
            (given, read(&game.output_path))
        };

        let (given, output) = start("online").await;
        let token = given[1].clone();
        assert!(token.starts_with("fake-minecraft-"), "{token}");
        assert!(services.secrets().contains(&token));
        assert_eq!(given[3], format!("token:{token}:{PLAYER_ID}"));
        assert_eq!(given[5], PLAYER_ID);
        assert_eq!(given[given.len() - 3..], [PLAYER_NAME, "--userType", "msa"]);
        let mut lines: Vec<&str> = output.lines().collect();
        lines.sort_unstable();
        assert_eq!(
            lines,
            [
                "(Session ID is <SESSION ID>)",
                "--accessToken <ACCESS TOKEN> --session <SESSION ID> --uuid <PROFILE ID> \
                 net.minecraft.Main --username FakeSteve --userType msa",
                "[main/INFO]: UUID of player is <PROFILE ID>, <SESSION ID>",
            ]
        );

        // The token is still good, so this start is the same but for the services' silence.
        let asked = services.asked().len();
        assert_eq!(start("again").await.0[1], token);
        assert_eq!(services.asked().len(), asked);

        let log = String::from_utf8(written.lock().unwrap().clone()).unwrap();
        let command = "\"--accessToken\", \"<ACCESS TOKEN>\", \"--session\", \"<SESSION ID>\", \
                       \"--uuid\", \"<PROFILE ID>\"";
        assert_eq!(log.matches(command).count(), 2, "{log}");
        assert!(log.contains("refreshing the sign-in took "), "{log}");
        let mut secrets = services.secrets();
        secrets.push(Uuid::try_parse(PLAYER_ID).unwrap().to_string());
        secrets.push(PLAYER_ID.to_owned());
        for secret in secrets {
            assert!(!log.contains(&secret), "{secret} is in the log");
        }
    }

    /// Without its services the account plays as itself, with nothing a server would take.
    #[tokio::test]
    async fn offline_mode_keeps_the_players_name_and_id() {
        let arguments = json!({
            "jvm": [],
            "game": ["${auth_access_token}", "${auth_session}", "${auth_uuid}",
                     "${auth_player_name}", "${user_type}"]
        });
        let natives_jar = jar_with("liblwjgl.so").unwrap();
        let server = mojang_with(&natives_jar, JAVA, &arguments).await;
        let folder = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(folder.path().join("data"))).unwrap();
        paths.ensure().unwrap();
        let endpoints = Endpoints::mock(&server.uri()).unwrap();
        let client = Client::new(endpoints, &user_agent(None), ClientOptions::default()).unwrap();
        let services = FakeServices::start().await;
        services.plan(Call::Token, Trouble::Status(500));
        let accounts = accounts(&services, &paths).await;
        let game_dir = folder.path().join("game");
        let request = PlayRequest {
            source: Source::Version("26.9".to_owned()),
            game_dir: game_dir.clone(),
            profile: accounts.active_profile().unwrap(),
            memory_mb: None,
            join: None,
        };
        let mut job = play_with_accounts(request, &accounts, &paths, &client, &Handle::current());
        let warning = loop {
            match job.events.recv().await.unwrap() {
                JobEvent::Warning(text) => break text,
                other => assert!(matches!(other, JobEvent::Log(_)), "{other:?}"),
            }
        };
        assert_eq!(
            warning,
            "Couldn't reach Microsoft, so the game starts in offline mode. Singleplayer works; \
             online servers will refuse you."
        );
        job.wait().await.unwrap().wait().await;
        let given = read(game_dir.join("args.txt"));
        let given: Vec<&str> = given.lines().collect();
        let player = ["0", "-", PLAYER_ID, PLAYER_NAME, "msa"];
        assert_eq!(given[given.len() - 5..], player);
    }

    /// A log in memory.
    #[derive(Clone)]
    struct Written(Arc<Mutex<Vec<u8>>>);

    impl Write for Written {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().write(bytes)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl tracing_subscriber::fmt::MakeWriter<'_> for Written {
        type Writer = Self;

        fn make_writer(&self) -> Self {
            self.clone()
        }
    }
}

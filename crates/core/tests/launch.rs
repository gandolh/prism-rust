//! Starts real programs in the place of Java. They are here and not beside the code because a child
//! process holds the files its parent has open for a moment, which breaks the test of the data
//! folder's lock.
//!
//! Unix only: a shell script stands in for Java, and Windows has none. On Windows the game itself is
//! the check.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, fs};

use prism_rust_core::launch::args::LaunchCommand;
use prism_rust_core::launch::crash::Reason;
use prism_rust_core::launch::{GameExit, process};

fn read(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path.as_ref())
        .unwrap_or_else(|err| panic!("{}: {err}", path.as_ref().display()))
}

/// The script goes to `sh` as text: running a file that was just written can fail on Linux.
fn shell(script: &str, folder: &Path) -> LaunchCommand {
    LaunchCommand {
        program: PathBuf::from("/bin/sh"),
        args: vec!["-c".to_owned(), script.to_owned()],
        cwd: folder.to_owned(),
        env_remove: Vec::new(),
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

/// From nothing on disk to a running game and its end, with a local server in Mojang's place.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod whole_start {
    use std::io::{Cursor, Write};
    use std::process::Command;

    use prism_rust_core::build_info::user_agent;
    use prism_rust_core::endpoints::Endpoints;
    use prism_rust_core::error::ErrorKind;
    use prism_rust_core::installation::InstallationStore;
    use prism_rust_core::launch::{LaunchProfile, PlayRequest, Source, is_running, play};
    use prism_rust_core::net::client::{Client, ClientOptions};
    use prism_rust_core::net::download::Hash;
    use prism_rust_core::paths::DataPaths;
    use prism_rust_core::settings::Settings;
    use serde_json::{Value, json};
    use sha1::{Digest, Sha1};
    use tokio::runtime::Handle;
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
            "arguments": {
                "jvm": ["-Dnatives=${natives_directory}", "-cp", "${classpath}"],
                "game": ["--username", "${auth_player_name}", "--gameDir", "${game_directory}"]
            },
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

    /// The variables have to be set before the launcher starts, so this test runs itself again with
    /// them, as a program of its own.
    #[tokio::test]
    async fn the_game_starts_in_its_folder_with_a_clean_environment() {
        if env::var_os(INSIDE).is_none() {
            let ran = Command::new(env::current_exe().unwrap())
                .args(["--exact", "--nocapture"])
                .arg("whole_start::the_game_starts_in_its_folder_with_a_clean_environment")
                .env(INSIDE, "1")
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
}

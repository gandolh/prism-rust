//! Runs real programs in the place of Java: a small script that prints what a server prints. The
//! servers here never listen on a port and have no `server.jar`.
#![cfg(test)]
#![cfg(any(unix, windows))]

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;
use std::{fs, thread};

use prism_rust_core::launch::GameExit;
use prism_rust_core::loader::LoaderKind;
use prism_rust_core::paths::DataPaths;
use prism_rust_core::server::{
    EndReason, NewServer, RunningServer, Server, ServerCommand, ServerStore, State, spawn,
};

struct Folder {
    _dir: tempfile::TempDir,
    store: ServerStore,
    server: Server,
}

impl Folder {
    async fn new(operator: Option<&str>) -> Self {
        Self::with(operator, None).await
    }

    async fn with(operator: Option<&str>, loader: Option<LoaderKind>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = ServerStore::new(&DataPaths::current(Some(dir.path().to_owned())).unwrap());
        let new = Server::new(NewServer {
            name: "Stub".to_owned(),
            minecraft: "1.21.1".to_owned(),
            loader: loader.map(|kind| (kind, "1.0.0".to_owned())),
            memory_mb: None,
            port: 25565,
            operator: operator.map(str::to_owned),
        });
        let server = store.create(new.unwrap(), |_, _| async { Ok(()) }).await;
        Self {
            _dir: dir,
            server: server.unwrap(),
            store,
        }
    }

    fn path(&self) -> PathBuf {
        self.store.folder(&self.server.id)
    }

    fn spawn(&self, script: &str) -> RunningServer {
        spawn(&stub(script, &self.path()), &self.server, &self.store).unwrap()
    }
}

/// The script goes to `sh` as text: running a file that was just written can fail on Linux.
#[cfg(unix)]
fn stub(script: &str, folder: &Path) -> ServerCommand {
    ServerCommand {
        program: PathBuf::from("/bin/sh"),
        args: vec!["-c".to_owned(), script.to_owned()],
        cwd: folder.to_owned(),
    }
}

#[cfg(windows)]
fn stub(script: &str, folder: &Path) -> ServerCommand {
    fs::write(folder.join("stub.cmd"), script.replace('\n', "\r\n")).unwrap();
    ServerCommand {
        program: PathBuf::from("cmd.exe"),
        args: ["/D", "/C", "stub.cmd"].map(str::to_owned).to_vec(),
        cwd: folder.to_owned(),
    }
}

fn lines(server: &RunningServer) -> Vec<String> {
    server.console().since(0).0
}

/// Until the server prints a line with these words. A server that ends without them is a failure.
async fn until_printed(server: &RunningServer, words: &str) {
    let mut seen = 0;
    loop {
        let (new, count) = server.console().since(seen);
        if new.iter().any(|line| line.contains(words)) {
            return;
        }
        seen = count;
        tokio::select! {
            () = server.console().more_than(seen) => {}
            ended = server.wait() => panic!("ended without {words:?}: {ended:?}"),
        }
    }
}

async fn until_ready(server: &RunningServer) {
    let mut state = server.state();
    let state = state.wait_for(|state| *state != State::Starting).await;
    assert_eq!(*state.unwrap(), State::Running, "{:?}", lines(server));
}

/// Stops the test's clock until the sender is dropped: a task that blocks keeps it from running ahead,
/// so it moves only by `advance`.
fn hold_clock() -> mpsc::Sender<()> {
    let (release, held) = mpsc::channel::<()>();
    tokio::task::spawn_blocking(move || held.recv());
    tokio::time::pause();
    release
}

const NOT_RUNNING: &str = "The server isn't running, so it can't take commands.";

#[cfg(unix)]
mod on_unix {
    use std::process::Command;

    use tokio::time::advance;

    use prism_rust_core::server::{Ended, is_running};

    use super::*;

    /// Prints what it reads. `first` runs before it is ready.
    fn talking(first: &str) -> String {
        format!(
            r#"
            echo '[12:00:00] [Server thread/INFO]: Starting minecraft server version 1.21.1'
            {first}
            echo '[12:00:01] [Server thread/INFO]: Done (0.5s)! For help, type "help"'
            while read -r line; do
                echo "> $line"
                case "$line" in
                "op "*) echo "[12:00:02] [Server thread/INFO]: Made Steve a server operator" ;;
                stop) exit 0 ;;
                esac
            done
            exit 7"#
        )
    }

    #[tokio::test]
    async fn a_server_gets_ready_makes_its_operator_runs_commands_in_order_and_stops() {
        let folder = Folder::new(Some("steve")).await;
        let id = &folder.server.id;
        // Ready only once it has read a line, which must not be the operator's.
        let server = folder.spawn(&talking("read -r first; echo \"first $first\""));
        assert_eq!(*server.state().borrow(), State::Starting);
        assert!(is_running(id));
        server.send("go").unwrap();
        until_ready(&server).await;
        server.send("/say hi").unwrap();
        let two = server.send("say a\nop Alex").unwrap_err();
        assert_eq!(two.sentence(), "A command can't contain a line break.");
        server.send("list").unwrap();
        until_printed(&server, "> list").await;
        assert_eq!(folder.store.get(id).await.unwrap().pending_op, None);

        let again = spawn(
            &stub("exit 0", &folder.path()),
            &folder.server,
            &folder.store,
        );
        let words = "This server is already running.";
        assert_eq!(again.unwrap_err().sentence(), words);
        let changes = vec![("motd".to_owned(), "x".to_owned())];
        let refused = folder.store.change_properties(id, changes).await;
        let words = "Stop the server before changing its settings.";
        assert_eq!(refused.unwrap_err().sentence(), words);
        let refused = folder.store.delete(id).await.unwrap_err();
        assert_eq!(refused.sentence(), "Stop the server before deleting it.");

        server.stop();
        let ended = server.wait().await;
        assert_eq!(
            lines(&server),
            [
                "[12:00:00] [Server thread/INFO]: Starting minecraft server version 1.21.1",
                "first go",
                "[12:00:01] [Server thread/INFO]: Done (0.5s)! For help, type \"help\"",
                "> op steve",
                "[12:00:02] [Server thread/INFO]: Made Steve a server operator",
                "> say hi",
                "> list",
                "> stop",
            ]
        );
        let clean = Ended {
            reason: EndReason::Stopped,
            exit: GameExit::Code(0),
            crash_report: None,
            last_lines: lines(&server),
            crash: None,
        };
        assert_eq!(ended, clean);
        assert_eq!(server.wait().await, clean, "asked again");
        assert!(!is_running(id));
        assert_eq!(server.send("list").unwrap_err().sentence(), NOT_RUNNING);
        folder.store.delete(id).await.unwrap();
    }

    #[tokio::test]
    async fn an_operator_the_server_doesnt_know_is_tried_again_next_time() {
        let folder = Folder::new(Some("Nobody_7")).await;
        let script = r#"
            echo 'Done (0.5s)! For help, type "help"'
            read -r line; echo "> $line"
            echo '[12:00:02] [Server thread/INFO]: That player does not exist'
            read -r line; exit 0"#;
        let server = folder.spawn(script);
        until_printed(&server, "does not exist").await;
        server.stop();
        assert_eq!(server.wait().await.reason, EndReason::Stopped);
        assert_eq!(lines(&server)[1], "> op Nobody_7");
        let after = folder.store.get(&folder.server.id).await.unwrap();
        assert_eq!(after.pending_op.as_deref(), Some("Nobody_7"));
    }

    #[tokio::test]
    async fn a_server_that_doesnt_stop_is_asked_by_the_system_and_then_ended_whole() {
        let (asked, forced) = (GameExit::Signal(15), GameExit::Signal(9));
        for (deaf_to, exit, loader, seconds) in [
            ("", asked, None, 30),
            ("trap '' TERM", forced, None, 30),
            // Its mods may still be loading.
            ("", asked, Some(LoaderKind::Forge), 120),
            ("", asked, Some(LoaderKind::NeoForge), 120),
            ("", asked, Some(LoaderKind::Fabric), 30),
        ] {
            let folder = Folder::with(None, loader).await;
            let server = folder.spawn(&format!(
                r#"{deaf_to}
                sleep 300 &
                echo "child $!"
                echo 'Done (0.5s)! For help, type "help"'
                while read -r line; do echo "> $line"; done"#
            ));
            until_ready(&server).await;
            let child = lines(&server)[0].strip_prefix("child ").unwrap().to_owned();
            assert!(is_alive(&child));

            let clock = hold_clock();
            server.stop();
            until_printed(&server, "> stop").await;
            advance(Duration::from_secs(seconds - 1)).await;
            server.send("almost").unwrap();
            until_printed(&server, "> almost").await;
            assert_eq!(*server.state().borrow(), State::Stopping);
            advance(Duration::from_secs(2)).await;
            if exit == GameExit::Signal(9) {
                server.send("deaf").unwrap();
                until_printed(&server, "> deaf").await;
                while *server.state().borrow() == State::Stopping {
                    advance(Duration::from_secs(1)).await;
                    thread::sleep(Duration::from_millis(5));
                }
            }
            drop(clock);
            tokio::time::resume();
            let ended = server.wait().await;
            assert_eq!((ended.exit, ended.reason), (exit, EndReason::Forced));
            // `init` takes a moment to bury it.
            let is_gone = (0..100).any(|_| {
                thread::sleep(Duration::from_millis(50));
                !is_alive(&child)
            });
            assert!(is_gone, "what the server started still runs");
        }
    }

    fn is_alive(pid: &str) -> bool {
        let mut kill = Command::new("kill");
        let output = kill.args(["-0", pid]).output();
        output.unwrap().status.success()
    }

    /// Ctrl-C in a terminal goes to the group in front, which is the launcher's.
    #[tokio::test]
    async fn a_server_has_a_group_of_its_own() {
        let folder = Folder::new(None).await;
        let server = folder.spawn("ps -o pgid= -p $$");
        server.wait().await;
        assert_eq!(lines(&server)[0].trim(), server.pid().to_string());
    }

    /// As when the launcher's work ends before the server's.
    #[test]
    fn a_server_nobody_looks_after_any_more_counts_as_ended() {
        let runtime = || {
            let mut runtime = tokio::runtime::Builder::new_current_thread();
            runtime.enable_all().build().unwrap()
        };
        let first = runtime();
        let (_folder, server) = first.block_on(async {
            let folder = Folder::new(None).await;
            let server = folder.spawn(&talking(""));
            until_ready(&server).await;
            (folder, server)
        });
        assert!(is_running(server.id()));
        drop(first);
        assert!(!is_running(server.id()));
        assert_eq!(server.send("list").unwrap_err().sentence(), NOT_RUNNING);
        let ended = runtime().block_on(server.wait());
        assert_eq!(ended.reason, EndReason::Unexpected);
    }

    #[tokio::test]
    async fn how_a_server_ended_is_told_by_what_it_left() {
        let crash = "mkdir -p crash-reports; echo Oops > crash-reports/crash-2.txt";
        let no_memory = "echo 'java.lang.OutOfMemoryError: Java heap space'";
        let eula = "echo '[12:00:00] [ServerMain/WARN]: You need to agree to the EULA in order to \
                    run the server. Go to eula.txt for more info.'";
        for (script, reason, report) in [
            ("exit 3", EndReason::Unexpected, None),
            (
                &*format!("{crash}; exit 1"),
                EndReason::Unexpected,
                Some("crash-reports/crash-2.txt"),
            ),
            (
                &*format!("{crash}; exit 0"),
                EndReason::Unexpected,
                Some("crash-reports/crash-2.txt"),
            ),
            (
                "echo x > hs_err_pid7.log; exit 134",
                EndReason::Unexpected,
                Some("hs_err_pid7.log"),
            ),
            (
                &*format!("{no_memory}; exit 1"),
                EndReason::OutOfMemory,
                None,
            ),
            (
                &*format!("{no_memory} >&2; exit 0"),
                EndReason::Stopped,
                None,
            ),
            (
                "mkdir crash-reports; echo java.lang.OutOfMemoryError > crash-reports/crash-3.txt; \
                 exit 1",
                EndReason::OutOfMemory,
                Some("crash-reports/crash-3.txt"),
            ),
            (eula, EndReason::NeedsEula, None),
            (&*format!("{eula}; exit 1"), EndReason::NeedsEula, None),
        ] {
            let folder = Folder::new(None).await;
            let path = folder.path();
            if report != Some("crash-reports/crash-3.txt") {
                // An earlier start's, with a later time than any of now.
                fs::create_dir(path.join("crash-reports")).unwrap();
                fs::write(path.join("crash-reports/crash-9.txt"), "OutOfMemoryError").unwrap();
            }
            let ended = folder.spawn(script).wait().await;
            assert_eq!(ended.reason, reason, "{script}");
            assert_eq!(
                ended.crash_report,
                report.map(|name| path.join(name)),
                "{script}"
            );
        }
    }

    #[tokio::test]
    async fn a_server_that_prints_much_and_leaves_a_child_is_read_to_its_end() {
        let folder = Folder::new(None).await;
        // More than the pipe and the console hold.
        let script = "sleep 30 & seq 1 20000; printf 'no line end'; exit 3";
        let started = std::time::Instant::now();
        let server = folder.spawn(script);
        let ended = server.wait().await;
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "waited for `sleep`"
        );
        assert_eq!(ended.exit, GameExit::Code(3));
        assert_eq!(server.console().since(0).1, 20_001);
        let kept = lines(&server);
        assert_eq!((kept.len(), kept[0].as_str()), (2_000, "18002"));
        assert_eq!(ended.last_lines.len(), 20);
        assert_eq!(ended.last_lines[18..], ["20000", "no line end"]);
    }
}

#[cfg(windows)]
mod on_windows {
    use tokio::time::advance;

    use super::*;

    const TALKING: &str = r#"@echo off
echo [12:00:01] [Server thread/INFO]: Done (0.5s)! For help, type "help"
if exist deaf start /b ping -n 300 127.0.0.1 > held.txt
:next
set "line="
set /p line=
if errorlevel 1 exit /b 7
echo got %line%
if not exist deaf if "%line%"=="stop" exit /b 0
goto next
"#;

    #[tokio::test]
    async fn a_server_gets_ready_runs_a_command_and_stops() {
        let folder = Folder::new(None).await;
        let server = folder.spawn(TALKING);
        until_ready(&server).await;
        server.send("/say hi").unwrap();
        until_printed(&server, "got say hi").await;
        server.stop();
        let ended = server.wait().await;
        assert_eq!(
            (ended.exit, ended.reason),
            (GameExit::Code(0), EndReason::Stopped)
        );
        assert_eq!(server.send("list").unwrap_err().sentence(), NOT_RUNNING);
    }

    #[tokio::test]
    async fn a_server_that_doesnt_stop_is_ended_with_its_whole_job() {
        let folder = Folder::new(None).await;
        fs::write(folder.path().join("deaf"), "").unwrap();
        let server = folder.spawn(TALKING);
        until_ready(&server).await;
        // `ping` holds this file for as long as it lives, and Windows deletes no file in use.
        let held = folder.path().join("held.txt");
        server.send("started").unwrap();
        until_printed(&server, "got started").await;
        assert!(fs::remove_file(&held).is_err());

        let clock = hold_clock();
        server.stop();
        until_printed(&server, "got stop").await;
        advance(Duration::from_secs(29)).await;
        server.send("29 seconds").unwrap();
        until_printed(&server, "got 29 seconds").await;
        advance(Duration::from_secs(2)).await;
        drop(clock);
        tokio::time::resume();
        let ended = server.wait().await;
        assert_eq!(
            (ended.exit, ended.reason),
            (GameExit::Code(1), EndReason::Forced)
        );
        let is_gone = (0..100).any(|_| {
            thread::sleep(Duration::from_millis(50));
            fs::remove_file(&held).is_ok()
        });
        assert!(is_gone, "what the server started still runs");
    }
}

//! A running server: how it is started, asked to stop, and what its end means.

use std::collections::BTreeSet;
use std::fs;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use process_wrap::tokio::{ChildWrapper, CommandWrap};
use tokio::io::AsyncWriteExt as _;
use tokio::process::ChildStdin;
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, sleep_until, timeout};
use tokio_util::sync::CancellationToken;

use super::console::{Console, command};
use super::crash::{LoadCrash, explain_crash};
use super::eula::EULA_NEEDED;
use super::model::Server;
use super::store::{ServerStore, blocking};
use crate::error::{Error, ErrorKind};
use crate::launch::GameExit;
use crate::launch::game_log;
use crate::loader::LoaderKind;

/// Without it Windows opens a console window for a console program.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(unix)]
const SIGTERM: i32 = 15;
/// What another program's setup would make this Java do: the list the game is started without, from
/// Prism's `launcher/java/JavaUtils.cpp`.
const CLEARED_VARIABLES: [&str; 8] = [
    "JAVA_TOOL_OPTIONS",
    "_JAVA_OPTIONS",
    "JAVA_OPTIONS",
    "JAVA_HOME",
    "JRE_HOME",
    "CLASSPATH",
    "JAVA_ARGS",
    "CONFIGPATH",
];

pub(super) const ALREADY_RUNNING: &str = "This server is already running.";
/// How long a server gets to save its world and end after `stop`.
const AFTER_STOP: Duration = Duration::from_secs(30);
/// The same with Forge or NeoForge, which reads the command only once its mods are loaded.
const AFTER_STOP_WITH_FORGE: Duration = Duration::from_secs(120);
/// How long it gets after each push that follows.
const AFTER_A_PUSH: Duration = Duration::from_secs(15);
/// How long the last output may take once the server is gone.
const LAST_OUTPUT: Duration = Duration::from_secs(1);
const LINES_WAITING: usize = 1024;
const LAST_LINES: usize = 20;
/// How many of the last lines are searched for the mod that stopped a server.
const SEARCHED_LINES: usize = 300;
/// A server that ends this soon after its start may still be stopped by a mod, ready or not.
const WHILE_LOADING: Duration = Duration::from_secs(120);
const MOST_PORTS_TRIED: u16 = 100;
/// Stands for an end the system told us nothing about.
const UNKNOWN_CODE: i32 = -1;

/// 1.12, from which on log4j knows `%msg{nolookups}`.
const V1_12: &str = "2017-06-02T13:50:27+00:00";
/// 1.17, from which on log4j knows the flag.
const V1_17: &str = "2021-06-08T11:00:40+00:00";
/// 1.18.1, the first one without the hole.
const V1_18_1: &str = "2021-12-10T08:23:00+00:00";

/// What closes Log4Shell in a server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Log4jFix {
    /// This version doesn't have the hole.
    None,
    NoLookups,
    /// Mojang's file, which has to be in the server's folder.
    ConfigFile {
        name: &'static str,
        url: &'static str,
        sha1: &'static str,
    },
}

impl Log4jFix {
    /// For Java, before `-jar`.
    pub fn argument(self) -> Option<String> {
        match self {
            Self::None => None,
            Self::NoLookups => Some("-Dlog4j2.formatMsgNoLookups=true".to_owned()),
            Self::ConfigFile { name, .. } => Some(format!("-Dlog4j.configurationFile={name}")),
        }
    }
}

/// The fix a server of this version needs, by the time Mojang released it, so that a snapshot gets
/// one too: the fix of the release before it, which its log4j also knows. Only versions from 1.7.10 on
/// can be asked about.
pub fn log4j_args(game_version: &str, release_time: &str) -> Log4jFix {
    let fix = if release_time >= V1_18_1 {
        Log4jFix::None
    } else if release_time >= V1_17 {
        Log4jFix::NoLookups
    } else if release_time >= V1_12 {
        Log4jFix::ConfigFile {
            name: "log4j2_112-116.xml",
            url: "https://launcher.mojang.com/v1/objects/\
                  02937d122c86ce73319ef9975b58896fc1b491d1/log4j2_112-116.xml",
            sha1: "02937d122c86ce73319ef9975b58896fc1b491d1",
        }
    } else {
        Log4jFix::ConfigFile {
            name: "log4j2_17-111.xml",
            url: "https://launcher.mojang.com/v1/objects/\
                  4bb89a97a66f350bc9f73b3ca8509632682aea2e/log4j2_17-111.xml",
            sha1: "4bb89a97a66f350bc9f73b3ca8509632682aea2e",
        }
    };
    tracing::debug!("a Minecraft {game_version} server's log4j needs: {fix:?}");
    fix
}

/// A program to run as a server, in the server's folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
}

/// Whether a server could listen on this port now.
pub fn is_port_free(port: u16) -> bool {
    // Windows lets one program have a port on every address and another the same one on localhost.
    [Ipv4Addr::UNSPECIFIED, Ipv4Addr::LOCALHOST]
        .iter()
        .all(|address| TcpListener::bind((*address, port)).is_ok())
}

/// The first free one after `port`, of the next hundred.
pub fn next_free_port(port: u16) -> Option<u16> {
    let after = port.checked_add(1)?;
    (after..=port.saturating_add(MOST_PORTS_TRIED)).find(|port| is_port_free(*port))
}

/// Blocks for a moment.
pub(super) fn check_port(port: u16) -> Result<(), Error> {
    if is_port_free(port) {
        return Ok(());
    }
    let instead = match next_free_port(port) {
        Some(free) => format!("Port {free} is free: set server-port to it and start again."),
        None => "Set server-port to another one and start again.".to_owned(),
    };
    let words = format!("Port {port} is already in use. {instead}");
    Err(Error::new(ErrorKind::Invalid, words))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Starting,
    /// Players can join.
    Running,
    Stopping,
    Stopped(Ended),
}

/// How a server ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    pub reason: EndReason,
    pub exit: GameExit,
    /// The server's crash report or Java's, when this run left one.
    pub crash_report: Option<PathBuf>,
    /// The end of what it printed.
    pub last_lines: Vec<String>,
    /// Set when a server with a loader ended with an error while it was loading.
    pub crash: Option<LoadCrash>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndReason {
    /// By `stop`, from whoever.
    Stopped,
    /// The server itself says that nobody accepted Mojang's EULA.
    NeedsEula,
    OutOfMemory,
    /// It was asked to stop and didn't, so it was made to.
    Forced,
    Unexpected,
}

impl EndReason {
    /// The one copy of these words, for the app and the dev CLI.
    pub fn sentence(self) -> &'static str {
        match self {
            Self::Stopped => "The server stopped.",
            Self::NeedsEula => EULA_NEEDED,
            Self::OutOfMemory => {
                "The server ran out of memory. Give it more memory and start it again."
            }
            Self::Forced => {
                "The server took too long to stop, so Prism Rust ended it. \
                 The last minutes of play may be missing."
            }
            Self::Unexpected => "The server stopped unexpectedly.",
        }
    }
}

/// The servers this process runs. The data lock allows one launcher at a time, so they are all there
/// are.
static RUNNING: Mutex<Vec<RunningServer>> = Mutex::new(Vec::new());

fn all_running() -> MutexGuard<'static, Vec<RunningServer>> {
    locked(&RUNNING)
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The server with this id, from its start until it has ended.
pub fn running(id: &str) -> Option<RunningServer> {
    all_running().iter().find(|one| one.id() == id).cloned()
}

pub fn is_running(id: &str) -> bool {
    running(id).is_some()
}

/// Stops every server this process started, side by side, and returns when they have all ended.
pub async fn stop_all() {
    let servers = all_running().clone();
    for server in &servers {
        server.stop();
    }
    for server in &servers {
        server.wait().await;
    }
}

/// A server that was started, whether or not it still runs. Its clones are the same server. It goes
/// on when all of them are dropped.
#[derive(Debug, Clone)]
pub struct RunningServer(Arc<Shared>);

#[derive(Debug)]
struct Shared {
    id: String,
    pid: u32,
    console: Console,
    /// To the task that types. `None` once the server has ended.
    commands: Mutex<Option<mpsc::UnboundedSender<String>>>,
    asked_to_stop: CancellationToken,
    state: watch::Sender<State>,
}

impl RunningServer {
    pub fn id(&self) -> &str {
        &self.0.id
    }

    pub fn pid(&self) -> u32 {
        self.0.pid
    }

    pub fn console(&self) -> &Console {
        &self.0.console
    }

    pub fn state(&self) -> watch::Receiver<State> {
        self.0.state.subscribe()
    }

    /// Types one command into the server's console. One that is still starting runs it when it is
    /// ready; one that has ended refuses it.
    pub fn send(&self, text: &str) -> Result<(), Error> {
        let line = command(text)?.to_owned();
        let commands = locked(&self.0.commands);
        let sent = commands.as_ref().map(|commands| commands.send(line));
        if matches!(sent, Some(Ok(()))) {
            return Ok(());
        }
        let words = "The server isn't running, so it can't take commands.";
        Err(Error::new(ErrorKind::Invalid, words))
    }

    /// Asks the server to stop, and returns at once. One that hasn't stopped after 30 seconds is
    /// made to, and one with Forge or NeoForge after 120.
    pub fn stop(&self) {
        self.0.asked_to_stop.cancel();
    }

    /// Returns when the server has ended and its output is read. Can be asked again.
    pub async fn wait(&self) -> Ended {
        let mut state = self.state();
        let ended = state.wait_for(|state| matches!(state, State::Stopped(_)));
        match ended.await.as_deref() {
            Ok(State::Stopped(ended)) => ended.clone(),
            // Never: `self` holds the sender.
            _ => self.lost(),
        }
    }

    /// For an end nobody saw.
    fn lost(&self) -> Ended {
        Ended {
            reason: EndReason::Unexpected,
            exit: GameExit::Code(UNKNOWN_CODE),
            crash_report: None,
            last_lines: self.0.console.last(LAST_LINES),
            crash: None,
        }
    }

    fn set_state(&self, state: State) {
        self.0.state.send_replace(state);
    }
}

/// Starts `command` as this server and looks after it until it ends. Whoever calls has made sure of
/// the EULA and the port.
pub fn spawn(
    command: &ServerCommand,
    server: &Server,
    store: &ServerStore,
) -> Result<RunningServer, Error> {
    // Held until the server is on the list, so that nobody starts it twice.
    let mut running = all_running();
    if running.iter().any(|one| one.id() == server.id) {
        return Err(Error::new(ErrorKind::Invalid, ALREADY_RUNNING));
    }
    let reports = crash_reports(&command.cwd);
    let mut child = wrapped(command)
        .spawn()
        .map_err(|err| Error::io(&command.program, err))?;

    let (typed, commands) = mpsc::unbounded_channel();
    if let Some(stdin) = child.stdin().take() {
        tokio::spawn(type_commands(stdin, commands));
    }
    let (lines, printed) = mpsc::channel(LINES_WAITING);
    let readers = CancellationToken::new();
    if let Some(pipe) = child.stdout().take() {
        tokio::spawn(game_log::read(pipe, lines.clone(), readers.clone()));
    }
    if let Some(pipe) = child.stderr().take() {
        tokio::spawn(game_log::read(pipe, lines, readers.clone()));
    }
    let started = RunningServer(Arc::new(Shared {
        id: server.id.clone(),
        pid: child.id().unwrap_or_default(),
        console: Console::default(),
        commands: Mutex::new(Some(typed)),
        asked_to_stop: CancellationToken::new(),
        state: watch::Sender::new(State::Starting),
    }));
    running.push(started.clone());
    drop(running);
    let place = Place {
        server: started.clone(),
        ended: None,
    };
    let keeper = Keeper {
        server: started.clone(),
        store: store.clone(),
        folder: command.cwd.clone(),
        reports,
        new_operator: server.pending_op.clone(),
        after_stop: after_stop(server),
        has_loader: server.loader().is_some(),
        started_at: Instant::now(),
        was_ready: false,
        needs_eula: false,
        was_pushed: false,
    };
    tokio::spawn(keeper.look_after(child, printed, readers, place));
    Ok(started)
}

fn after_stop(server: &Server) -> Duration {
    match server.loader() {
        Some((LoaderKind::Forge | LoaderKind::NeoForge, _)) => AFTER_STOP_WITH_FORGE,
        Some((LoaderKind::Fabric | LoaderKind::Quilt, _)) | None => AFTER_STOP,
    }
}

/// In a group of its own, so that Ctrl-C in the launcher's terminal doesn't reach it and all of it
/// can be ended.
fn wrapped(command: &ServerCommand) -> CommandWrap {
    let mut wrapped = CommandWrap::with_new(&command.program, |plain| {
        plain
            .args(&command.args)
            .current_dir(&command.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for name in CLEARED_VARIABLES {
            plain.env_remove(name);
        }
    });
    #[cfg(windows)]
    wrapped
        .wrap(process_wrap::tokio::CreationFlags(CREATE_NO_WINDOW))
        .wrap(process_wrap::tokio::JobObject);
    #[cfg(unix)]
    wrapped.wrap(process_wrap::tokio::ProcessGroup::leader());
    wrapped
}

/// A task of its own, so that a server that doesn't read holds up nothing.
async fn type_commands(mut stdin: ChildStdin, mut commands: mpsc::UnboundedReceiver<String>) {
    while let Some(line) = commands.recv().await {
        let typed = async {
            stdin.write_all(format!("{line}\n").as_bytes()).await?;
            stdin.flush().await
        };
        if let Err(err) = typed.await {
            tracing::info!("the server doesn't take commands any more: {err}");
            return;
        }
    }
}

/// A server's place among the running ones. When it goes, however it goes, the server has ended: a
/// server that nobody looks after any more must not count as running for ever.
struct Place {
    server: RunningServer,
    ended: Option<Ended>,
}

impl Drop for Place {
    fn drop(&mut self) {
        let server = &self.server;
        locked(&server.0.commands).take();
        all_running().retain(|one| !Arc::ptr_eq(&one.0, &server.0));
        let ended = self.ended.take().unwrap_or_else(|| server.lost());
        server.set_state(State::Stopped(ended));
    }
}

/// Looks after one server from its start to its end.
struct Keeper {
    server: RunningServer,
    store: ServerStore,
    folder: PathBuf,
    /// The ones from before this start.
    reports: BTreeSet<PathBuf>,
    new_operator: Option<String>,
    after_stop: Duration,
    has_loader: bool,
    started_at: Instant,
    was_ready: bool,
    needs_eula: bool,
    was_pushed: bool,
}

impl Keeper {
    async fn look_after(
        mut self,
        mut child: Box<dyn ChildWrapper>,
        mut printed: mpsc::Receiver<String>,
        readers: CancellationToken,
        mut place: Place,
    ) {
        let asked_to_stop = self.server.0.asked_to_stop.clone();
        let mut patience: Option<Instant> = None;
        let exit = loop {
            let out_of_patience = async {
                match patience {
                    Some(end) => sleep_until(end).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                // The program itself: one it started may live on and hold its output open.
                exit = child.inner_mut().wait() => break exit,
                Some(line) = printed.recv() => self.read(line).await,
                () = asked_to_stop.cancelled(), if patience.is_none() => {
                    self.server.set_state(State::Stopping);
                    // Refused only when it can't be typed, and then it is pushed.
                    let _ = self.server.send("stop");
                    patience = Some(Instant::now() + self.after_stop);
                }
                () = out_of_patience => {
                    self.push(&mut *child);
                    patience = Some(Instant::now() + AFTER_A_PUSH);
                }
            }
        };
        let exit = exit.map_or_else(
            |err| {
                tracing::warn!("how the server ended is unknown: {err}");
                GameExit::Code(UNKNOWN_CODE)
            },
            GameExit::from,
        );
        let rest = async {
            while let Some(line) = printed.recv().await {
                self.read(line).await;
            }
        };
        if timeout(LAST_OUTPUT, rest).await.is_err() {
            readers.cancel();
            while let Some(line) = printed.recv().await {
                self.read(line).await;
            }
        }
        let id = self.server.id().to_owned();
        let ended = self.explain(exit).await;
        tracing::info!("the server {id} ended: {exit:?}, {:?}", ended.reason);
        place.ended = Some(ended);
    }

    async fn read(&mut self, line: String) {
        let text = message(&line);
        let is_ready = text.starts_with("Done (") && text.contains(")! For help, type \"help\"");
        self.was_ready |= is_ready;
        self.needs_eula |= text.starts_with("You need to agree to the EULA");
        let is_operator = self
            .new_operator
            .as_deref()
            .is_some_and(|name| says_is_operator(text, name));
        self.server.0.console.push(line);
        if is_ready && *self.server.0.state.borrow() == State::Starting {
            // Before anybody else's commands, so that the answer that follows is this one's.
            if let Some(name) = &self.new_operator {
                let _ = self.server.send(&format!("op {name}"));
            }
            self.server.set_state(State::Running);
        }
        if is_operator && let Some(name) = self.new_operator.take() {
            let done = move |server: &mut Server| {
                server.pending_op.take_if(|pending| *pending == name);
            };
            if let Err(err) = self.store.update(self.server.id(), done).await {
                tracing::warn!("the new operator is made again at the next start: {err}");
            }
        }
    }

    /// First politely where the system can, then by force, with everything the server started.
    fn push(&mut self, child: &mut dyn ChildWrapper) {
        #[cfg(unix)]
        let is_first = !self.was_pushed;
        self.was_pushed = true;
        #[cfg(unix)]
        if is_first {
            tracing::warn!(
                "the server {} doesn't stop; asking the system",
                self.server.id()
            );
            if let Err(err) = child.signal(SIGTERM) {
                tracing::warn!("the server can't be asked to end: {err}");
            }
            return;
        }
        tracing::warn!("ending the server {} by force", self.server.id());
        if let Err(err) = child.start_kill() {
            tracing::warn!("the server can't be ended: {err}");
        }
    }

    async fn explain(self, exit: GameExit) -> Ended {
        let is_loading = is_loading(self.was_ready, self.started_at.elapsed());
        let folder = self.folder;
        let before = self.reports;
        // By name, not by time: a clock can go back. The names have the time in them.
        let found = blocking(move || {
            let report = crash_reports(&folder).difference(&before).last().cloned();
            let text = report.as_deref().map(fs::read).and_then(Result::ok);
            Ok((report, text.unwrap_or_default()))
        });
        let (crash_report, text) = found.await.unwrap_or_default();
        let console = &self.server.0.console;
        let is_out_of_memory = |text: &str| text.contains("OutOfMemoryError");
        let reason = if self.needs_eula {
            EndReason::NeedsEula
        } else if exit.is_normal() && crash_report.is_none() && !self.was_pushed {
            EndReason::Stopped
        } else if console.any(is_out_of_memory) || is_out_of_memory(&String::from_utf8_lossy(&text))
        {
            EndReason::OutOfMemory
        } else if self.was_pushed && crash_report.is_none() {
            EndReason::Forced
        } else {
            EndReason::Unexpected
        };
        let is_the_mods =
            self.has_loader && is_loading && reason == EndReason::Unexpected && !exit.is_normal();
        let crash = if is_the_mods {
            let mods = self.store.mods(self.server.id(), None).await;
            let mods = mods.unwrap_or_else(|err| {
                tracing::warn!("the server's mods can't be read: {err}");
                Vec::new()
            });
            let mods: Vec<_> = mods.into_iter().map(|one| one.info).collect();
            let lines = console.last(SEARCHED_LINES);
            let cause = explain_crash(&lines, &String::from_utf8_lossy(&text), &mods);
            Some(cause.map_or(LoadCrash::Unnamed, LoadCrash::Named))
        } else {
            None
        };
        Ended {
            reason,
            exit,
            crash_report,
            last_lines: console.last(LAST_LINES),
            crash,
        }
    }
}

/// Whether a mod may still be what stops a server that has run this long.
fn is_loading(was_ready: bool, uptime: Duration) -> bool {
    !was_ready || uptime <= WHILE_LOADING
}

/// What a line says, after `[12:00:00] [Server thread/INFO]: `. A player's words in the chat never
/// start there: their name does.
fn message(line: &str) -> &str {
    line.split_once("]: ").map_or(line, |(_, message)| message)
}

/// The answers to `op <name>`. The server writes the name as its owner does.
fn says_is_operator(message: &str, name: &str) -> bool {
    // 1.12.2 and older say the second.
    let answers = [
        format!("Made {name} a server operator"),
        format!("Opped {name}"),
    ];
    message.starts_with("Nothing changed.")
        || answers
            .iter()
            .any(|answer| message.eq_ignore_ascii_case(answer))
}

/// Minecraft's reports and Java's own.
fn crash_reports(folder: &Path) -> BTreeSet<PathBuf> {
    let named = |folder: &Path, start: &str, end: &str| -> Vec<PathBuf> {
        let files = fs::read_dir(folder).into_iter().flatten().flatten();
        let fits = |path: &PathBuf| {
            let name = path.file_name().and_then(|name| name.to_str());
            name.is_some_and(|name| name.starts_with(start) && name.ends_with(end))
        };
        files.map(|file| file.path()).filter(fits).collect()
    };
    let mut found = BTreeSet::from_iter(named(folder, "hs_err_pid", ".log"));
    found.extend(named(&folder.join("crash-reports"), "crash-", ".txt"));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_version_gets_the_log4j_fix_mojang_gives_for_it() {
        let old = "-Dlog4j.configurationFile=log4j2_17-111.xml";
        let middle = "-Dlog4j.configurationFile=log4j2_112-116.xml";
        let flag = "-Dlog4j2.formatMsgNoLookups=true";
        for (version, released, wanted) in [
            ("1.7.10", "2014-05-14T17:29:23+00:00", Some(old)),
            ("1.11.2", "2016-12-21T09:29:12+00:00", Some(old)),
            ("1.12", "2017-06-02T13:50:27+00:00", Some(middle)),
            ("1.12.2", "2017-09-18T08:39:46+00:00", Some(middle)),
            ("1.16.5", "2021-01-14T16:05:32+00:00", Some(middle)),
            ("1.17-pre1", "2021-05-27T09:39:21+00:00", Some(middle)),
            ("1.17", "2021-06-08T11:00:40+00:00", Some(flag)),
            ("1.18", "2021-11-30T09:16:29+00:00", Some(flag)),
            ("1.18.1-rc1", "2021-12-07T15:52:47+00:00", Some(flag)),
            ("1.18.1", "2021-12-10T08:23:00+00:00", None),
            ("26.4.1", "2026-12-17T14:36:40+00:00", None),
        ] {
            let fix = log4j_args(version, released);
            assert_eq!(fix.argument().as_deref(), wanted, "{version}");
            if let Log4jFix::ConfigFile { name, url, sha1 } = fix {
                // Mojang names the folder after the file's SHA-1.
                let place = format!("https://launcher.mojang.com/v1/objects/{sha1}/{name}");
                assert_eq!(url, place);
            }
        }
    }

    #[test]
    fn a_server_that_is_ready_and_past_two_minutes_is_not_read_for_a_mod() {
        let after = Duration::from_secs;
        assert!(is_loading(false, after(3600)), "never ready");
        assert!(is_loading(true, after(120)));
        assert!(!is_loading(true, after(121)));
    }

    #[test]
    fn a_port_in_use_names_the_next_free_one() {
        for address in [Ipv4Addr::UNSPECIFIED, Ipv4Addr::LOCALHOST] {
            let taken = TcpListener::bind((address, 0)).unwrap();
            let port = taken.local_addr().unwrap().port();
            let refused = check_port(port).unwrap_err();
            let start = format!("Port {port} is already in use. Port ");
            let rest = refused.sentence().strip_prefix(&start).unwrap();
            let (free, rest) = rest.split_once(' ').unwrap();
            assert_eq!(rest, "is free: set server-port to it and start again.");
            let free: u16 = free.parse().unwrap();
            assert!(free > port && free - port <= 100, "{free} after {port}");
        }
        assert_eq!(next_free_port(u16::MAX), None);
    }

    #[test]
    fn only_the_server_itself_can_say_who_is_an_operator() {
        let says = |line: &str| says_is_operator(message(line), "steve");
        let start = "[12:00:00] [Server thread/INFO]:";
        assert!(says(&format!("{start} Made Steve a server operator")));
        assert!(says("Opped Steve"));
        let already = "Nothing changed. The player already is an operator";
        assert!(says(&format!("{start} {already}")));
        assert!(!says(&format!(
            "{start} <Alex> Made Steve a server operator"
        )));
        assert!(!says(&format!("{start} <Alex> x]: Opped Steve")));
        assert!(!says(&format!("{start} Made Steven a server operator")));
        assert!(!says(&format!("{start} That player does not exist")));
    }
}

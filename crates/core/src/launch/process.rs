//! The running game: how it is started, and how its end is noticed.

use std::fs;
use std::path::PathBuf;
use std::process::{ExitStatus, Stdio};
use std::time::{Duration, SystemTime};

use tokio::process::{Child, Command};
use tokio::sync::{mpsc, watch};
use tokio::task::{JoinHandle, JoinSet};
use tokio_util::sync::CancellationToken;

use super::args::LaunchCommand;
use super::crash::{Reason, Verdict, diagnose};
use super::game_log::{self, FILE_CAP, OutputFile};
use super::{RunningMark, blocking};
use crate::error::Error;
use crate::fs::remove_retry;

/// Without it Windows opens a console window for a console program. `javaw.exe` isn't one.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// How long the last output may take once the game is gone. Only a program the game started, which
/// still holds the pipes, makes it take this long.
const LAST_OUTPUT: Duration = Duration::from_secs(1);
const LINES_WAITING: usize = 1024;
/// In the natives folder, which is empty before a start and gone after the game's end.
const ARGUMENT_FILE: &str = "java-arguments.txt";
/// Stands for an end the system told us nothing about.
const UNKNOWN_CODE: i32 = -1;

/// How the game ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameExit {
    Code(i32),
    /// A signal ended it, on Linux or macOS.
    Signal(i32),
}

impl GameExit {
    /// Anything else is a crash, unless we asked the game to stop.
    pub fn is_normal(self) -> bool {
        self == Self::Code(0)
    }
}

impl From<ExitStatus> for GameExit {
    fn from(status: ExitStatus) -> Self {
        #[cfg(unix)]
        if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
            return Self::Signal(signal);
        }
        Self::Code(status.code().unwrap_or(UNKNOWN_CODE))
    }
}

/// The game goes on when this is dropped, and is still looked after: its output is kept, and its
/// natives folder deleted when it ends.
#[derive(Debug)]
pub struct RunningGame {
    pub pid: u32,
    /// What the game prints, as plain lines.
    pub output_path: PathBuf,
    verdict: watch::Receiver<Option<Verdict>>,
}

impl RunningGame {
    /// Returns when the game has ended, its output is on disk and its natives folder is gone, with how
    /// it ended and why. Can be asked again.
    pub async fn wait(&self) -> Verdict {
        let mut verdict = self.verdict.clone();
        let ended = verdict.wait_for(Option::is_some).await;
        ended
            .ok()
            .and_then(|verdict| verdict.clone())
            .unwrap_or_else(|| unexplained(GameExit::Code(UNKNOWN_CODE), self.output_path.clone()))
    }
}

/// Starts the game. `output_path`'s folder must exist, and `natives` too, which is deleted after the
/// exit. `mark` is dropped before [`RunningGame::wait`] returns.
pub async fn start(
    launch: &LaunchCommand,
    natives: PathBuf,
    output_path: PathBuf,
    mark: Option<RunningMark>,
) -> Result<RunningGame, Error> {
    let (path, mask) = (output_path.clone(), launch.mask.clone());
    let output = blocking(move || OutputFile::create(path, FILE_CAP, mask)).await?;

    let (in_file, others) = launch.args.split_at(launch.args_in_file);
    let mut command = Command::new(&launch.program);
    if !in_file.is_empty() {
        let (file, text) = (natives.join(ARGUMENT_FILE), argument_file(in_file));
        command.arg(format!("@{}", file.display()));
        blocking(move || fs::write(&file, text).map_err(|err| Error::io(&file, err))).await?;
    }
    command
        .args(others)
        .current_dir(&launch.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in &launch.env_remove {
        command.env_remove(name);
    }
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    let started_at = SystemTime::now();
    let mut child = command
        .spawn()
        .map_err(|err| Error::io(&launch.program, err))?;
    let pid = child.id().unwrap_or_default();

    let (lines, waiting) = mpsc::channel(LINES_WAITING);
    let stop = CancellationToken::new();
    let mut readers = JoinSet::new();
    if let Some(pipe) = child.stdout.take() {
        readers.spawn(game_log::read(pipe, lines.clone(), stop.clone()));
    }
    if let Some(pipe) = child.stderr.take() {
        readers.spawn(game_log::read(pipe, lines, stop.clone()));
    }
    let writer = tokio::spawn(game_log::write(waiting, output));

    let (verdict, reader) = watch::channel(None);
    let (game_folder, output) = (launch.cwd.clone(), output_path.clone());
    let mask = launch.mask.clone();
    tokio::spawn(async move {
        let exit = see_out(child, readers, stop, writer, natives).await;
        let output_file = output.clone();
        let look = move || Ok(diagnose(&game_folder, started_at, exit, output_file, &mask));
        let ended = blocking(look).await;
        drop(mark);
        verdict.send_replace(Some(ended.unwrap_or_else(|_| unexplained(exit, output))));
    });
    Ok(RunningGame {
        pid,
        output_path,
        verdict: reader,
    })
}

/// The arguments as Java reads them from a file: one on each line, in quotes, where `\` stands before
/// a quote and before itself.
fn argument_file(args: &[String]) -> String {
    let quoted = args.iter().map(|arg| {
        let arg = arg.replace('\\', r"\\").replace('"', r#"\""#);
        format!("\"{arg}\"\n")
    });
    quoted.collect()
}

/// For an end whose files nobody could look at.
fn unexplained(exit: GameExit, output_file: PathBuf) -> Verdict {
    Verdict {
        reason: if exit.is_normal() {
            Reason::Normal
        } else {
            Reason::GameCrashed { has_mods: false }
        },
        exit,
        crash_file: None,
        output_file,
    }
}

/// Waits for the process itself. The end of its output says nothing: a program it started may hold
/// the pipes open for hours.
async fn see_out(
    mut child: Child,
    mut readers: JoinSet<()>,
    stop: CancellationToken,
    writer: JoinHandle<()>,
    natives: PathBuf,
) -> GameExit {
    let exit = match child.wait().await {
        Ok(status) => status.into(),
        Err(err) => {
            tracing::warn!("how the game ended is unknown: {err}");
            GameExit::Code(UNKNOWN_CODE)
        }
    };
    tracing::info!("the game ended: {exit:?}");
    let rest = async { while readers.join_next().await.is_some() {} };
    if tokio::time::timeout(LAST_OUTPUT, rest).await.is_err() {
        stop.cancel();
        while readers.join_next().await.is_some() {}
    }
    // Fails only if writing panicked, which is in the log.
    let _ = writer.await;
    if let Err(err) = blocking(move || remove_retry(&natives)).await {
        tracing::warn!(
            error = &err as &dyn std::error::Error,
            "the game's natives folder stays until its next start"
        );
    }
    exit
}

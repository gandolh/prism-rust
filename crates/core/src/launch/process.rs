//! The running game: how it is started, and how its end is noticed.

use std::path::PathBuf;
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use tokio::process::{Child, Command};
use tokio::sync::{mpsc, watch};
use tokio::task::{JoinHandle, JoinSet};
use tokio_util::sync::CancellationToken;

use super::args::LaunchCommand;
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

    /// The number a player is shown. A signal counts as in a shell, 128 and its number.
    pub fn code(self) -> i32 {
        match self {
            Self::Code(code) => code,
            Self::Signal(signal) => 128 + signal,
        }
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
    exit: watch::Receiver<Option<GameExit>>,
}

impl RunningGame {
    /// Returns when the game has ended, its output is on disk and its natives folder is gone. Can be
    /// asked again.
    pub async fn wait(&self) -> GameExit {
        let mut exit = self.exit.clone();
        let ended = exit.wait_for(Option::is_some).await;
        ended
            .ok()
            .and_then(|exit| *exit)
            .unwrap_or(GameExit::Code(UNKNOWN_CODE))
    }
}

/// Starts the game. `output_path`'s folder must exist. `natives` is deleted after the exit, and `mark`
/// is dropped before [`RunningGame::wait`] returns.
pub async fn start(
    launch: &LaunchCommand,
    natives: PathBuf,
    output_path: PathBuf,
    mark: Option<RunningMark>,
) -> Result<RunningGame, Error> {
    let path = output_path.clone();
    let output = blocking(move || OutputFile::create(path, FILE_CAP)).await?;

    let mut command = Command::new(&launch.program);
    command
        .args(&launch.args)
        .current_dir(&launch.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in &launch.env_remove {
        command.env_remove(name);
    }
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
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

    let (exit, reader) = watch::channel(None);
    tokio::spawn(async move {
        let ended = see_out(child, readers, stop, writer, natives).await;
        drop(mark);
        exit.send_replace(Some(ended));
    });
    Ok(RunningGame {
        pid,
        output_path,
        exit: reader,
    })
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

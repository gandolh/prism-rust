//! Starts the game: from a version's id to a running process, as one job that the app and the dev CLI
//! share.

pub mod args;
pub mod classpath;
pub mod game_log;
pub mod offline;
pub mod process;

#[cfg(test)]
mod tests;

use std::fs;
use std::path::{Path, PathBuf};

use tokio::runtime::Handle;

use crate::error::{Error, ErrorKind};
use crate::install::natives::{extract_natives, prepare_natives_dir};
use crate::install::{InstallOptions, install, later};
use crate::java;
use crate::meta::rules::{Features, RuleContext};
use crate::meta::version::Version;
use crate::net::client::Client;
use crate::net::download::Verify;
use crate::paths::DataPaths;
use crate::platform::{Platform, os_version};
use crate::settings::Settings;
use crate::task::{JobContext, JobHandle, Stage, spawn_job};
use args::Launch;
pub use process::{GameExit, RunningGame};

/// Beside the game's own `latest.log`.
const OUTPUT_FILE: &str = "launcher-output.log";

/// What to start, and for whom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayRequest {
    pub version_id: String,
    /// Where the game keeps its worlds, settings and logs. Made if missing.
    pub game_dir: PathBuf,
    pub profile: LaunchProfile,
    /// In MiB. `None` is the version's own default.
    pub memory_mb: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchProfile {
    /// For development builds and the dev CLI.
    Offline { name: String },
}

/// Downloads what is missing, Java included, and starts the game. The job ends when the game runs.
/// The caller holds the [`DataLock`](crate::lock::DataLock) until the game has ended.
pub fn play(
    request: PlayRequest,
    paths: &DataPaths,
    client: &Client,
    handle: &Handle,
) -> JobHandle<RunningGame> {
    let paths = DataPaths {
        root: for_java(&paths.root),
        ..paths.clone()
    };
    let client = client.clone();
    spawn_job(handle, move |ctx| async move {
        start(request, paths, client, ctx).await
    })
}

async fn start(
    request: PlayRequest,
    paths: DataPaths,
    client: Client,
    job_ctx: JobContext,
) -> Result<RunningGame, Error> {
    // A name that can't be used, or a version that can't be played, costs no download.
    let player = match &request.profile {
        LaunchProfile::Offline { name } => offline::player(name)?,
    };
    let game_dir =
        std::path::absolute(&request.game_dir).map_err(|err| Error::io(&request.game_dir, err))?;
    let game_dir = for_java(&game_dir);
    let version = Version::load(&request.version_id, &client, &paths).await?;
    if !version.is_modern() {
        return Err(later(&version.id));
    }

    let java = java::ensure(&version, Platform::current()?, &paths, &client, &job_ctx).await?;
    let rule_ctx = RuleContext {
        platform: java.choice.runtime_platform,
        os_version: os_version(),
        features: Features::default(),
    };
    let settings_paths = paths.clone();
    let loaded = blocking(move || Settings::load(&settings_paths)).await?;
    let options = InstallOptions {
        concurrency: loaded.settings.concurrent_downloads,
        verify: Verify::Quick,
    };
    let installed = install(&version, &rule_ctx, &paths, &client, &options, &job_ctx).await?;

    job_ctx.start_stage(Stage::Starting, 0, 0);
    let command = args::build(&Launch {
        version: &version,
        rule_ctx: &rule_ctx,
        paths: &paths,
        game_dir: &game_dir,
        java: &java.java,
        player: &player,
        memory_mb: request.memory_mb,
        classpath: &installed.classpath,
        log_argument: installed.log_argument.as_deref(),
    })?;
    let logs = game_dir.join("logs");
    let output = logs.join(OUTPUT_FILE);
    let natives = natives_dir(&game_dir);
    let folder = natives.clone();
    blocking(move || {
        fs::create_dir_all(&logs).map_err(|err| Error::io(&logs, err))?;
        prepare_natives_dir(&folder)?;
        extract_natives(&installed.natives, &folder)
    })
    .await?;
    if job_ctx.cancel.is_cancelled() {
        return Err(Error::new(ErrorKind::Cancelled, "starting the game"));
    }
    tracing::info!(
        "starting Minecraft {}: {:?}",
        version.id,
        command.redacted()
    );
    let game = process::start(&command, natives, output).await?;
    tracing::info!("Minecraft {} runs as process {}", version.id, game.pid);
    Ok(game)
}

/// Where a start's native libraries go: emptied before it and deleted after the exit.
fn natives_dir(game_dir: &Path) -> PathBuf {
    game_dir.join("natives")
}

/// Java can't read Windows' `\\?\` paths.
fn for_java(path: &Path) -> PathBuf {
    dunce::simplified(path).to_owned()
}

/// Runs file work where it doesn't hold up anything else.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    let done = tokio::task::spawn_blocking(work).await;
    done.unwrap_or_else(|err| {
        Err(Error::new(
            ErrorKind::Other,
            "the work on the game's files stopped unexpectedly",
        )
        .with_source(err))
    })
}

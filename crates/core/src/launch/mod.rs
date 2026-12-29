//! Starts the game: from a version's id to a running process, as one job that the app and the dev CLI
//! share.

mod account;
pub mod args;
pub mod classpath;
pub mod crash;
pub mod game_log;
pub mod mask;
pub mod offline;
pub mod process;

#[cfg(test)]
mod tests;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use tokio::runtime::Handle;

use crate::auth::accounts::AccountList;
use crate::error::{Error, ErrorKind};
use crate::install::natives::{extract_natives, prepare_natives_dir};
use crate::install::{InstallOptions, check_supported, install};
use crate::installation::memory::{automatic_memory_mb, total_memory_mb};
use crate::installation::{Installation, InstallationStore, resolve_version};
use crate::java;
use crate::loader;
use crate::meta::rules::{Features, RuleContext};
use crate::meta::version::Version;
use crate::net::client::Client;
use crate::net::download::Verify;
use crate::paths::DataPaths;
use crate::platform::{Platform, os_version};
use crate::settings::Settings;
use crate::task::{JobContext, JobHandle, Stage, spawn_job};
use args::{JoinTarget, Launch};
pub use process::{GameExit, RunningGame};

/// Beside the game's own `latest.log`.
const OUTPUT_FILE: &str = "launcher-output.log";

/// What to start, and for whom.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayRequest {
    pub source: Source,
    /// Where the game keeps its worlds, settings and logs. Made if missing.
    pub game_dir: PathBuf,
    pub profile: LaunchProfile,
    /// In MiB. `None` is the version's own default, or a part of this computer's memory.
    pub memory_mb: Option<u32>,
    pub join: Option<JoinTarget>,
}

/// Where the version to start comes from.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// A version by its id, outside every installation: the dev CLI's.
    Version(String),
    Installation(Installation),
}

impl PlayRequest {
    /// An installation in its own folder, with its own memory or the settings' default.
    pub fn from_installation(
        installation: Installation,
        store: &InstallationStore,
        settings: &Settings,
        profile: LaunchProfile,
    ) -> Self {
        Self {
            game_dir: store.game_folder(&installation.id),
            memory_mb: installation.memory_mb.or(settings.default_memory_mb),
            source: Source::Installation(installation),
            profile,
            join: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchProfile {
    /// For development builds and the dev CLI.
    Offline { name: String },
    /// One of [`AccountList`]'s, of either kind. Only [`play_with_accounts`] can start it.
    Account { id: String },
}

/// The installations whose game runs, by id. The data lock allows one launcher at a time, so what this
/// process started is all there is.
static RUNNING: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// From the game's start until [`RunningGame::wait`] returns.
pub fn is_running(installation_id: &str) -> bool {
    running().iter().any(|id| id == installation_id)
}

fn running() -> MutexGuard<'static, Vec<String>> {
    RUNNING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// [`is_running`] answers yes for as long as this lives.
#[derive(Debug)]
pub struct RunningMark(String);

impl RunningMark {
    fn new(installation_id: &str) -> Self {
        running().push(installation_id.to_owned());
        Self(installation_id.to_owned())
    }
}

impl Drop for RunningMark {
    fn drop(&mut self) {
        let mut running = running();
        if let Some(own) = running.iter().position(|id| *id == self.0) {
            running.swap_remove(own);
        }
    }
}

/// Downloads what is missing, Java included, and starts the game. The job ends when the game runs.
/// The caller holds the [`DataLock`](crate::lock::DataLock) until the game has ended.
pub fn play(
    request: PlayRequest,
    paths: &DataPaths,
    client: &Client,
    handle: &Handle,
) -> JobHandle<RunningGame> {
    spawn_start(request, None, paths, client, handle)
}

/// [`play`] for a launcher that has accounts. A Microsoft account is signed in again first when it
/// has to be, and an offline profile plays only where the list's
/// [`OfflinePolicy`](crate::auth::accounts::OfflinePolicy) lets it.
pub fn play_with_accounts(
    request: PlayRequest,
    accounts: &AccountList,
    paths: &DataPaths,
    client: &Client,
    handle: &Handle,
) -> JobHandle<RunningGame> {
    spawn_start(request, Some(accounts.clone()), paths, client, handle)
}

fn spawn_start(
    request: PlayRequest,
    accounts: Option<AccountList>,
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
        start(request, accounts, paths, client, ctx).await
    })
}

async fn start(
    request: PlayRequest,
    accounts: Option<AccountList>,
    paths: DataPaths,
    client: Client,
    job_ctx: JobContext,
) -> Result<RunningGame, Error> {
    // A player who can't play, or a version that can't be played, costs no download.
    let player = account::player(&request.profile, accounts.as_ref(), &job_ctx).await?;
    let game_dir =
        std::path::absolute(&request.game_dir).map_err(|err| Error::io(&request.game_dir, err))?;
    let game_dir = for_java(&game_dir);
    let settings_paths = paths.clone();
    let (loaded, total_mb) =
        blocking(move || Ok((Settings::load(&settings_paths)?, total_memory_mb()))).await?;
    let options = InstallOptions {
        concurrency: loaded.settings.concurrent_downloads,
        verify: Verify::Quick,
    };
    let version = match &request.source {
        Source::Version(id) => Version::load(id, &client, &paths).await?,
        Source::Installation(installation) => {
            if let Some((kind, version)) = installation.loader() {
                let game = installation.minecraft();
                loader::install(kind, version, game, &client, &paths, &options, &job_ctx).await?;
            }
            resolve_version(installation, &client, &paths).await?
        }
    };
    check_supported(&version)?;

    let java = java::ensure(&version, Platform::current()?, &paths, &client, &job_ctx).await?;
    let rule_ctx = RuleContext {
        platform: java.choice.runtime_platform,
        os_version: os_version(),
        features: Features::default(),
    };
    let installed = install(&version, &rule_ctx, &paths, &client, &options, &job_ctx).await?;

    job_ctx.start_stage(Stage::Starting, 0, 0);
    let mut jars = installed.classpath;
    if let Some((jar, renamed)) = classpath::rename_game_jar(&version, &rule_ctx, &paths, &mut jars)
    {
        blocking(move || classpath::link_game_jar(&jar, &renamed)).await?;
    }
    let command = args::build(&Launch {
        version: &version,
        rule_ctx: &rule_ctx,
        paths: &paths,
        game_dir: &game_dir,
        java: &java.java,
        player: &player,
        memory_mb: request.memory_mb,
        automatic_mb: automatic_memory_mb(total_mb),
        classpath: &jars,
        log_argument: installed.log_argument.as_deref(),
        join: request.join.as_ref(),
    })?;
    let logs = game_dir.join("logs");
    let output = logs.join(OUTPUT_FILE);
    let natives = natives_dir(&game_dir);
    let folder = natives.clone();
    blocking(move || {
        fs::create_dir_all(&logs).map_err(|err| Error::io(&logs, err))?;
        prepare_natives_dir(&folder)?;
        extract_natives(&installed.natives, &folder, rule_ctx.platform.os)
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
    let mark = match &request.source {
        Source::Version(_) => None,
        Source::Installation(installation) => Some(RunningMark::new(&installation.id)),
    };
    let game = process::start(&command, natives, output, mark).await?;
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

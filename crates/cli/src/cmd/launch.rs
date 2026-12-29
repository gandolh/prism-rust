use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use anyhow::Context as _;
use prism_rust_core::build_info::{BuildInfo, user_agent};
use prism_rust_core::endpoints::Endpoints;
use prism_rust_core::error::{Error, ErrorKind};
use prism_rust_core::installation::InstallationStore;
use prism_rust_core::launch::crash::{Reason, Verdict};
use prism_rust_core::launch::{LaunchProfile, PlayRequest, RunningGame, Source, play};
use prism_rust_core::lock::DataLock;
use prism_rust_core::net::client::{Client, ClientOptions};
use prism_rust_core::settings::Settings;
use prism_rust_core::task::{JobEvent, JobHandle, Progress, Stage};
use tokio::process::Command;
use tokio::runtime::Handle;
use tokio::time::{Instant, interval_at, sleep, timeout};

use super::{Context, Told};
use crate::messages;

/// How long the game gets to close by itself.
const TIME_TO_CLOSE: Duration = Duration::from_secs(15);

/// Download what a version or an installation needs and start it
#[derive(clap::Args)]
pub struct Args {
    /// A version id, as `versions` lists it
    #[arg(
        required_unless_present = "installation",
        conflicts_with = "installation"
    )]
    version: Option<String>,
    /// An installation's id, as `installation list` prints it, in place of a version
    #[arg(long, value_name = "ID")]
    installation: Option<String>,
    /// Play without an account, under this name
    #[arg(long, value_name = "NAME")]
    offline: Option<String>,
    /// The most memory the game may use, in MiB
    #[arg(long, value_name = "MIB", value_parser = clap::value_parser!(u32).range(1..))]
    memory: Option<u32>,
    /// Keep the game's worlds and settings here instead of in the data folder's dev-games
    #[arg(long, value_name = "PATH", conflicts_with = "installation")]
    game_dir: Option<PathBuf>,
    /// Ask the game to close this many seconds after it started
    #[arg(long, value_name = "SECONDS", hide = true)]
    stop_after: Option<u64>,
}

pub async fn run(args: Args, context: &Context) -> anyhow::Result<()> {
    let Some(name) = args.offline else {
        let words = "Signing in comes in a later update; use --offline <name> for now.";
        return Err(Error::new(ErrorKind::Invalid, words).into());
    };
    // Until the game ends: it uses the files another copy could change.
    let _lock = DataLock::acquire(&context.paths)?;
    let loaded = Settings::load(&context.paths)?;
    if let Some(warning) = loaded.warning {
        eprintln!("{}", messages::settings_warning(warning));
    }
    let profile = LaunchProfile::Offline { name };
    let mut request = match (args.installation, args.version) {
        (Some(id), _) => {
            let store = InstallationStore::new(&context.paths);
            let installation = store.get(&id).await?;
            PlayRequest::from_installation(installation, &store, &loaded.settings, profile)
        }
        (None, version) => {
            let version = version.unwrap_or_default();
            // One folder for each version: a world that a newer one opened can't go back.
            let own = || context.paths.root.join("dev-games").join(&version);
            PlayRequest {
                game_dir: args.game_dir.unwrap_or_else(own),
                source: Source::Version(version),
                profile,
                memory_mb: loaded.settings.default_memory_mb,
                join: None,
            }
        }
    };
    request.memory_mb = args.memory.or(request.memory_mb);
    let version = match &request.source {
        Source::Version(id) => id.clone(),
        Source::Installation(installation) => installation.minecraft().to_owned(),
    };
    let client = Client::new(
        Endpoints::live()?,
        &user_agent(BuildInfo::current().ua_contact),
        ClientOptions::default(),
    )?;
    let mut job = play(request, &context.paths, &client, &Handle::current());
    follow(&mut job).await;
    let game = job.wait().await?;
    println!("Minecraft {version} started (pid {}).", game.pid);
    until_closed(&game, args.stop_after).await
}

/// Waits for the game's end, or asks for it after so many seconds, and says how it ended.
pub(super) async fn until_closed(
    game: &RunningGame,
    stop_after: Option<u64>,
) -> anyhow::Result<()> {
    let ended = match stop_after {
        None => game.wait().await,
        Some(seconds) => tokio::select! {
            ended = game.wait() => ended,
            () = sleep(Duration::from_secs(seconds)) => {
                stop(game).await?;
                println!("Stopped the game after {seconds} seconds, as asked.");
                return Ok(());
            }
        },
    };
    println!("{}", ending(&ended));
    if ended.reason == Reason::Normal {
        Ok(())
    } else {
        Err(Told.into())
    }
}

fn ending(verdict: &Verdict) -> String {
    let what = verdict.reason.sentence();
    if verdict.reason == Reason::Normal {
        return what;
    }
    let report = verdict.crash_file.as_ref();
    let report = report.map(|file| format!(" Crash report: {}.", file.display()));
    format!(
        "The game stopped: {what}{} Output: {}.",
        report.unwrap_or_default(),
        verdict.output_file.display()
    )
}

/// Prints each stage as it starts, how far a download is once a second, and the job's events, until
/// the job ends.
pub async fn follow<T>(job: &mut JobHandle<T>) {
    let second = Duration::from_secs(1);
    let mut seconds = interval_at(Instant::now() + second, second);
    let mut shown = None;
    loop {
        let progress = *job.progress.borrow_and_update();
        if shown != Some(progress.stage) {
            shown = Some(progress.stage);
            eprintln!("{}", stage_words(progress.stage));
        }
        tokio::select! {
            event = job.events.recv() => match event {
                Some(JobEvent::Warning(text) | JobEvent::Log(text)) => eprintln!("{text}"),
                Some(JobEvent::Finished | JobEvent::Failed { .. }) | None => return,
            },
            Ok(()) = job.progress.changed() => {}
            _ = seconds.tick() => {
                if progress.bytes_done > 0 {
                    eprintln!("{}", downloaded(progress));
                }
            }
        }
    }
}

fn stage_words(stage: Stage) -> String {
    match stage {
        Stage::Preparing => "Getting ready".to_owned(),
        Stage::Verifying => "Checking files".to_owned(),
        Stage::Downloading => "Downloading".to_owned(),
        Stage::DownloadingGame => "Downloading the game".to_owned(),
        Stage::DownloadingJava => "Downloading Java".to_owned(),
        Stage::InstallingLoader(name) => format!("Installing {name}"),
        Stage::PreparingLoader(name) => format!("Preparing {name}"),
        Stage::Starting => "Starting the game".to_owned(),
    }
}

fn downloaded(progress: Progress) -> String {
    let megabytes = |bytes| (bytes + 500_000) / 1_000_000;
    format!(
        "{}: {} / {} files, {} / {} MB",
        stage_words(progress.stage),
        progress.files_done,
        progress.files_total,
        megabytes(progress.bytes_done),
        megabytes(progress.bytes_total)
    )
}

/// Asks the game to close, and ends it if it doesn't.
pub(super) async fn stop(game: &RunningGame) -> anyhow::Result<()> {
    for by_force in [false, true] {
        let mut command = end_command(game.pid, by_force);
        command.stdout(Stdio::null()).stderr(Stdio::null());
        // It fails when the game has just ended by itself.
        let status = command.status().await;
        let status = status.with_context(|| format!("asking process {} to close", game.pid))?;
        tracing::info!("asked the game to close (by force: {by_force}): {status}");
        if let Ok(ended) = timeout(TIME_TO_CLOSE, game.wait()).await {
            tracing::info!("the game closed: {:?}", ended.exit);
            return Ok(());
        }
    }
    anyhow::bail!("the game (pid {}) is still running", game.pid)
}

/// On Windows, without `/F`, this closes the game's window, as the player would.
fn end_command(pid: u32, by_force: bool) -> Command {
    let pid = pid.to_string();
    let mut command;
    if cfg!(windows) {
        command = Command::new("taskkill");
        if by_force {
            command.arg("/F");
        }
        command.args(["/PID", &pid]);
    } else {
        command = Command::new("kill");
        command.args([if by_force { "-KILL" } else { "-TERM" }, &pid]);
    }
    command
}

#[cfg(test)]
mod tests {
    use prism_rust_core::launch::GameExit;

    use super::*;

    #[test]
    fn the_last_line_names_the_files_there_are() {
        let mut verdict = Verdict {
            reason: Reason::OutOfMemory,
            exit: GameExit::Code(1),
            crash_file: Some(PathBuf::from("crash-1.txt")),
            output_file: PathBuf::from("output.log"),
        };
        assert_eq!(
            ending(&verdict),
            "The game stopped: The game ran out of memory. Crash report: crash-1.txt. \
             Output: output.log."
        );
        verdict.crash_file = None;
        let line = "The game stopped: The game ran out of memory. Output: output.log.";
        assert_eq!(ending(&verdict), line);
        verdict.reason = Reason::Normal;
        assert_eq!(ending(&verdict), "The game closed normally.");
    }
}

//! Prism Rust's window.

#![windows_subsystem = "windows"]

mod app;
mod job;
mod messages;
mod outside;
mod panics;
mod picker;
mod screens;

use std::env;
use std::io::Write as _;
use std::process::{Command, ExitCode};
use std::sync::Arc;
use std::time::Duration;

use prism_rust_core::auth::ChainConfig;
use prism_rust_core::auth::accounts::OfflinePolicy;
use prism_rust_core::auth::secret_store::KeyringStore;
use prism_rust_core::build_info::BuildInfo;
use prism_rust_core::endpoints::Endpoints;
use prism_rust_core::error::{Error, ErrorKind};
use prism_rust_core::lock::DataLock;
use prism_rust_core::logs;
use prism_rust_core::paths::DataPaths;
use prism_rust_core::settings::Settings;
use slint::{BackendSelector, PlatformError};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::mpsc::unbounded_channel;
use tracing::level_filters::LevelFilter;

use app::{App, Setup, listen, show_notice};
use picker::SystemPicker;
use screens::accounts::sign_in::CoreSignIn;

/// How long the last file work may take once the window is closed.
const LAST_WORK: Duration = Duration::from_secs(3);

/// `cargo xtask dist` looks for these words in a program it is about to pack, and refuses one that has
/// them.
#[cfg(feature = "dev-offline")]
const DEV_OFFLINE_MARKER: &str = "prism-rust-dev-offline-profile";

/// Whether somebody who owns no Minecraft account may play here.
const OFFLINE_POLICY: OfflinePolicy = if cfg!(feature = "dev-offline") {
    OfflinePolicy::Always
} else {
    OfflinePolicy::NeedsOwnedAccount
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Renderer {
    #[default]
    Gpu,
    Cpu,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Options {
    renderer: Renderer,
    /// The name or the id of an installation to start as soon as they are read. Development builds
    /// only.
    autoplay: Option<String>,
}

impl Options {
    fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut options = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--renderer" => {
                    options.renderer = match args.next().as_deref() {
                        Some("gpu") => Renderer::Gpu,
                        Some("software") => Renderer::Cpu,
                        _ => return Err("--renderer is gpu or software".to_owned()),
                    };
                }
                #[cfg(feature = "dev-offline")]
                "--autoplay" => {
                    let asked = args.next();
                    options.autoplay = Some(asked.ok_or("--autoplay needs an installation")?);
                }
                _ => return Err(format!("unknown argument: {arg}")),
            }
        }
        Ok(options)
    }

    /// The arguments for a second start on the CPU renderer. `None` when this one was on it.
    fn on_the_cpu(&self, waiting_autoplay: Option<String>) -> Option<Vec<String>> {
        if self.renderer == Renderer::Cpu {
            return None;
        }
        let mut args = vec!["--renderer".to_owned(), "software".to_owned()];
        if let Some(asked) = waiting_autoplay {
            args.extend(["--autoplay".to_owned(), asked]);
        }
        Some(args)
    }
}

/// Why the window ended before the player closed it.
struct Broken {
    err: PlatformError,
    /// Whether the CPU renderer is worth a try, with the arguments for it.
    again: Option<Vec<String>>,
}

impl From<PlatformError> for Broken {
    fn from(err: PlatformError) -> Self {
        Self { err, again: None }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    if args.iter().any(|arg| arg == "--version") {
        // On Windows there is nobody to print to unless a script reads it.
        let _ = writeln!(std::io::stdout(), "{}", messages::version_line());
        return ExitCode::SUCCESS;
    }

    let paths = match open_data_folder() {
        Ok(paths) => paths,
        Err(err) => return refuse(&err),
    };
    let _log = logs::init(&paths, LevelFilter::WARN);
    tracing::info!("{} started", messages::version_line());
    #[cfg(feature = "dev-offline")]
    tracing::info!("{DEV_OFFLINE_MARKER}");
    let lock = match DataLock::acquire(&paths) {
        Ok(lock) => lock,
        Err(err) => return refuse(&err),
    };
    panics::write_reports(paths.logs());
    let runtime = Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build();
    let runtime = match runtime {
        Ok(runtime) => runtime,
        Err(err) => {
            return refuse(&Error::new(ErrorKind::Other, "starting the workers").with_source(err));
        }
    };
    let (settings, endpoints) = match load(&paths) {
        Ok(loaded) => loaded,
        Err(err) => return refuse(&err),
    };
    let options = match Options::parse(args) {
        Ok(options) => options,
        Err(problem) => {
            tracing::error!("{problem}");
            return ExitCode::from(2);
        }
    };

    let sign_in = ChainConfig::new(BuildInfo::current().msa_client_id, endpoints.clone());
    let flow = CoreSignIn::new(sign_in.clone(), paths.logs(), runtime.handle().clone());
    let setup = Setup {
        paths,
        endpoints,
        settings,
        autoplay: options.autoplay.clone(),
        policy: OFFLINE_POLICY,
        passwords: Arc::new(KeyringStore),
        sign_in,
        flow: Box::new(flow),
        picker: Box::new(SystemPicker),
    };
    let ended = run(&options, setup, &runtime);
    runtime.shutdown_timeout(LAST_WORK);
    drop(lock);
    match ended {
        Ok(()) => ExitCode::SUCCESS,
        Err(Broken { err, again: None }) => {
            tracing::error!("the window can't be shown: {err}");
            ExitCode::FAILURE
        }
        Err(Broken {
            err,
            again: Some(args),
        }) => {
            tracing::warn!("no window on the GPU, so starting again on the CPU renderer: {err}");
            start_again(&args)
        }
    }
}

fn open_data_folder() -> Result<DataPaths, Error> {
    let paths = DataPaths::current(None)?;
    paths.ensure()?;
    Ok(paths)
}

/// Runs the window, the game and the next window until the player closes one.
fn run(options: &Options, setup: Setup, runtime: &Runtime) -> Result<(), Broken> {
    select_renderer(options.renderer)?;
    let (sender, messages) = unbounded_channel();
    let app = App::new(setup, runtime.handle().clone(), sender);
    app.start()?;
    slint::spawn_local(listen(app.clone(), messages))
        .map_err(|err| PlatformError::from(err.to_string()))?;
    // Slint makes the GL context inside the loop. When that fails, the loop ends with the error and
    // every later window would get the same renderer, so only a new process can use the other one.
    let ended = slint::run_event_loop_until_quit();
    // They run only as long as the launcher does, and each saves its world first.
    runtime.block_on(app.stop_servers());
    match ended.err().or_else(|| app.take_broken()) {
        None => Ok(()),
        Some(err) => Err(Broken {
            err,
            again: options.on_the_cpu(app.waiting_autoplay()),
        }),
    }
}

fn load(paths: &DataPaths) -> Result<(Settings, Endpoints), Error> {
    let loaded = Settings::load(paths)?;
    if let Some(warning) = loaded.warning {
        tracing::warn!("settings.toml: {warning:?}");
    }
    Ok((loaded.settings, Endpoints::live()?))
}

fn select_renderer(renderer: Renderer) -> Result<(), PlatformError> {
    let name = match renderer {
        Renderer::Gpu => "femtovg",
        Renderer::Cpu => "software",
    };
    BackendSelector::new()
        .backend_name("winit".to_owned())
        .renderer_name(name.to_owned())
        .select()
}

/// Says why Prism Rust can't start, in a window of its own that no GPU can keep from opening.
fn refuse(err: &Error) -> ExitCode {
    tracing::warn!(error = err as &dyn std::error::Error, "not starting");
    let (text, details) = refusal(err);
    let shown = select_renderer(Renderer::Cpu).and_then(|()| show_notice(&text, &details));
    if let Err(problem) = shown {
        tracing::error!("the window can't be shown: {problem}");
    }
    ExitCode::FAILURE
}

fn refusal(err: &Error) -> (String, String) {
    if err.kind() == ErrorKind::AlreadyRunning {
        let text = format!("{}\n\n{}", err.sentence(), messages::SECOND_COPY);
        return (text, String::new());
    }
    (err.sentence().to_owned(), err.to_string())
}

fn start_again(args: &[String]) -> ExitCode {
    let started = env::current_exe().and_then(|exe| Command::new(exe).args(args).spawn());
    match started {
        Ok(_) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!("the second start failed: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Options, String> {
        Options::parse(line.split_whitespace().map(str::to_owned))
    }

    #[test]
    fn the_renderer_is_the_gpu_unless_told() {
        assert_eq!(parse("").unwrap().renderer, Renderer::Gpu);
        assert_eq!(parse("--renderer gpu").unwrap().renderer, Renderer::Gpu);
        assert_eq!(
            parse("--renderer software").unwrap().renderer,
            Renderer::Cpu
        );
        assert!(parse("--renderer").is_err());
        assert!(parse("--renderer cpu").is_err());
    }

    #[test]
    fn autoplay_is_known_in_a_dev_build_alone() {
        let parsed = parse("--autoplay Survival");
        if cfg!(feature = "dev-offline") {
            assert_eq!(parsed.unwrap().autoplay.as_deref(), Some("Survival"));
            assert!(parse("--autoplay").is_err());
        } else {
            assert_eq!(parsed.unwrap_err(), "unknown argument: --autoplay");
        }
    }

    #[test]
    fn a_second_start_happens_once_and_plays_only_what_still_waits() {
        let gpu = Options::default();
        let again = gpu.on_the_cpu(Some("Old world".to_owned())).unwrap();
        assert_eq!(again, ["--renderer", "software", "--autoplay", "Old world"]);
        assert_eq!(gpu.on_the_cpu(None).unwrap(), ["--renderer", "software"]);
        let second = parse("--renderer software").unwrap();
        assert_eq!(second.on_the_cpu(None), None);
    }

    #[test]
    fn a_second_copy_hears_why_the_first_is_out_of_sight() {
        let (text, details) = refusal(&Error::new(ErrorKind::AlreadyRunning, "locked"));
        assert_eq!(
            text,
            "Prism Rust is already running. Close the other copy, or use that one.\n\n\
             While the game runs, Prism Rust waits out of sight and comes back when you close the \
             game."
        );
        assert_eq!(details, "");
        let (text, details) = refusal(&Error::new(ErrorKind::DiskFull, "settings.toml"));
        assert_eq!(text, ErrorKind::DiskFull.sentence());
        assert_eq!(details, "settings.toml");
    }
}

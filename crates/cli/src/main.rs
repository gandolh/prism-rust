//! The dev CLI: drives the core library without a window, for builders and tests.

#![forbid(unsafe_code)]

mod cmd;
mod messages;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Context as _;
use clap::Parser;
use prism_rust_core::error::{Error, ErrorKind};
use prism_rust_core::logs;
use prism_rust_core::paths::DataPaths;
use tracing::level_filters::LevelFilter;

/// Drives Prism Rust's core library without a window.
#[derive(Parser)]
#[command(name = "prism-rust-cli", version)]
struct Cli {
    /// Keep everything in this folder instead of the usual data folder
    #[arg(long, global = true, value_name = "PATH")]
    data_dir: Option<PathBuf>,
    /// Print debug messages on stderr
    #[arg(short, global = true)]
    verbose: bool,
    #[command(subcommand)]
    command: Command,
}

/// Each command is one line in the call below: `Name => module`, for `cmd/<module>.rs` with its
/// `Args` (the doc comment there is its help text) and its `run`.
macro_rules! commands {
    ($($(#[$attribute:meta])* $name:ident => $module:ident,)+) => {
        #[derive(clap::Subcommand)]
        enum Command {
            $($(#[$attribute])* $name(cmd::$module::Args),)+
        }

        impl Command {
            async fn run(self, context: &cmd::Context) -> anyhow::Result<()> {
                match self {
                    $(Self::$name(args) => cmd::$module::run(args, context).await,)+
                }
            }
        }
    };
}

commands! {
    Paths => paths,
    Versions => versions,
    Loaders => loaders,
    Install => install,
    Java => java,
    Installation => installation,
    Mods => mods,
    Modpack => modpack,
    Launch => launch,
    SignIn => sign_in,
    Accounts => accounts,
    Server => server,
    #[command(hide = true)]
    Download => download,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let paths = match open_data_folder(cli.data_dir) {
        Ok(paths) => paths,
        Err(err) => return failed(&err.into(), None),
    };
    let stderr_level = if cli.verbose {
        LevelFilter::DEBUG
    } else {
        LevelFilter::WARN
    };
    let _log = logs::init(&paths, stderr_level);
    tracing::info!("prism-rust-cli {} started", env!("CARGO_PKG_VERSION"));
    let log_folder = paths.logs();
    match run(cli.command, paths) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) if err.is::<cmd::Told>() => ExitCode::FAILURE,
        Err(err) => {
            // Not `error!`: stderr is about to say it in better words.
            tracing::info!("the command failed: {err:#}");
            failed(&err, Some(&log_folder))
        }
    }
}

fn open_data_folder(flag: Option<PathBuf>) -> Result<DataPaths, Error> {
    let paths = DataPaths::current(flag)?;
    paths.ensure()?;
    Ok(paths)
}

/// One runtime with two workers, the same shape as the app's.
fn run(command: Command, paths: DataPaths) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .context("the async runtime didn't start")?;
    runtime.block_on(command.run(&cmd::Context { paths }))
}

fn failed(err: &anyhow::Error, log_folder: Option<&Path>) -> ExitCode {
    let sentence = err
        .chain()
        .find_map(|cause| cause.downcast_ref::<Error>())
        .map_or(ErrorKind::Other.sentence(), Error::sentence);
    eprintln!("{sentence}");
    eprintln!("Details: {err:#}");
    if let Some(folder) = log_folder {
        eprintln!("Log folder: {}", folder.display());
    }
    ExitCode::FAILURE
}

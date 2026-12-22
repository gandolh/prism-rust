//! The launcher's own log files, `logs/prism-rust.<date>.log` in the data folder. Dates and times
//! are UTC. Only binaries call this: core never installs a subscriber by itself.

use std::env;
use std::io::{self, IsTerminal};
use std::panic;

use tracing::level_filters::LevelFilter;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::filter::{ParseError, Targets};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{Layer, fmt};

use crate::paths::DataPaths;

const FILTER_VARIABLE: &str = "PRISM_RUST_LOG";
const FILES_KEPT: usize = 7;

/// Writes the last lines to the log file when dropped: keep it in `main`, and return from `main`
/// instead of calling `process::exit`.
#[must_use]
pub struct LogGuard {
    _file: Option<WorkerGuard>,
}

/// Starts logging, once per process: to today's file, at `info` or what `PRISM_RUST_LOG` says
/// (`debug`, or `prism_rust_core=debug,warn`), and to stderr at `stderr_level`. Panics are logged
/// too. With no log file possible, stderr still works and says why.
pub fn init(paths: &DataPaths, stderr_level: LevelFilter) -> LogGuard {
    let asked = env::var(FILTER_VARIABLE).ok();
    let (filter, bad_filter) = match file_filter(asked.as_deref()) {
        Ok(filter) => (filter, None),
        Err(err) => (default_filter(), Some(err)),
    };
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("prism-rust")
        .filename_suffix("log")
        .max_log_files(FILES_KEPT)
        .build(paths.logs());
    let (writer, guard, no_file) = match appender {
        Ok(appender) => {
            let (writer, guard) = tracing_appender::non_blocking(appender);
            (Some(writer), Some(guard), None)
        }
        Err(err) => (None, None, Some(err)),
    };
    let file = writer.map(|writer| {
        fmt::layer()
            .with_ansi(false)
            .with_writer(writer)
            .with_filter(filter)
    });
    let stderr = fmt::layer()
        .with_ansi(io::stderr().is_terminal())
        .with_writer(io::stderr)
        .with_filter(stderr_level);
    let started = tracing_subscriber::registry()
        .with(file)
        .with(stderr)
        .try_init();
    log_panics();

    if let Err(err) = started {
        tracing::warn!("logging was already set up, so this log file stays empty: {err}");
    }
    if let Some(err) = no_file {
        tracing::warn!("no log file in {}: {err}", paths.logs().display());
    }
    if let Some(err) = bad_filter {
        tracing::warn!("{FILTER_VARIABLE} isn't a filter, using info: {err}");
    }
    LogGuard { _file: guard }
}

fn file_filter(asked: Option<&str>) -> Result<Targets, ParseError> {
    asked.map_or_else(|| Ok(default_filter()), str::parse)
}

fn default_filter() -> Targets {
    Targets::new().with_default(LevelFilter::INFO)
}

fn log_panics() {
    let default_hook = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let place = info.location().map(ToString::to_string);
        tracing::error!(
            "panic at {}: {}",
            place.as_deref().unwrap_or("an unknown place"),
            info.payload_as_str().unwrap_or("no message")
        );
        default_hook(info);
    }));
}

#[cfg(test)]
mod tests {
    use tracing::Level;

    use super::*;

    #[test]
    fn the_file_filter_defaults_to_info() {
        let filter = file_filter(None).unwrap();
        assert!(filter.would_enable("prism_rust_core", &Level::INFO));
        assert!(!filter.would_enable("prism_rust_core", &Level::DEBUG));
    }

    #[test]
    fn the_file_filter_takes_a_level_per_target() {
        let filter = file_filter(Some("warn,prism_rust_core=debug")).unwrap();
        assert!(filter.would_enable("prism_rust_core::fs", &Level::DEBUG));
        assert!(!filter.would_enable("reqwest", &Level::INFO));
        assert!(filter.would_enable("reqwest", &Level::WARN));
        file_filter(Some("prism_rust_core=loud")).unwrap_err();
    }
}

//! A file for each panic in the logs folder, for a player to send with a report.

use std::backtrace::Backtrace;
use std::panic::{self, PanicHookInfo};
use std::path::{Path, PathBuf};
use std::{env, fs, thread};

use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::time::{FormatTime, SystemTime};

use crate::messages;

/// From here on every panic also writes `panic-<time>.txt` into `logs`, whatever thread it is on.
pub fn write_reports(logs: PathBuf) {
    let log_it = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        log_it(info);
        let file = logs.join(format!("panic-{}.txt", now()));
        if let Err(err) = fs::write(&file, report(info)) {
            tracing::warn!("no panic report in {}: {err}", file.display());
        }
    }));
}

fn report(info: &PanicHookInfo<'_>) -> String {
    format!(
        "{} on {} {}\nThread: {}\n{info}\n\n{}\n",
        messages::version_line(),
        env::consts::OS,
        env::consts::ARCH,
        thread::current().name().unwrap_or("no name"),
        Backtrace::force_capture()
    )
}

/// UTC, as in the log, but without the colons Windows refuses in a file's name.
fn now() -> String {
    let mut time = String::new();
    // It writes into a String, which can't fail.
    let _ = SystemTime.format_time(&mut Writer::new(&mut time));
    time.replace(':', "-")
}

/// The launcher's newest log file, or its folder when there is none.
pub fn newest_log(logs: &Path) -> PathBuf {
    let files = fs::read_dir(logs).into_iter().flatten().flatten();
    // Their names hold the date, so the last name is the newest file.
    files
        .filter(|file| {
            file.file_name()
                .to_string_lossy()
                .starts_with("prism-rust.")
        })
        .map(|file| file.path())
        .max()
        .unwrap_or_else(|| logs.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_log_is_found_by_its_date() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(newest_log(folder.path()), folder.path());
        let names = [
            "prism-rust.2026-12-27.log",
            "prism-rust.2027-01-02.log",
            "prism-rust.2026-12-31.log",
            "panic-2027-01-03T10-00-00.000000Z.txt",
        ];
        for name in names {
            fs::write(folder.path().join(name), "").unwrap();
        }
        assert_eq!(newest_log(folder.path()), folder.path().join(names[1]));
    }
}

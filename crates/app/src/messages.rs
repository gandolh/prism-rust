//! The app's own sentences. The words for a failure are core's `Error::sentence()`.

use std::error::Error as _;
use std::path::Path;

use prism_rust_core::error::Error;
use prism_rust_core::launch::GameExit;
use prism_rust_core::task::{Progress, Stage};
use tokio::task::JoinError;

pub const NAME: &str = "Prism Rust";
pub const LOADING_VERSIONS: &str = "Loading versions...";
pub const NO_VERSIONS: &str = "No versions";
pub const LIST_FAILED: &str = "Couldn't load the list of versions.";
#[cfg(not(feature = "dev-offline"))]
pub const SIGN_IN: &str = "You need to sign in with a Microsoft account to play.\n\
    This build can't sign in yet.";
pub const SECOND_COPY: &str = "While the game runs, Prism Rust waits out of sight and comes back when \
    you close the game.";
const PANIC: &str = "Prism Rust hit a bug and stopped that task.\n\
    A report was saved in the logs folder.";

/// The line under the name in the account chip, or the only one without a name.
pub const ACCOUNT: &str = if cfg!(feature = "dev-offline") {
    "Offline"
} else {
    "Not signed in"
};

/// What the player reads when something failed, and what they copy when they report it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub words: String,
    /// Empty when there is nothing more to say.
    pub details: String,
}

impl Failure {
    pub fn plain(words: impl Into<String>) -> Self {
        Self {
            words: words.into(),
            details: String::new(),
        }
    }

    /// `log` is the launcher's log file.
    pub fn new(err: &Error, log: &Path) -> Self {
        let words = if is_panic(err) { PANIC } else { err.sentence() };
        let mut details = err.to_string();
        let mut cause = err.source();
        while let Some(next) = cause {
            details.push_str(&format!("\n{next}"));
            cause = next.source();
        }
        details.push_str(&format!("\n\nLog: {}", log.display()));
        Self {
            words: words.to_owned(),
            details,
        }
    }
}

fn is_panic(err: &Error) -> bool {
    err.source()
        .and_then(|cause| cause.downcast_ref::<JoinError>())
        .is_some_and(JoinError::is_panic)
}

/// "Downloading the game: 1,234 / 3,912 files", or the stage alone when it counts nothing.
pub fn working(progress: Progress) -> String {
    let stage = match progress.stage {
        Stage::Preparing => "Getting ready",
        Stage::Verifying => "Checking files",
        Stage::Downloading => "Downloading",
        Stage::DownloadingGame => "Downloading the game",
        Stage::DownloadingJava => "Downloading Java",
        Stage::InstallingLoader(name) => &format!("Installing {name}"),
        Stage::Starting => "Starting the game",
    };
    if progress.files_total == 0 {
        return stage.to_owned();
    }
    let done = grouped(progress.files_done);
    format!("{stage}: {done} / {} files", grouped(progress.files_total))
}

/// 1234567 as "1,234,567".
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

pub fn ended(exit: GameExit, output: &Path) -> String {
    if exit.is_normal() {
        return "The game closed normally.".to_owned();
    }
    format!(
        "The game stopped with an error (exit code {}). Its output is in {}.",
        exit.code(),
        output.display()
    )
}

/// The version and what kind of build it is: the line `--version` prints, and About's.
pub fn version_line() -> String {
    let build = if cfg!(feature = "dev-offline") {
        " (dev build)"
    } else {
        ""
    };
    format!("{NAME} {}{build}", env!("CARGO_PKG_VERSION"))
}

#[cfg(test)]
mod tests {
    use std::io;

    use prism_rust_core::error::ErrorKind;

    use super::*;

    fn at(stage: Stage, files_done: u64, files_total: u64) -> String {
        working(Progress {
            stage,
            files_done,
            files_total,
            ..Progress::default()
        })
    }

    #[test]
    fn a_stage_has_its_words_and_counts_its_files() {
        assert_eq!(
            at(Stage::DownloadingGame, 1234, 3912),
            "Downloading the game: 1,234 / 3,912 files"
        );
        assert_eq!(at(Stage::Preparing, 0, 0), "Getting ready");
        assert_eq!(
            at(Stage::Verifying, 7, 100),
            "Checking files: 7 / 100 files"
        );
        assert_eq!(at(Stage::Downloading, 0, 1), "Downloading: 0 / 1 files");
        assert_eq!(at(Stage::DownloadingJava, 0, 0), "Downloading Java");
        assert_eq!(
            at(Stage::InstallingLoader("Fabric"), 0, 0),
            "Installing Fabric"
        );
        assert_eq!(at(Stage::Starting, 0, 0), "Starting the game");
    }

    #[test]
    fn thousands_are_grouped() {
        let numbers = [0, 999, 1000, 100_000, 1_234_567];
        assert_eq!(
            numbers.map(grouped),
            ["0", "999", "1,000", "100,000", "1,234,567"]
        );
    }

    #[test]
    fn details_name_every_cause_and_the_log() {
        let cause =
            Error::new(ErrorKind::Other, "26.4.1.json").with_source(io::Error::other("cut"));
        let err = Error::new(ErrorKind::Corrupted, "reading the version").with_source(cause);
        let failure = Failure::new(&err, Path::new("logs/prism-rust.log"));
        assert_eq!(failure.words, ErrorKind::Corrupted.sentence());
        assert_eq!(
            failure.details,
            "reading the version\n26.4.1.json\ncut\n\nLog: logs/prism-rust.log"
        );
    }

    #[test]
    fn an_exit_code_that_is_not_zero_names_the_output_file() {
        let output = Path::new("launcher-output.log");
        assert_eq!(
            ended(GameExit::Code(0), output),
            "The game closed normally."
        );
        assert_eq!(
            ended(GameExit::Signal(15), output),
            "The game stopped with an error (exit code 143). Its output is in launcher-output.log."
        );
    }
}

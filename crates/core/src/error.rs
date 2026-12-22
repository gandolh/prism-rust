//! The one error type, and the words a player reads for each kind of failure.

use std::io;
use std::path::Path;

type Source = Box<dyn std::error::Error + Send + Sync>;

/// What went wrong, in the terms a player can act on. A new kind doesn't compile until
/// [`ErrorKind::sentence`] has words for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    Offline,
    ServerDown,
    ClockWrong,
    DiskFull,
    NoPermission,
    FileInUse,
    /// A downloaded file arrived damaged. Our own files that won't parse are not this.
    Corrupted,
    GameRunning,
    AlreadyRunning,
    /// This computer or this version can't do it. The context is the sentence the player reads.
    Unsupported,
    /// The player's input can't be used. The context is the sentence the player reads.
    Invalid,
    Cancelled,
    Other,
}

impl ErrorKind {
    /// What happened, then what to do. Empty for `Unsupported` and `Invalid`, whose words are the
    /// error's context: print [`Error::sentence`], which covers every kind.
    pub fn sentence(self) -> &'static str {
        match self {
            Self::Offline => {
                "Prism Rust can't reach the internet. Check your connection, then try again."
            }
            Self::ServerDown => "A download server isn't answering. Try again in a few minutes.",
            Self::ClockWrong => {
                "Secure connections fail because this computer's date or time is wrong. \
                 Set the correct date and time, then try again."
            }
            Self::DiskFull => {
                "There isn't enough free disk space. Free some space, then try again."
            }
            Self::NoPermission => {
                "Prism Rust isn't allowed to change a file in its folder. \
                 An antivirus or Windows' Controlled folder access may be blocking it. \
                 Allow Prism Rust, then try again."
            }
            Self::FileInUse => {
                "Another program is using a file Prism Rust needs. \
                 Close the game, or wait a moment for your antivirus, then try again."
            }
            Self::Corrupted => {
                "A downloaded file arrived damaged. \
                 Try again. If it keeps happening, something on your network is changing downloads."
            }
            Self::GameRunning => "The game is running. Close the game first.",
            Self::AlreadyRunning => {
                "Prism Rust is already running. Close the other copy, or use that one."
            }
            Self::Unsupported | Self::Invalid => "",
            Self::Cancelled => "Stopped.",
            Self::Other => "Something went wrong. Copy the details below when you report it.",
        }
    }

    /// The one place operating system error codes become kinds.
    pub fn from_io(err: &io::Error) -> Self {
        match err.raw_os_error() {
            Some(code) if codes::DISK_FULL.contains(&code) => Self::DiskFull,
            Some(code) if codes::NO_PERMISSION.contains(&code) => Self::NoPermission,
            Some(code) if codes::FILE_IN_USE.contains(&code) => Self::FileInUse,
            Some(_) => Self::Other,
            // tempfile wraps the system's error to add the path, which hides the code.
            None => match err.kind() {
                io::ErrorKind::StorageFull => Self::DiskFull,
                io::ErrorKind::PermissionDenied => Self::NoPermission,
                _ => Self::Other,
            },
        }
    }
}

#[cfg(unix)]
mod codes {
    /// ENOSPC
    pub const DISK_FULL: &[i32] = &[28];
    /// EPERM, EACCES
    pub const NO_PERMISSION: &[i32] = &[1, 13];
    /// Unix lets a file in use be renamed and deleted.
    pub const FILE_IN_USE: &[i32] = &[];
}

#[cfg(windows)]
mod codes {
    /// ERROR_HANDLE_DISK_FULL, ERROR_DISK_FULL
    pub const DISK_FULL: &[i32] = &[39, 112];
    /// ERROR_ACCESS_DENIED
    pub const NO_PERMISSION: &[i32] = &[5];
    /// ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION
    pub const FILE_IN_USE: &[i32] = &[32, 33];
}

/// Displays as its context alone; the cause is in `source()`, so a printed chain says each part once.
#[derive(Debug, thiserror::Error)]
#[error("{context}")]
pub struct Error {
    kind: ErrorKind,
    context: String,
    source: Option<Source>,
}

impl Error {
    /// For `Unsupported` and `Invalid` the context is the sentence the player reads. For any other
    /// kind it is a detail: what was being done, and to what.
    pub fn new(kind: ErrorKind, context: impl Into<String>) -> Self {
        Self {
            kind,
            context: context.into(),
            source: None,
        }
    }

    /// A failed file operation on `path`, with the kind its operating system code maps to.
    pub fn io(path: impl AsRef<Path>, err: io::Error) -> Self {
        Self::new(
            ErrorKind::from_io(&err),
            path.as_ref().display().to_string(),
        )
        .with_source(err)
    }

    #[must_use]
    pub fn with_source(mut self, source: impl Into<Source>) -> Self {
        self.source = Some(source.into());
        self
    }

    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// What the player reads: the kind's sentences, or the context for `Unsupported` and `Invalid`.
    pub fn sentence(&self) -> &str {
        match self.kind.sentence() {
            "" => &self.context,
            words => words,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [ErrorKind; 13] = [
        ErrorKind::Offline,
        ErrorKind::ServerDown,
        ErrorKind::ClockWrong,
        ErrorKind::DiskFull,
        ErrorKind::NoPermission,
        ErrorKind::FileInUse,
        ErrorKind::Corrupted,
        ErrorKind::GameRunning,
        ErrorKind::AlreadyRunning,
        ErrorKind::Unsupported,
        ErrorKind::Invalid,
        ErrorKind::Cancelled,
        ErrorKind::Other,
    ];

    #[test]
    fn only_unsupported_and_invalid_have_no_words_of_their_own() {
        let silent: Vec<ErrorKind> = ALL
            .into_iter()
            .filter(|kind| kind.sentence().is_empty())
            .collect();
        assert_eq!(silent, [ErrorKind::Unsupported, ErrorKind::Invalid]);
    }

    #[test]
    fn an_error_speaks_its_context_only_when_its_kind_has_no_words() {
        let unknown = Error::new(ErrorKind::Invalid, "Minecraft 9.9 doesn't exist.");
        assert_eq!(unknown.sentence(), "Minecraft 9.9 doesn't exist.");
        let too_old = Error::new(
            ErrorKind::Unsupported,
            "Minecraft 1.0 can't be played here.",
        );
        assert_eq!(too_old.sentence(), "Minecraft 1.0 can't be played here.");

        let running = Error::new(ErrorKind::GameRunning, "installation 1a2b3c4d");
        assert_eq!(
            running.sentence(),
            "The game is running. Close the game first."
        );
    }

    #[cfg(unix)]
    #[test]
    fn unix_codes_map_to_kinds() {
        let kind = |code| ErrorKind::from_io(&io::Error::from_raw_os_error(code));
        assert_eq!(kind(28), ErrorKind::DiskFull, "ENOSPC");
        assert_eq!(kind(13), ErrorKind::NoPermission, "EACCES");
        assert_eq!(kind(1), ErrorKind::NoPermission, "EPERM");
        assert_eq!(kind(2), ErrorKind::Other, "ENOENT");
        assert_eq!(
            kind(5),
            ErrorKind::Other,
            "EIO, which is 'access denied' on Windows"
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_codes_map_to_kinds() {
        let kind = |code| ErrorKind::from_io(&io::Error::from_raw_os_error(code));
        assert_eq!(kind(39), ErrorKind::DiskFull, "ERROR_HANDLE_DISK_FULL");
        assert_eq!(kind(112), ErrorKind::DiskFull, "ERROR_DISK_FULL");
        assert_eq!(kind(5), ErrorKind::NoPermission, "ERROR_ACCESS_DENIED");
        assert_eq!(kind(32), ErrorKind::FileInUse, "ERROR_SHARING_VIOLATION");
        assert_eq!(kind(33), ErrorKind::FileInUse, "ERROR_LOCK_VIOLATION");
        assert_eq!(kind(2), ErrorKind::Other, "ERROR_FILE_NOT_FOUND");
    }

    #[test]
    fn an_io_error_without_a_code_still_maps() {
        let denied = io::Error::new(io::ErrorKind::PermissionDenied, "wrapped with its path");
        assert_eq!(ErrorKind::from_io(&denied), ErrorKind::NoPermission);
        let full = io::Error::new(io::ErrorKind::StorageFull, "wrapped with its path");
        assert_eq!(ErrorKind::from_io(&full), ErrorKind::DiskFull);
    }
}

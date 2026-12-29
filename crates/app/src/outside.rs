//! The one door to programs outside the launcher: a browser, a file's own program, the file manager.

use std::ffi::OsStr;
use std::io;

/// Opens `target` with the system's own program for it.
#[cfg(not(test))]
pub fn open(target: impl AsRef<OsStr>) -> io::Result<()> {
    open::that_detached(target)
}

/// A test build opens nothing, so that no test puts a page or a folder on somebody's screen. It keeps
/// what was asked for, and [`opened`] hands that out.
#[cfg(test)]
pub fn open(target: impl AsRef<OsStr>) -> io::Result<()> {
    asked().push(target.as_ref().to_owned());
    Ok(())
}

/// What tests asked to open since the last call, on any thread.
#[cfg(test)]
pub fn opened() -> Vec<std::ffi::OsString> {
    std::mem::take(&mut *asked())
}

#[cfg(test)]
fn asked() -> std::sync::MutexGuard<'static, Vec<std::ffi::OsString>> {
    static ASKED: std::sync::Mutex<Vec<std::ffi::OsString>> = std::sync::Mutex::new(Vec::new());
    ASKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::{open, opened};

    #[test]
    fn a_test_build_opens_nothing_and_keeps_what_was_asked() {
        open("https://example.com/a-page-no-test-may-open").unwrap();
        let asked = opened();
        assert!(
            asked
                .iter()
                .any(|target| target == "https://example.com/a-page-no-test-may-open")
        );
    }
}

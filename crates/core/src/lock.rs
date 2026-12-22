//! One launcher at a time in a data folder: two of them writing the same files corrupt them.

use std::fs::{File, OpenOptions};

use fs4::{FileExt, TryLockError};

use crate::error::{Error, ErrorKind};
use crate::paths::DataPaths;

/// The data folder is ours until this is dropped, or the process ends however it ends.
#[derive(Debug)]
#[must_use]
pub struct DataLock {
    _file: File,
}

impl DataLock {
    /// Never waits: a folder another copy holds is `AlreadyRunning`. The data folder must exist
    /// ([`DataPaths::ensure`]).
    pub fn acquire(paths: &DataPaths) -> Result<Self, Error> {
        let path = paths.lock_file();
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|err| Error::io(&path, err))?;
        // Called by its full path: std's `File` has a `try_lock` of its own, which would win.
        match FileExt::try_lock(&file) {
            Ok(()) => Ok(Self { _file: file }),
            Err(TryLockError::WouldBlock) => Err(Error::new(
                ErrorKind::AlreadyRunning,
                format!("another copy holds {}", path.display()),
            )),
            Err(TryLockError::Error(err)) => Err(Error::io(&path, err)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_data_folder_has_one_holder_at_a_time() {
        let folder = tempfile::tempdir().unwrap();
        let other_folder = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
        let other = DataPaths::current(Some(other_folder.path().to_owned())).unwrap();

        let held = DataLock::acquire(&paths).unwrap();
        assert_eq!(
            DataLock::acquire(&paths).unwrap_err().kind(),
            ErrorKind::AlreadyRunning
        );
        let _elsewhere = DataLock::acquire(&other).unwrap();
        drop(held);
        let _again = DataLock::acquire(&paths).unwrap();
    }
}

//! The files cache: files by their hash, for whichever installation wants them next. Whoever takes one
//! checks it first, and the whole folder can be deleted at any time.

use std::error::Error as StdError;
use std::fs;
use std::path::{Path, PathBuf};

use super::download::{copy_beside, make_folder_of};
use super::verify::Hash;
use crate::error::Error;
use crate::fs::{remove_retry, rename_retry};
use crate::paths::DataPaths;

pub(super) struct FilesCache {
    folder: PathBuf,
}

impl FilesCache {
    pub(super) fn new(paths: &DataPaths) -> Self {
        Self {
            folder: paths.cache_files(),
        }
    }

    /// Where the file with this hash is, if it is there.
    pub(super) fn entry(&self, hash: Hash) -> PathBuf {
        let algorithm = match hash {
            Hash::Sha1(_) => "sha1",
            Hash::Sha512(_) => "sha512",
        };
        let hash = hash.to_string();
        self.folder.join(algorithm).join(&hash[..2]).join(&hash)
    }

    /// Keeps a file that was found to have this hash. When it can't be kept, the next one who wants it
    /// downloads it again.
    pub(super) fn keep(&self, file: &Path, hash: Hash) {
        let entry = self.entry(hash);
        if entry.exists() {
            return;
        }
        if let Err(err) = put(file, &entry) {
            let error = &err as &dyn StdError;
            tracing::warn!(error, "a download isn't kept in the files cache");
        }
    }
}

/// Gives a file a second name, or copies it where that can't be: to another disk, say. Either is made
/// under a name of its own first, so `to` is never half a file.
pub(super) fn put(from: &Path, to: &Path) -> Result<(), Error> {
    let folder = make_folder_of(to)?;
    let linked = tempfile::Builder::new().make_in(folder, |path| fs::hard_link(from, path));
    let new = match linked {
        Ok(linked) => linked.into_temp_path(),
        Err(_) => copy_beside(from, folder)?.into_temp_path(),
    };
    new.persist(to).or_else(|held| rename_retry(&held.path, to))
}

pub(super) fn forget(entry: &Path) {
    if let Err(err) = remove_retry(entry) {
        tracing::warn!(error = &err as &dyn StdError, "a damaged file stays");
    }
}

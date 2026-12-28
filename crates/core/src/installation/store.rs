//! The installations on disk, one folder each: `installations/<id>/`, with `installation.toml` and
//! the game folder in it.

use std::fs;
use std::io;
use std::path::{Component as PathPart, Path, PathBuf};
use std::sync::Arc;

use tokio::sync::Mutex;
use uuid::Uuid;

use super::model::{FILE, Installation, Parsed};
use crate::error::{Error, ErrorKind};
use crate::fs::{Stored, read_with_backup, remove_retry, write_atomic};
use crate::launch::is_running;
use crate::loader::LoaderKind;
use crate::paths::DataPaths;

const GAME_FOLDER: &str = "minecraft";

/// What a folder in `installations/` holds.
#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    Ready(Installation),
    /// It can be opened or deleted, and nothing else.
    Unusable {
        id: String,
        why: Unusable,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unusable {
    /// Neither the file nor its `.bak` parses.
    Damaged,
    NewerVersion,
    /// The system didn't let us read it, for this reason. The file itself may be fine.
    Unreadable(ErrorKind),
}

impl Unusable {
    /// The one copy of these words, for the app and the dev CLI.
    pub fn sentence(self) -> &'static str {
        match self {
            Self::Damaged => "This installation's settings file is damaged.",
            Self::NewerVersion => "A newer version of Prism Rust made this installation.",
            Self::Unreadable(kind) => kind.sentence(),
        }
    }
}

/// Everything that reads or writes installations goes through one of these, which lets one change
/// happen at a time.
pub struct InstallationStore {
    folder: PathBuf,
    turn: Mutex<()>,
    new_id: Arc<dyn Fn() -> String + Send + Sync>,
}

impl InstallationStore {
    pub fn new(paths: &DataPaths) -> Self {
        Self {
            folder: paths.installations(),
            turn: Mutex::default(),
            new_id: Arc::new(random_id),
        }
    }

    /// By name, and those that can't be used last.
    pub async fn list(&self) -> Result<Vec<Entry>, Error> {
        let folder = self.folder.clone();
        self.in_turn(move || list(&folder)).await
    }

    pub async fn get(&self, id: &str) -> Result<Installation, Error> {
        let (folder, id) = (self.folder.clone(), id.to_owned());
        self.in_turn(move || get(&folder, &id)).await
    }

    /// Makes the folder and the file. Nothing is downloaded until the first start.
    pub async fn create(
        &self,
        name: &str,
        minecraft: &str,
        memory_mb: Option<u32>,
    ) -> Result<Installation, Error> {
        self.create_with_loader(name, minecraft, None, memory_mb)
            .await
    }

    /// [`InstallationStore::create`], with a mod loader and its version.
    pub async fn create_with_loader(
        &self,
        name: &str,
        minecraft: &str,
        loader: Option<(LoaderKind, &str)>,
        memory_mb: Option<u32>,
    ) -> Result<Installation, Error> {
        let mut new = Installation::new(String::new(), name.trim(), minecraft, memory_mb);
        new.set_loader(loader);
        let (folder, new_id) = (self.folder.clone(), Arc::clone(&self.new_id));
        self.in_turn(move || create(&folder, new, &*new_id)).await
    }

    /// Changes what the file says now, so nothing written since the caller read it is lost.
    pub async fn update(
        &self,
        id: &str,
        change: impl FnOnce(&mut Installation) + Send + 'static,
    ) -> Result<Installation, Error> {
        let (folder, id) = (self.folder.clone(), id.to_owned());
        self.in_turn(move || {
            let mut installation = get(&folder, &id)?;
            change(&mut installation);
            save(&folder, &installation)?;
            Ok(installation)
        })
        .await
    }

    /// Deletes the installation with its worlds. `GameRunning` while its game runs.
    pub async fn delete(&self, id: &str) -> Result<(), Error> {
        let (folder, id) = (self.folder.clone(), id.to_owned());
        self.in_turn(move || delete(&folder, &id)).await
    }

    /// The installation's own folder, with its file in it.
    pub fn folder(&self, id: &str) -> PathBuf {
        self.folder.join(id)
    }

    /// Where the game keeps its worlds, mods and settings. The first start makes it.
    pub fn game_folder(&self, id: &str) -> PathBuf {
        self.folder(id).join(GAME_FOLDER)
    }

    async fn in_turn<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        let _turn = self.turn.lock().await;
        let done = tokio::task::spawn_blocking(work).await;
        done.unwrap_or_else(|err| {
            let context = "the work on the installations stopped unexpectedly";
            Err(Error::new(ErrorKind::Other, context).with_source(err))
        })
    }
}

/// The start of a v4 UUID: short, because Windows limits a path's length.
fn random_id() -> String {
    let mut id = Uuid::new_v4().simple().to_string();
    id.truncate(8);
    id
}

fn list(folder: &Path) -> Result<Vec<Entry>, Error> {
    let fail = |err| Error::io(folder, err);
    let found = match fs::read_dir(folder) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        found => found.map_err(fail)?,
    };
    let mut entries = Vec::new();
    for found in found {
        let found = found.map_err(fail)?;
        // A name with a dot in front is somebody's work in progress.
        if let Ok(id) = found.file_name().into_string()
            && !id.starts_with('.')
            && found.path().is_dir()
        {
            entries.extend(read(folder, &id));
        }
    }
    entries.sort_by_cached_key(|entry| match entry {
        Entry::Ready(installation) => {
            (0, installation.name.to_lowercase(), installation.id.clone())
        }
        Entry::Unusable { id, .. } => (1, id.clone(), String::new()),
    });
    Ok(entries)
}

/// `None` for a folder without the file.
fn read(folder: &Path, id: &str) -> Option<Entry> {
    let file = folder.join(id).join(FILE);
    let unusable = |why| Entry::Unusable {
        id: id.to_owned(),
        why,
    };
    let stored = read_with_backup(&file, |bytes| Installation::parse(id, bytes));
    Some(match stored {
        Ok(Stored::Missing) => return None,
        Ok(
            Stored::Main(Parsed::Installation(found)) | Stored::Backup(Parsed::Installation(found)),
        ) => Entry::Ready(found),
        Ok(Stored::Main(Parsed::Newer) | Stored::Backup(Parsed::Newer)) => {
            unusable(Unusable::NewerVersion)
        }
        Ok(Stored::Damaged(err)) => {
            tracing::warn!(
                error = &err as &dyn std::error::Error,
                "an installation is damaged"
            );
            unusable(Unusable::Damaged)
        }
        Err(err) => {
            tracing::warn!(
                error = &err as &dyn std::error::Error,
                "an installation can't be read"
            );
            unusable(Unusable::Unreadable(err.kind()))
        }
    })
}

fn get(folder: &Path, id: &str) -> Result<Installation, Error> {
    match read(folder, checked(id)?) {
        Some(Entry::Ready(installation)) => Ok(installation),
        Some(Entry::Unusable { why, .. }) => {
            Err(Error::new(ErrorKind::Unsupported, why.sentence()))
        }
        None => Err(unknown(id)),
    }
}

/// An id somebody typed must not lead out of the folder.
fn checked(id: &str) -> Result<&str, Error> {
    let mut parts = Path::new(id).components();
    let is_a_name = matches!(
        (parts.next(), parts.next()),
        (Some(PathPart::Normal(name)), None) if name == id
    );
    if is_a_name && !id.starts_with('.') {
        Ok(id)
    } else {
        Err(unknown(id))
    }
}

fn unknown(id: &str) -> Error {
    let words = format!("There is no installation with the id {id}.");
    Error::new(ErrorKind::Invalid, words)
}

fn create(
    folder: &Path,
    mut new: Installation,
    new_id: &dyn Fn() -> String,
) -> Result<Installation, Error> {
    if new.name.is_empty() {
        let words = "An installation needs a name.";
        return Err(Error::new(ErrorKind::Invalid, words));
    }
    fs::create_dir_all(folder).map_err(|err| Error::io(folder, err))?;
    let own = loop {
        new.id = new_id();
        let own = folder.join(&new.id);
        match fs::create_dir(&own) {
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            made => {
                made.map_err(|err| Error::io(&own, err))?;
                break own;
            }
        }
    };
    save(folder, &new).inspect_err(|_| {
        // Empty again: without its file nobody would ever see it.
        let _ = fs::remove_dir(&own);
    })?;
    Ok(new)
}

fn save(folder: &Path, installation: &Installation) -> Result<(), Error> {
    let file = folder.join(&installation.id).join(FILE);
    write_atomic(&file, installation.to_toml()?.as_bytes())
}

/// The file goes last, so an installation of which something couldn't be deleted is still listed.
fn delete(folder: &Path, id: &str) -> Result<(), Error> {
    if is_running(id) {
        return Err(Error::new(
            ErrorKind::GameRunning,
            format!("installation {id}"),
        ));
    }
    if read(folder, checked(id)?).is_none() {
        return Err(unknown(id));
    }
    let own = folder.join(id);
    let fail = |err| Error::io(&own, err);
    // Another folder that a link leads to is not ours to empty.
    if own.symlink_metadata().map_err(fail)?.is_dir() {
        for inside in fs::read_dir(&own).map_err(fail)? {
            let inside = inside.map_err(fail)?;
            if inside.file_name() != FILE {
                remove_retry(&inside.path())?;
            }
        }
    }
    remove_retry(&own)
}

#[cfg(test)]
mod tests;

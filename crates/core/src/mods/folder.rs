//! An installation's `mods/` folder: what is in it, and the changes a player makes there.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use tokio::sync::Mutex;
use tokio::task::{JoinError, JoinSet, spawn_blocking};

use super::{
    Added, Allow, Fit, JarMeta, ModInfo, OFF, Question, accepted_loaders, is_on, jar_name,
};
use crate::error::{Error, ErrorKind};
use crate::fs::{remove_retry, rename_retry};
use crate::installation::{Installation, InstallationStore};
use crate::launch::is_running;

const FOLDER: &str = "mods";
/// How many files one blocking task reads.
const FILES_AT_ONCE: usize = 16;

/// Everything that reads or changes the mods of installations goes through one of these, which lets
/// one change happen at a time.
pub struct ModStore {
    installations: Arc<InstallationStore>,
    /// What was read this session, by the installation's id and the file's name.
    seen: Mutex<HashMap<String, HashMap<String, Seen>>>,
}

/// A file as it was when it was read. It is read again when its size or its time differs.
#[derive(Clone)]
struct Seen {
    file: Listed,
    meta: JarMeta,
}

#[derive(Debug, Clone, PartialEq)]
struct Listed {
    name: String,
    size: u64,
    changed: Option<SystemTime>,
}

impl ModStore {
    pub fn new(installations: Arc<InstallationStore>) -> Self {
        Self {
            installations,
            seen: Mutex::default(),
        }
    }

    /// The game makes it at its first start with a loader, and [`ModStore::add_file`] before that.
    pub fn folder(&self, installation: &Installation) -> PathBuf {
        self.installations
            .game_folder(&installation.id)
            .join(FOLDER)
    }

    /// By name, the switched-off ones in their place.
    pub async fn list(&self, installation: &Installation) -> Result<Vec<ModInfo>, Error> {
        let mut seen = self.seen.lock().await;
        let seen = seen.entry(installation.id.clone()).or_default();
        read(&self.folder(installation), installation, seen).await
    }

    /// Renames the file, and says its new name. Asked for what it is already, it does nothing.
    pub async fn set_enabled(
        &self,
        installation: &Installation,
        file: &str,
        on: bool,
    ) -> Result<String, Error> {
        let _turn = self.seen.lock().await;
        check_not_running(installation)?;
        let (folder, file) = (self.folder(installation), file.to_owned());
        blocking(move || set_enabled(&folder, file, on)).await
    }

    /// Deletes the file.
    pub async fn remove(&self, installation: &Installation, file: &str) -> Result<(), Error> {
        let _turn = self.seen.lock().await;
        check_not_running(installation)?;
        let (folder, file) = (self.folder(installation), file.to_owned());
        blocking(move || remove_retry(&existing(&folder, &file)?)).await
    }

    /// Copies a jar into the folder. It asks before it writes anything, once for each thing that
    /// `allow` doesn't cover. Files that are in the way go when the new one is in place: should one
    /// of them stay, both are there and the error names it.
    pub async fn add_file(
        &self,
        installation: &Installation,
        source: &Path,
        allow: Allow,
    ) -> Result<Added, Error> {
        let mut seen = self.seen.lock().await;
        check_not_running(installation)?;
        let seen = seen.entry(installation.id.clone()).or_default();
        let folder = self.folder(installation);
        let there = read(&folder, installation, seen).await?;
        let (source, installation) = (source.to_owned(), installation.clone());
        let added = blocking(move || add(&folder, &source, &installation, &there, allow)).await?;
        if let Added::Done(name) = &added {
            // Its size and its time may be the replaced file's.
            seen.remove(name);
        }
        Ok(added)
    }
}

fn check_not_running(installation: &Installation) -> Result<(), Error> {
    if is_running(&installation.id) {
        let context = format!("the mods of installation {}", installation.id);
        return Err(Error::new(ErrorKind::GameRunning, context));
    }
    Ok(())
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    spawn_blocking(work)
        .await
        .unwrap_or_else(|err| Err(stopped(err)))
}

fn stopped(err: JoinError) -> Error {
    let context = "the work on the mods stopped unexpectedly";
    Error::new(ErrorKind::Other, context).with_source(err)
}

/// Opens only the files that `seen` doesn't know as they are now, and leaves there what the folder
/// has.
async fn read(
    folder: &Path,
    installation: &Installation,
    seen: &mut HashMap<String, Seen>,
) -> Result<Vec<ModInfo>, Error> {
    let own = folder.to_owned();
    let files = blocking(move || files_in(&own)).await?;
    seen.retain(|_, seen| files.contains(&seen.file));
    let new = files.iter().filter(|file| !seen.contains_key(&file.name));
    let new: Vec<Listed> = new.cloned().collect();
    let mut readers = JoinSet::new();
    for files in new.chunks(FILES_AT_ONCE) {
        let (folder, files) = (folder.to_owned(), files.to_vec());
        readers.spawn_blocking(move || {
            let read = files.into_iter().map(|file| {
                let meta = JarMeta::read(&folder.join(&file.name));
                (file, meta)
            });
            read.collect::<Vec<_>>()
        });
    }
    let accepted = accepted_loaders(installation);
    let mut mods = Vec::new();
    while let Some(read) = readers.join_next().await {
        for (file, meta) in read.map_err(stopped)? {
            match meta {
                Ok(meta) => {
                    seen.insert(file.name.clone(), Seen { file, meta });
                }
                // It may be readable the next time.
                Err(err) => {
                    tracing::warn!("{} can't be read: {err}", file.name);
                    mods.push(ModInfo::new(file.name, &JarMeta::default(), accepted));
                }
            }
        }
    }
    let known = seen.values();
    mods.extend(known.map(|seen| ModInfo::new(seen.file.name.clone(), &seen.meta, accepted)));
    mods.sort_by_cached_key(|one| (one.name.to_lowercase(), one.file_name.clone()));
    Ok(mods)
}

/// The jars, on or off. A name with a dot in front is somebody's work in progress, and loaders skip
/// it too.
fn files_in(folder: &Path) -> Result<Vec<Listed>, Error> {
    let fail = |err| Error::io(folder, err);
    let found = match fs::read_dir(folder) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        found => found.map_err(fail)?,
    };
    let mut files = Vec::new();
    for found in found {
        let found = found.map_err(fail)?;
        if let Ok(name) = found.file_name().into_string()
            && is_mod(&name)
            // Through a link. A file that is gone by now isn't there.
            && let Ok(about) = fs::metadata(found.path())
            && about.is_file()
        {
            files.push(Listed {
                name,
                size: about.len(),
                changed: about.modified().ok(),
            });
        }
    }
    Ok(files)
}

fn is_mod(name: &str) -> bool {
    !name.starts_with('.') && has_jar_ending(jar_name(name).as_ref())
}

fn has_jar_ending(name: &Path) -> bool {
    let ending = name.extension();
    ending.is_some_and(|ending| ending.eq_ignore_ascii_case("jar"))
}

/// A name that somebody typed must be a mod's in this folder, and lead nowhere else.
fn existing(folder: &Path, file: &str) -> Result<PathBuf, Error> {
    let path = folder.join(file);
    let is_a_name = Path::new(file).file_name() == Some(file.as_ref());
    if is_a_name && is_mod(file) && path.is_file() {
        Ok(path)
    } else {
        let words = format!("There is no mod file {file} in this installation.");
        Err(Error::new(ErrorKind::Invalid, words))
    }
}

fn set_enabled(folder: &Path, file: String, on: bool) -> Result<String, Error> {
    let old = existing(folder, &file)?;
    if is_on(&file) == on {
        return Ok(file);
    }
    let name = match file.strip_suffix(OFF) {
        Some(name) => name.to_owned(),
        None => format!("{file}{OFF}"),
    };
    let new = folder.join(&name);
    match new.symlink_metadata() {
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(Error::io(&new, err)),
        // A rename would take its place.
        Ok(_) => {
            let words = format!("{name} already exists next to {file}. Remove one of them first.");
            return Err(Error::new(ErrorKind::Invalid, words));
        }
    }
    rename_retry(&old, &new)?;
    Ok(name)
}

fn add(
    folder: &Path,
    source: &Path,
    installation: &Installation,
    there: &[ModInfo],
    allow: Allow,
) -> Result<Added, Error> {
    if !source
        .file_name()
        .is_some_and(|name| has_jar_ending(name.as_ref()))
    {
        let words = "Only .jar files are mods.";
        return Err(Error::new(ErrorKind::Invalid, words));
    }
    // A loader may look for `.jar` in just these letters.
    let stem = source.file_stem().unwrap_or_default();
    let name = format!("{}.jar", stem.to_string_lossy());
    let new = ModInfo::read(source, accepted_loaders(installation))?;
    if new.fit == Fit::No && !allow.misfit {
        return Ok(Added::Ask(Question::Misfit {
            made_for: new.made_for,
            loader: installation.loader().map(|(kind, _)| kind),
        }));
    }
    let same_name = |other: &&ModInfo| other.file_name.to_lowercase() == name.to_lowercase();
    let same_mod =
        |other: &ModInfo| other.enabled && other.mod_id.is_some() && other.mod_id == new.mod_id;
    let off_name = format!("{name}{OFF}").to_lowercase();
    let in_the_way: Vec<&ModInfo> = there
        .iter()
        .filter(|other| {
            same_name(other) || other.file_name.to_lowercase() == off_name || same_mod(other)
        })
        .collect();
    if let Some(first) = in_the_way.first()
        && !allow.replace
    {
        return Ok(Added::Ask(Question::Replace {
            name: first.name.clone(),
            old: in_the_way.iter().map(|old| old.file_name.clone()).collect(),
            new: name,
        }));
    }
    // The old file's own spelling: where `Sodium.jar` and `sodium.jar` are one file, the new one must
    // not be deleted as the old one.
    let own = in_the_way.iter().copied().find(same_name);
    let name = own.map_or_else(|| name.clone(), |old| old.file_name.clone());
    copy(source, folder, &name)?;
    for old in in_the_way.iter().filter(|old| old.file_name != name) {
        remove_retry(&folder.join(&old.file_name))?;
    }
    Ok(Added::Done(name))
}

/// Through a file beside it, so a copy that is cut short leaves nothing.
fn copy(source: &Path, folder: &Path, name: &str) -> Result<(), Error> {
    let from = |err| Error::io(source, err);
    let to = |err| Error::io(folder.join(name), err);
    fs::create_dir_all(folder).map_err(|err| Error::io(folder, err))?;
    // Made as any file is: `tempfile`'s own way marks it as temporary on Windows.
    let new = tempfile::Builder::new().make_in(folder, |path| File::create_new(path));
    let mut new = new.map_err(to)?;
    io::copy(&mut File::open(source).map_err(from)?, new.as_file_mut()).map_err(from)?;
    new.as_file().sync_all().map_err(to)?;
    // Deletes the file unless it has its name by then.
    let new = new.into_temp_path();
    rename_retry(&new, &folder.join(name))
}

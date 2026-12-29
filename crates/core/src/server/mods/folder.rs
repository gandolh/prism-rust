//! A server's own `mods/` folder: what is in it, and the changes a player makes there while the server
//! is stopped.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use super::super::process::is_running;
use super::super::store::ServerStore;
use super::{ServerSide, accepted_by, said_by_jar, said_by_modrinth, sha512};
use crate::error::{Error, ErrorKind};
use crate::fs::{remove_retry, rename_retry};
use crate::loader::LoaderKind;
use crate::modplatform::modrinth::{HashAlgo, Modrinth};
use crate::mods::{Added, Allow, Fit, ModInfo, Question};

pub(super) const FOLDER: &str = "mods";
/// At the end of a mod's file name when it is off. Loaders read only what ends in `.jar`.
const OFF: &str = ".disabled";

/// A mod's file on a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerMod {
    pub info: ModInfo,
    pub side: ServerSide,
}

impl ServerStore {
    /// By name, the switched-off ones in their place. Without `modrinth`, the jars' own words decide
    /// where each runs.
    pub async fn mods(
        &self,
        id: &str,
        modrinth: Option<&Modrinth>,
    ) -> Result<Vec<ServerMod>, Error> {
        let accepted = accepted_by(&self.get(id).await?);
        let with_hashes = modrinth.is_some();
        let read = move |folder: &Path| {
            let folder = folder.join(FOLDER);
            let mut mods = Vec::new();
            for file in files_in(&folder)? {
                let jar = folder.join(&file);
                let one = ServerMod {
                    info: ModInfo::read(&jar, accepted)?,
                    side: said_by_jar(&jar, accepted)?,
                };
                let hash = with_hashes.then(|| sha512(&jar)).transpose()?;
                mods.push((one, hash.unwrap_or_default()));
            }
            mods.sort_by_cached_key(|(one, _)| {
                (one.info.name.to_lowercase(), one.info.file_name.clone())
            });
            Ok(mods)
        };
        let mut mods = self.in_folder(id, read).await?;
        if let Some(modrinth) = modrinth {
            let hashes: Vec<String> = mods.iter().map(|(_, hash)| hash.clone()).collect();
            let known = modrinth.version_files(&hashes, HashAlgo::Sha512).await?;
            for (one, hash) in &mut mods {
                match said_by_modrinth(known.get(hash)) {
                    ServerSide::Unknown => {}
                    side => one.side = side,
                }
            }
        }
        Ok(mods.into_iter().map(|(one, _)| one).collect())
    }

    /// Renames the file, and says its new name. Asked for what it is already, it does nothing.
    pub async fn switch_mod(&self, id: &str, file: &str, on: bool) -> Result<String, Error> {
        let file = file.to_owned();
        self.change_mods(id, move |folder| switch(folder, file, on))
            .await
    }

    /// Deletes the file.
    pub async fn remove_mod(&self, id: &str, file: &str) -> Result<(), Error> {
        let file = file.to_owned();
        self.change_mods(id, move |folder| remove_retry(&existing(folder, &file)?))
            .await
    }

    /// Copies a jar into the folder. As for an installation, it asks before it writes anything, once
    /// for each thing that `allow` doesn't cover, and what is in the way goes when the new one is there.
    pub async fn add_mod(&self, id: &str, source: &Path, allow: Allow) -> Result<Added, Error> {
        let server = self.get(id).await?;
        let (accepted, loader) = (accepted_by(&server), server.loader().map(|(kind, _)| kind));
        let source = source.to_owned();
        self.change_mods(id, move |folder| {
            add(folder, &source, loader, accepted, allow)
        })
        .await
    }

    async fn change_mods<T: Send + 'static>(
        &self,
        id: &str,
        change: impl FnOnce(&Path) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        let own = id.to_owned();
        self.in_folder(id, move |folder| {
            if is_running(&own) {
                let words = "Stop the server before changing its mods.";
                return Err(Error::new(ErrorKind::Invalid, words));
            }
            change(&folder.join(FOLDER))
        })
        .await
    }
}

pub(super) fn is_on(file: &str) -> bool {
    is_jar(file.as_ref())
}

/// The name without what switches the mod off.
fn jar_name(file: &str) -> &str {
    file.trim_end_matches(OFF)
}

fn is_jar(file: &Path) -> bool {
    let ending = file.extension();
    ending.is_some_and(|ending| ending.eq_ignore_ascii_case("jar"))
}

/// A name with a dot in front is somebody's work in progress, and loaders skip it too.
fn is_mod(file: &str) -> bool {
    !file.starts_with('.') && is_jar(jar_name(file).as_ref())
}

/// The names of the jars, on or off, in their order.
pub(super) fn files_in(folder: &Path) -> Result<Vec<String>, Error> {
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
            && found.path().is_file()
        {
            files.push(name);
        }
    }
    files.sort();
    Ok(files)
}

/// A name that somebody typed must be a mod's in this folder, and lead nowhere else.
fn existing(folder: &Path, file: &str) -> Result<PathBuf, Error> {
    let path = folder.join(file);
    let is_a_name = Path::new(file).file_name() == Some(file.as_ref());
    if is_a_name && is_mod(file) && path.is_file() {
        Ok(path)
    } else {
        let words = format!("There is no mod file {file} on this server.");
        Err(Error::new(ErrorKind::Invalid, words))
    }
}

fn switch(folder: &Path, file: String, on: bool) -> Result<String, Error> {
    let old = existing(folder, &file)?;
    if is_on(&file) == on {
        return Ok(file);
    }
    let name = if on {
        jar_name(&file).to_owned()
    } else {
        format!("{file}{OFF}")
    };
    let new = folder.join(&name);
    // A rename would take its place.
    if new.symlink_metadata().is_ok() {
        let words = format!("{name} already exists next to {file}. Remove one of them first.");
        return Err(Error::new(ErrorKind::Invalid, words));
    }
    rename_retry(&old, &new)?;
    Ok(name)
}

fn add(
    folder: &Path,
    source: &Path,
    loader: Option<LoaderKind>,
    accepted: &[&str],
    allow: Allow,
) -> Result<Added, Error> {
    if !is_jar(source) {
        let words = "Only .jar files are mods.";
        return Err(Error::new(ErrorKind::Invalid, words));
    }
    let new = ModInfo::read(source, accepted)?;
    if new.fit == Fit::No && !allow.misfit {
        let made_for = new.made_for;
        return Ok(Added::Ask(Question::Misfit { made_for, loader }));
    }
    let mut in_the_way = Vec::new();
    // A loader may look for `.jar` in just these letters.
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let mut name = format!("{stem}.jar");
    for file in files_in(folder)? {
        let there = ModInfo::read(&folder.join(&file), accepted)?;
        let is_same_mod = there.enabled && there.mod_id.is_some() && there.mod_id == new.mod_id;
        if is_same_mod || jar_name(&file).to_lowercase() == name.to_lowercase() {
            in_the_way.push(there);
        }
    }
    if let Some(first) = in_the_way.first()
        && !allow.replace
    {
        return Ok(Added::Ask(Question::Replace {
            name: first.name.clone(),
            old: in_the_way.iter().map(|old| old.file_name.clone()).collect(),
            new: name,
        }));
    }
    // Where `Sodium.jar` and `sodium.jar` are one file, the new one must not be deleted as the old one.
    let is_same_name = |old: &&ModInfo| old.file_name.to_lowercase() == name.to_lowercase();
    if let Some(old) = in_the_way.iter().find(is_same_name) {
        name = old.file_name.clone();
    }
    copy(source, folder, &name)?;
    for old in in_the_way.iter().filter(|old| old.file_name != name) {
        remove_retry(&folder.join(&old.file_name))?;
    }
    Ok(Added::Done(name))
}

/// Through a file beside it, so a copy that is cut short leaves nothing.
pub(super) fn copy(source: &Path, folder: &Path, name: &str) -> Result<(), Error> {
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

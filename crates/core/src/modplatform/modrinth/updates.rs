//! Updates of the mods that Modrinth knows. They are found by what is in the files, so nothing is
//! written down about a mod. Each update goes in on its own, and its mod is there once before it and
//! once after it.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::Arc;

use tempfile::{TempDir, TempPath};
use tokio::runtime::Handle;
use tokio::sync::watch;

use super::api::{Dependency, DependencyType, HashAlgo, Version, VersionType};
use super::install::{InstallPlan, Installed, InstalledMod, ModInstaller, PlannedMod, PresentMod};
use crate::error::{Error, ErrorKind};
use crate::fs::{remove_retry, rename_retry};
use crate::installation::Installation;
use crate::launch::is_running;
use crate::meta::cache::blocking;
use crate::modplatform::safe_file_name;
use crate::mods::{ModStore, accepted_loaders};
use crate::net::Url;
use crate::net::download::{DownloadItem, DownloadOptions, Hash, download};
use crate::task::{JobContext, JobHandle, Progress, Stage, spawn_job};

/// At the end of a mod's file name when it is off.
const OFF: &str = ".disabled";

/// Finds updates and puts them in. It holds nothing of its own. While its job runs, nobody else changes
/// the folder: the app and the dev CLI see to that.
#[derive(Clone)]
pub struct ModUpdater {
    installer: Arc<ModInstaller>,
    mods: Arc<ModStore>,
}

/// What a check found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Checked {
    /// By the mods' names.
    pub updates: Vec<Update>,
    /// How many files are from Modrinth.
    pub known: usize,
    /// How many aren't, and can't be checked.
    pub unknown: usize,
}

/// A newer version of a mod that is in the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    /// The mod's file, as it was called at the check.
    pub file: String,
    /// As the file says it.
    pub mod_name: String,
    pub from_version: String,
    pub new: PlannedMod,
    /// The mods that only the new version needs, with what those need.
    pub new_deps: Vec<PlannedMod>,
    /// The same, for those that are there and off.
    pub switch_on: Vec<PresentMod>,
}

/// What an update job did.
#[derive(Debug, Default)]
pub struct Updated {
    pub updated: Vec<Updating>,
    pub failed: Vec<NotUpdated>,
    /// The files of the mods that came along because an update needs them.
    pub added: Vec<String>,
    /// Why it ended before the last mod, which then isn't in any of the lists above.
    pub stopped: Option<Error>,
}

/// A mod's file before and after.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Updating {
    pub old: String,
    pub new: String,
}

/// A mod whose old file is still in place.
#[derive(Debug)]
pub struct NotUpdated {
    pub file: String,
    pub mod_name: String,
    pub error: Error,
}

impl Update {
    pub fn to_version(&self) -> &str {
        &self.new.version.version_number
    }
}

impl ModUpdater {
    /// With the program's one [`ModStore`].
    pub fn new(installer: Arc<ModInstaller>, mods: Arc<ModStore>) -> Self {
        Self { installer, mods }
    }

    /// Asks Modrinth about every file, the switched-off ones too. An update that can't be used, because
    /// a mod it needs isn't there for this installation, is left out, and the log says why.
    pub async fn check(&self, installation: &Installation) -> Result<Checked, Error> {
        if accepted_loaders(installation).is_empty() {
            let words = "Add a loader to this installation to use mods.";
            return Err(refused(words));
        }
        let files = self.mods.list(installation).await?;
        let there = self.installer.installed(installation).await?;
        let newest = self.newest_of_each(installation, &there).await?;
        let mut updates = Vec::new();
        for one in &there {
            let Some(new) = newest.get(&one.version.id) else {
                continue;
            };
            let is_newer = new.date_published > one.version.date_published;
            if new.id == one.version.id || !is_newer {
                continue;
            }
            let info = files.iter().find(|file| file.file_name == one.file_name);
            let name = info.map_or(&one.file_name, |info| &info.name);
            match self.update(installation, one, name, new, &there).await {
                Ok(update) => updates.push(update),
                Err(err) if is_about_this_mod(err.kind()) => {
                    let error = &err as &dyn std::error::Error;
                    tracing::warn!(error, "{name} can't be updated to {}", new.version_number);
                }
                Err(err) => return Err(err),
            }
        }
        Ok(Checked {
            updates,
            known: there.len(),
            unknown: files.len().saturating_sub(there.len()),
        })
    }

    /// What Modrinth has for the installation, by the id of the version that is there. A mod on a release
    /// goes to releases, one on a beta to betas too, and one on an alpha to any.
    async fn newest_of_each(
        &self,
        installation: &Installation,
        there: &[InstalledMod],
    ) -> Result<HashMap<String, Version>, Error> {
        use VersionType::{Alpha, Beta, Release};
        let loaders = accepted_loaders(installation);
        let games = [installation.minecraft()];
        let mut newest = HashMap::new();
        for types in [&[Release][..], &[Release, Beta], &[Release, Beta, Alpha]] {
            let of_kind = there
                .iter()
                .map(|one| &one.version)
                .filter(|version| types.last() == Some(&version.version_type));
            // Any file of a version stands for its project, so the first one will do.
            let asked = of_kind.filter_map(|version| {
                let hash = &version.files.first()?.hashes.sha512;
                Some((hash.clone(), version.id.clone()))
            });
            let asked: Vec<(String, String)> = asked.collect();
            let hashes: Vec<String> = asked.iter().map(|(hash, _)| hash.clone()).collect();
            let modrinth = self.installer.modrinth();
            let answer =
                modrinth.version_files_update(&hashes, HashAlgo::Sha512, loaders, &games, types);
            let answer = answer.await?;
            let found = asked.into_iter();
            newest.extend(found.filter_map(|(hash, id)| Some((id, answer.get(&hash)?.clone()))));
        }
        Ok(newest)
    }

    async fn update(
        &self,
        installation: &Installation,
        old: &InstalledMod,
        name: &str,
        new: &Version,
        there: &[InstalledMod],
    ) -> Result<Update, Error> {
        let mut update = Update {
            file: old.file_name.clone(),
            mod_name: name.to_owned(),
            from_version: old.version.version_number.clone(),
            new: to_download(name, new)?,
            new_deps: Vec::new(),
            switch_on: Vec::new(),
        };
        let needed_before: Vec<&Dependency> = required(&old.version).collect();
        for need in required(new) {
            if needed_before.iter().any(|old| is_same(old, need)) {
                continue;
            }
            let project = match (&need.project_id, &need.version_id) {
                (Some(id), _) => id.clone(),
                (None, Some(id)) => {
                    let found = self.installer.modrinth().versions(&[id]).await?;
                    let found = found.into_iter().next().map(|version| version.project_id);
                    found.ok_or_else(|| {
                        refused(format!(
                            "{name} needs a mod that isn't on Modrinth anymore."
                        ))
                    })?
                }
                // From somewhere else, and nobody can say what it is.
                (None, None) => continue,
            };
            let is_on = |one: &InstalledMod| one.enabled && one.version.project_id == project;
            if there.iter().any(is_on) {
                continue;
            }
            let version = need.version_id.as_deref();
            // Boxed: it is a large future inside others.
            let plan = Box::pin(self.installer.plan_install(installation, &project, version));
            let plan = plan.await?;
            let is_new = |new: &PlannedMod| {
                let mut known = update.new_deps.iter();
                known.all(|known| known.version.project_id != new.version.project_id)
            };
            let add: Vec<PlannedMod> = plan.add.into_iter().filter(is_new).collect();
            update.new_deps.extend(add);
            // A mod that is off needs nothing yet.
            if old.enabled {
                let known = |one: &PresentMod| !update.switch_on.contains(one);
                let off: Vec<PresentMod> = plan.switch_on.into_iter().filter(known).collect();
                update.switch_on.extend(off);
            }
        }
        Ok(update)
    }

    /// Updates these mods one after the other. One that fails keeps its old file and stops no other,
    /// unless what stopped it would stop them all. A cancel ends the job before the next file goes in.
    /// The progress counts mods.
    pub fn apply(
        &self,
        installation: Installation,
        updates: Vec<Update>,
        options: DownloadOptions,
        handle: &Handle,
    ) -> JobHandle<Updated> {
        let updater = self.clone();
        spawn_job(handle, |job_ctx| async move {
            let work = updater.update_all(&installation, &updates, &options, &job_ctx);
            work.await
        })
    }

    /// An error when nothing came of it at all.
    async fn update_all(
        &self,
        installation: &Installation,
        updates: &[Update],
        options: &DownloadOptions,
        job_ctx: &JobContext,
    ) -> Result<Updated, Error> {
        check_not_running(installation)?;
        let partial = options.paths.cache_partial();
        // Among the partial downloads, whose old ones are deleted, should this one be cut off.
        let folder = blocking(move || {
            let made = fs::create_dir_all(&partial).and_then(|()| TempDir::new_in(&partial));
            made.map_err(|err| Error::io(&partial, err))
        });
        let folder = folder.await?;
        let mut done = Updated::default();
        job_ctx.start_stage(Stage::Downloading, updates.len() as u64, 0);
        for (place, update) in updates.iter().enumerate() {
            // Two mods may call their files the same.
            let file = folder.path().join(place.to_string());
            let file = file.join(&update.new.file_name);
            let one = self.update_one(
                installation,
                update,
                file,
                &mut done.added,
                options,
                job_ctx,
            );
            match Box::pin(one).await {
                Ok(new) => done.updated.push(Updating {
                    old: update.file.clone(),
                    new,
                }),
                Err(err) if stops_them_all(err.kind()) => {
                    done.stopped = Some(err);
                    break;
                }
                Err(error) => {
                    let cause = &error as &dyn std::error::Error;
                    tracing::warn!(error = cause, "{} wasn't updated", update.file);
                    done.failed.push(NotUpdated {
                        file: update.file.clone(),
                        mod_name: update.mod_name.clone(),
                        error,
                    });
                }
            }
            job_ctx
                .progress
                .send_modify(|progress| progress.files_done += 1);
        }
        // It deletes the files.
        let _ = blocking(move || folder.close().map_err(|err| Error::io("", err))).await;
        match done.stopped {
            Some(err) if done.updated.is_empty() && done.failed.is_empty() => Err(err),
            _ => Ok(done),
        }
    }

    /// Says what the mod's file is called now. `added` has the mods that came along so far.
    async fn update_one(
        &self,
        installation: &Installation,
        update: &Update,
        file: PathBuf,
        added: &mut Vec<String>,
        options: &DownloadOptions,
        job_ctx: &JobContext,
    ) -> Result<String, Error> {
        if job_ctx.cancel.is_cancelled() {
            return Err(Error::new(ErrorKind::Cancelled, "the update was cancelled"));
        }
        let new = &update.new;
        let item = DownloadItem::new(vec![new.url.clone()], &file)
            .size(new.size)
            .hash(new.sha512)
            .use_files_cache(true);
        // The job counts mods, and this would count its one file.
        let mut own_ctx = job_ctx.clone();
        own_ctx.progress = watch::Sender::new(Progress::default());
        let client = self.installer.modrinth().client();
        download(client, vec![item], options, &own_ctx).await?;

        let needs = self.bring_needs(installation, update, added, options, job_ctx);
        let brought = needs.await?;
        let (folder, old) = (self.mods.folder(installation), update.file.clone());
        let name = new.file_name.clone();
        let swapped = match check_not_running(installation) {
            Ok(()) => blocking(move || swap(&folder, &old, &file, &name, remove_retry)).await,
            Err(err) => Err(err),
        };
        match swapped {
            Ok(_) => added.extend(brought.added),
            Err(_) => self.take_back(installation, brought).await,
        }
        swapped
    }

    /// Installs what the new version needs, all of it or nothing, before the version itself goes in.
    async fn bring_needs(
        &self,
        installation: &Installation,
        update: &Update,
        added: &[String],
        options: &DownloadOptions,
        job_ctx: &JobContext,
    ) -> Result<Installed, Error> {
        let folder = self.mods.folder(installation);
        // Another update may have needed them too.
        let new = update.new_deps.iter();
        let new = new.filter(|one| !added.contains(&one.file_name));
        let off = update.switch_on.iter();
        let off = off.filter(|one| folder.join(&one.file_name).exists());
        let plan = InstallPlan {
            installation: installation.clone(),
            title: update.mod_name.clone(),
            add: new.cloned().collect(),
            already_there: Vec::new(),
            switch_on: off.cloned().collect(),
        };
        if plan.add.is_empty() && plan.switch_on.is_empty() {
            return Ok(Installed::default());
        }
        let handle = Handle::current();
        let job = self.installer.run_install(plan, options.clone(), &handle);
        let cancel = job.cancel.clone();
        let mut ended = pin!(job.wait());
        let done = tokio::select! {
            done = &mut ended => done,
            () = job_ctx.cancel.cancelled() => {
                cancel.cancel();
                ended.await
            }
        };
        let done = done?;
        for kept in &done.kept {
            job_ctx.log(kept.sentence());
        }
        Ok(done)
    }

    async fn take_back(&self, installation: &Installation, brought: Installed) {
        let stays = |file: &str, err: Error| {
            let error = &err as &dyn std::error::Error;
            tracing::warn!(error, "{file} stays, and no mod needs it");
        };
        for file in &brought.switched_on {
            if let Err(err) = self.mods.set_enabled(installation, file, false).await {
                stays(file, err);
            }
        }
        for file in &brought.added {
            if let Err(err) = self.mods.remove(installation, file).await {
                stays(file, err);
            }
        }
    }
}

fn refused(words: impl Into<String>) -> Error {
    Error::new(ErrorKind::Unsupported, words)
}

fn check_not_running(installation: &Installation) -> Result<(), Error> {
    let id = &installation.id;
    if is_running(id) {
        let context = format!("the mods of installation {id}");
        return Err(Error::new(ErrorKind::GameRunning, context));
    }
    Ok(())
}

/// Whether the words for it name a mod that can't be had. Anything else would go wrong for the others
/// too.
fn is_about_this_mod(kind: ErrorKind) -> bool {
    matches!(kind, ErrorKind::Unsupported | ErrorKind::Invalid)
}

fn stops_them_all(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::Cancelled | ErrorKind::Offline | ErrorKind::DiskFull | ErrorKind::GameRunning
    )
}

fn required(version: &Version) -> impl Iterator<Item = &Dependency> {
    let all = version.dependencies.iter();
    all.filter(|one| one.dependency_type == DependencyType::Required)
}

/// Whether both are about the same mod.
fn is_same(one: &Dependency, other: &Dependency) -> bool {
    match (&one.project_id, &other.project_id) {
        (Some(one), Some(other)) => one == other,
        _ => one.version_id.is_some() && one.version_id == other.version_id,
    }
}

/// The version's file, with a name every system can hold.
fn to_download(title: &str, version: &Version) -> Result<PlannedMod, Error> {
    let unusable = || {
        let id = &version.id;
        refused(format!("version {id} of {title} has no file to download"))
    };
    let mut files = version.files.iter();
    let file = files.find(|file| file.primary).or(version.files.last());
    let file = file.ok_or_else(unusable)?;
    let sha512 = Hash::from_hex(&file.hashes.sha512);
    let sha512 = sha512.filter(|hash| matches!(hash, Hash::Sha512(_)));
    Ok(PlannedMod {
        title: title.to_owned(),
        version: version.clone(),
        file_name: safe_file_name(&file.filename, ".jar").ok_or_else(|| {
            let name = file.filename.replace(char::is_control, "?");
            refused(format!(
                "Modrinth sent a file name Prism Rust won't write: {name}."
            ))
        })?,
        size: file.size,
        url: Url::parse(&file.url).map_err(|err| unusable().with_source(err))?,
        sha512: sha512.ok_or_else(unusable)?,
    })
}

/// Puts the new file, which was checked when it arrived, in the place of a mod's old one, and says what
/// it is called there. A mod that is off stays off. `remove` deletes the old file once the new one is in
/// place, and the new one again when the old one can't go.
fn swap(
    folder: &Path,
    old: &str,
    source: &Path,
    name: &str,
    remove: impl Fn(&Path) -> Result<(), Error>,
) -> Result<String, Error> {
    let old_path = folder.join(old);
    if !old_path.is_file() {
        let words = format!("There is no mod file {old} in this installation.");
        return Err(Error::new(ErrorKind::Invalid, words));
    }
    let mut name = name.to_owned();
    if old.ends_with(OFF) {
        name.push_str(OFF);
    }
    // The old one's own spelling: where `Lamps.jar` and `lamps.jar` are one file, the new one must not be
    // deleted as the old one.
    if name.to_lowercase() == old.to_lowercase() {
        old.clone_into(&mut name);
    } else {
        check_is_free(folder, &name, old)?;
    }
    let new_path = folder.join(&name);
    rename_retry(&copy_beside(source, folder)?, &new_path)?;
    if name == old {
        return Ok(name);
    }
    if let Err(err) = remove(&old_path) {
        return Err(match remove(&new_path) {
            Ok(()) => err,
            Err(_) => {
                let words = format!(
                    "{old} and {name} are both in the mods folder now. Close Minecraft and remove \
                     {name}."
                );
                Error::new(ErrorKind::Invalid, words).with_source(err)
            }
        });
    }
    Ok(name)
}

/// Refuses a name that another file has, on or off: a rename would take that one's place.
fn check_is_free(folder: &Path, name: &str, old: &str) -> Result<(), Error> {
    let fail = |err| Error::io(folder, err);
    let bare = |name: &str| name.strip_suffix(OFF).unwrap_or(name).to_lowercase();
    for entry in fs::read_dir(folder).map_err(fail)? {
        let there = entry.map_err(fail)?.file_name();
        let there = there.to_string_lossy();
        if there != old && bare(&there) == bare(name) {
            let words = format!("{there} already exists next to {old}. Remove one of them first.");
            return Err(Error::new(ErrorKind::Invalid, words));
        }
    }
    Ok(())
}

/// A whole copy under a name that no loader reads. It deletes itself unless it is renamed.
fn copy_beside(source: &Path, folder: &Path) -> Result<TempPath, Error> {
    let from = |err| Error::io(source, err);
    let to = |err| Error::io(folder, err);
    // Made as any file is: `tempfile`'s own way marks it as temporary on Windows.
    let copy = tempfile::Builder::new().make_in(folder, |path| File::create_new(path));
    let mut copy = copy.map_err(to)?;
    io::copy(&mut File::open(source).map_err(from)?, copy.as_file_mut()).map_err(from)?;
    copy.as_file().sync_all().map_err(to)?;
    Ok(copy.into_temp_path())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mods folder with these files, and the new one that arrived somewhere else.
    fn folder(files: &[&str]) -> (TempDir, PathBuf, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let mods = folder.path().join("mods");
        fs::create_dir(&mods).unwrap();
        for file in files {
            fs::write(mods.join(file), format!("old {file}")).unwrap();
        }
        let source = folder.path().join("arrived.jar");
        fs::write(&source, "new").unwrap();
        (folder, mods, source)
    }

    /// Everything in the folder with what is in it, hidden files too.
    fn files(folder: &Path) -> Vec<(String, String)> {
        let entries = fs::read_dir(folder).unwrap().map(|entry| {
            let entry = entry.unwrap();
            let text = fs::read_to_string(entry.path()).unwrap();
            (entry.file_name().into_string().unwrap(), text)
        });
        let mut files: Vec<_> = entries.collect();
        files.sort();
        files
    }

    fn file(name: &str, text: &str) -> (String, String) {
        (name.to_owned(), text.to_owned())
    }

    #[test]
    fn the_new_file_takes_the_old_ones_place() {
        for (old, name, expected) in [
            ("lamps-1.jar", "lamps-2.jar", "lamps-2.jar"),
            ("lamps.jar", "lamps.jar", "lamps.jar"),
            (
                "lamps-1.jar.disabled",
                "lamps-2.jar",
                "lamps-2.jar.disabled",
            ),
            ("lamps.jar.disabled", "lamps.jar", "lamps.jar.disabled"),
            // One file on Windows, so the old one's spelling stays.
            ("Lamps.jar", "lamps.jar", "Lamps.jar"),
        ] {
            let (_folder, mods, source) = folder(&[old, "wires.jar"]);
            // The new one is there before the old one goes, and nothing else is asked to go.
            let remove = |path: &Path| {
                assert_eq!(path, mods.join(old));
                assert_eq!(fs::read_to_string(mods.join(expected)).unwrap(), "new");
                remove_retry(path)
            };
            let now = swap(&mods, old, &source, name, remove).unwrap();
            assert_eq!(now, expected);
            let left = [file(expected, "new"), file("wires.jar", "old wires.jar")];
            assert_eq!(files(&mods), left, "{old}");
        }
    }

    #[test]
    fn an_old_file_that_cant_go_stays_and_the_new_one_goes() {
        let (_folder, mods, source) = folder(&["lamps-1.jar"]);
        let held = |path: &Path| {
            if path.ends_with("lamps-1.jar") {
                return Err(Error::new(ErrorKind::FileInUse, "held"));
            }
            remove_retry(path)
        };
        let err = swap(&mods, "lamps-1.jar", &source, "lamps-2.jar", held).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::FileInUse);
        assert_eq!(files(&mods), [file("lamps-1.jar", "old lamps-1.jar")]);
    }

    #[test]
    fn when_neither_file_can_go_the_player_hears_of_both() {
        let (_folder, mods, source) = folder(&["lamps-1.jar"]);
        let held = |_: &Path| Err(Error::new(ErrorKind::FileInUse, "held"));
        let err = swap(&mods, "lamps-1.jar", &source, "lamps-2.jar", held).unwrap_err();
        assert_eq!(
            err.sentence(),
            "lamps-1.jar and lamps-2.jar are both in the mods folder now. Close Minecraft and remove \
             lamps-2.jar."
        );
    }

    #[test]
    fn a_name_that_another_file_has_is_not_taken() {
        for there in ["lamps-2.jar", "lamps-2.jar.disabled", "LAMPS-2.jar"] {
            for old in ["lamps-1.jar", "lamps-1.jar.disabled"] {
                let (_folder, mods, source) = folder(&[old, there]);
                let before = files(&mods);
                let err = swap(&mods, old, &source, "lamps-2.jar", remove_retry).unwrap_err();
                assert_eq!(
                    err.sentence(),
                    format!("{there} already exists next to {old}. Remove one of them first.")
                );
                assert_eq!(files(&mods), before);
            }
        }
    }

    #[test]
    fn a_mod_that_is_gone_by_now_isnt_brought_back() {
        let (_folder, mods, source) = folder(&["wires.jar"]);
        let err = swap(&mods, "lamps-1.jar", &source, "lamps-2.jar", remove_retry).unwrap_err();
        assert_eq!(
            err.sentence(),
            "There is no mod file lamps-1.jar in this installation."
        );
        assert_eq!(files(&mods).len(), 1);
    }
}

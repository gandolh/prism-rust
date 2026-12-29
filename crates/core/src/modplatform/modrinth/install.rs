//! Installing a mod with what it needs: first the plan, which changes nothing, then all of it or none.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use sha2::{Digest, Sha512};
use tempfile::TempDir;
use tokio::runtime::Handle;
use tokio::sync::Mutex;

use super::api::{
    Dependency, DependencyType, HashAlgo, Modrinth, Project, Version, VersionFile, VersionType,
};
use crate::error::{Error, ErrorKind};
use crate::installation::Installation;
use crate::launch::is_running;
use crate::meta::cache::blocking;
use crate::modplatform::{made_for, safe_file_name};
use crate::mods::{Added, Allow, ModInfo, ModStore, Question, accepted_loaders};
use crate::net::Url;
use crate::net::download::{DownloadItem, DownloadOptions, Hash, download};
use crate::task::{JobContext, JobHandle, Stage, spawn_job};

/// How far from the mod that was asked for the ones it needs are looked for.
const DEEPEST: usize = 8;
const NO_LOADER: &str = "Add a loader to this installation to use mods.";
/// Modrinth has said that the file fits. What is in its way stays.
const NEW: Allow = Allow {
    replace: false,
    misfit: true,
};

/// Finds out what an install takes and does it. One for the whole program: it remembers the hash of
/// each mod's file.
pub struct ModInstaller {
    modrinth: Arc<Modrinth>,
    mods: Arc<ModStore>,
    hashes: Mutex<HashMap<PathBuf, Hashed>>,
}

/// A file as it was when it was hashed. It is read again when its size or its time differs.
#[derive(Clone, PartialEq, Eq)]
struct Hashed {
    size: u64,
    changed: Option<SystemTime>,
    sha512: String,
}

/// A file in the mods folder that Modrinth knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledMod {
    pub file_name: String,
    pub enabled: bool,
    pub version: Version,
}

/// What an install will do. Making it changes nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct InstallPlan {
    pub installation: Installation,
    /// The mod that was asked for.
    pub title: String,
    /// That one first, then what it needs. Empty when nothing has to be downloaded.
    pub add: Vec<PlannedMod>,
    pub already_there: Vec<PresentMod>,
    /// These are there too, and off.
    pub switch_on: Vec<PresentMod>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedMod {
    pub title: String,
    pub version: Version,
    /// What it will be called in the mods folder.
    pub file_name: String,
    pub size: u64,
    pub url: Url,
    pub sha512: Hash,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresentMod {
    pub title: String,
    pub file_name: String,
}

/// What an install did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Installed {
    /// The new files.
    pub added: Vec<String>,
    /// Their names now.
    pub switched_on: Vec<String>,
    pub kept: Vec<Kept>,
}

/// A mod that wasn't added: files Modrinth doesn't know hold it already.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub title: String,
    pub files: Vec<String>,
}

impl Kept {
    /// The one copy of these words, for the app and the dev CLI.
    pub fn sentence(&self) -> String {
        let files = self.files.join(" and ");
        let it = if self.files.len() == 1 {
            "it was"
        } else {
            "they were"
        };
        let title = &self.title;
        format!("{title} was already in the mods folder as {files}, so {it} kept.")
    }
}

/// A mod to look at while a plan is made.
struct Wanted {
    dependency: Dependency,
    /// The title of the mod that needs it.
    needed_by: String,
    depth: usize,
}

/// The one to install of a mod's versions: the newest release, else the newest beta, else the newest
/// alpha.
pub fn newest(versions: &[Version]) -> Option<&Version> {
    let types = [VersionType::Release, VersionType::Beta, VersionType::Alpha];
    types.into_iter().find_map(|kind| {
        let of_kind = versions.iter().filter(|one| one.version_type == kind);
        of_kind.max_by(|one, other| one.date_published.cmp(&other.date_published))
    })
}

fn refused(words: String) -> Error {
    Error::new(ErrorKind::Unsupported, words)
}

impl ModInstaller {
    pub fn new(modrinth: Arc<Modrinth>, mods: Arc<ModStore>) -> Self {
        Self {
            modrinth,
            mods,
            hashes: Mutex::default(),
        }
    }

    pub fn modrinth(&self) -> &Modrinth {
        &self.modrinth
    }

    /// The mods of the installation that Modrinth knows, found by what is in the files: a name says
    /// nothing.
    pub async fn installed(&self, installation: &Installation) -> Result<Vec<InstalledMod>, Error> {
        let files = self.mods.list(installation).await?;
        let hashes = self
            .hashes_of(&self.mods.folder(installation), &files)
            .await?;
        let all: Vec<String> = hashes.values().cloned().collect();
        let known = self.modrinth.version_files(&all, HashAlgo::Sha512).await?;
        let found = files.into_iter().filter_map(|file| {
            Some(InstalledMod {
                version: known.get(hashes.get(&file.file_name)?)?.clone(),
                enabled: file.enabled,
                file_name: file.file_name,
            })
        });
        Ok(found.collect())
    }

    /// By the file's name. A file that can't be read has none.
    async fn hashes_of(
        &self,
        folder: &Path,
        files: &[ModInfo],
    ) -> Result<HashMap<String, String>, Error> {
        let mut known = self.hashes.lock().await;
        let old = known.clone();
        let own = folder.to_owned();
        let names: Vec<String> = files.iter().map(|file| file.file_name.clone()).collect();
        let read = blocking(move || {
            let hashed = names.into_iter().filter_map(|name| {
                let path = own.join(&name);
                let hashed = hash(&path, old.get(&path));
                let hashed =
                    hashed.inspect_err(|err| tracing::warn!("{name} can't be read: {err}"));
                Some((name, hashed.ok()?))
            });
            Ok(hashed.collect::<Vec<_>>())
        });
        let read = read.await?;
        known.retain(|path, _| path.parent() != Some(folder));
        known.extend(
            read.iter()
                .map(|(name, one)| (folder.join(name), one.clone())),
        );
        let hashes = read.into_iter().map(|(name, one)| (name, one.sha512));
        Ok(hashes.collect())
    }

    /// The versions of a mod that run in the installation, the newest first.
    pub async fn fitting_versions(
        &self,
        installation: &Installation,
        project: &str,
    ) -> Result<Vec<Version>, Error> {
        let loaders = accepted_loaders(installation);
        if loaders.is_empty() {
            return Err(refused(NO_LOADER.to_owned()));
        }
        let games = [installation.minecraft()];
        let versions = self.modrinth.project_versions(project, loaders, &games);
        let mut versions = versions.await?;
        versions.retain(|version| !version.files.is_empty());
        versions.sort_by(|one, other| other.date_published.cmp(&one.date_published));
        Ok(versions)
    }

    /// What installing this mod takes, by its id or its name in Modrinth's addresses. `version` is the
    /// id of one of its [`ModInstaller::fitting_versions`], for another than the [`newest`].
    pub async fn plan_install(
        &self,
        installation: &Installation,
        project: &str,
        version: Option<&str>,
    ) -> Result<InstallPlan, Error> {
        if accepted_loaders(installation).is_empty() {
            return Err(refused(NO_LOADER.to_owned()));
        }
        let there = self.installed(installation).await?;
        let asked = self.modrinth.project(project).await?;
        let mut plan = InstallPlan {
            installation: installation.clone(),
            title: asked.title.clone(),
            add: Vec::new(),
            already_there: Vec::new(),
            switch_on: Vec::new(),
        };
        let mut seen = HashSet::from([asked.id.clone()]);
        let mut next = VecDeque::new();
        if !plan.has(&asked, &there) {
            let fitting = self.fitting_versions(installation, &asked.id).await?;
            let target = made_for(installation);
            let title = &asked.title;
            let version = match version {
                Some(id) => fitting
                    .iter()
                    .find(|one| one.id == id)
                    .ok_or_else(|| refused(format!("{title} has no version {id} for {target}.")))?,
                None => newest(&fitting)
                    .ok_or_else(|| refused(format!("{title} has no version for {target}.")))?,
            };
            plan.put(title, version, 0, &mut next)?;
        }
        while let Some(wanted) = next.pop_front() {
            let parent = &wanted.needed_by;
            let mut pinned = None;
            let Dependency {
                project_id,
                version_id,
                ..
            } = &wanted.dependency;
            let id = match (project_id, version_id) {
                (Some(id), _) => id.clone(),
                (None, Some(version)) => {
                    pinned = self.version(version).await?;
                    let Some(version) = &pinned else {
                        return Err(gone(parent));
                    };
                    version.project_id.clone()
                }
                (None, None) => {
                    tracing::warn!("{parent} needs a file that isn't on Modrinth");
                    continue;
                }
            };
            if !seen.insert(id.clone()) {
                continue;
            }
            if wanted.depth > DEEPEST {
                return Err(refused(format!(
                    "{} needs too many other mods, one after the other.",
                    plan.title
                )));
            }
            let project = self.modrinth.project(&id).await;
            let project = project.map_err(|err| match err.kind() {
                ErrorKind::Invalid => gone(parent),
                _ => err,
            })?;
            if plan.has(&project, &there) {
                continue;
            }
            if pinned.is_none()
                && let Some(version) = version_id
            {
                pinned = self.version(version).await?;
            }
            let version = match pinned {
                Some(version) => version,
                None => {
                    let fitting = self.fitting_versions(installation, &id).await?;
                    let version = newest(&fitting).cloned();
                    version.ok_or_else(|| {
                        let (title, target) = (&project.title, made_for(installation));
                        refused(format!(
                            "{parent} needs {title}, which has no version for {target}."
                        ))
                    })?
                }
            };
            plan.put(&project.title, &version, wanted.depth, &mut next)?;
        }
        self.check_they_go_together(&plan, &there).await?;
        Ok(plan)
    }

    /// `None` when it was taken off Modrinth.
    async fn version(&self, id: &str) -> Result<Option<Version>, Error> {
        let found = self.modrinth.versions(&[id]).await?;
        Ok(found.into_iter().find(|version| !version.files.is_empty()))
    }

    async fn check_they_go_together(
        &self,
        plan: &InstallPlan,
        there: &[InstalledMod],
    ) -> Result<(), Error> {
        for one in &plan.add {
            let title = &one.title;
            for other in &one.version.dependencies {
                if other.dependency_type != DependencyType::Incompatible {
                    continue;
                }
                if let Some(bad) = there.iter().find(|there| other.means(&there.version)) {
                    let bad = self.modrinth.project(&bad.version.project_id).await?.title;
                    return Err(refused(format!(
                        "{title} doesn't work with {bad}, which this installation has. Remove {bad} \
                         first."
                    )));
                }
                if let Some(bad) = plan.add.iter().find(|new| other.means(&new.version)) {
                    let bad = &bad.title;
                    return Err(refused(format!(
                        "{title} doesn't work with {bad}, and this install needs both."
                    )));
                }
            }
        }
        Ok(())
    }

    /// Does what the plan says: every file is downloaded and checked before the first one goes into the
    /// mods folder, and that folder is as it was when anything fails or the job is cancelled.
    pub fn run_install(
        self: &Arc<Self>,
        plan: InstallPlan,
        options: DownloadOptions,
        handle: &Handle,
    ) -> JobHandle<Installed> {
        let installer = Arc::clone(self);
        spawn_job(handle, |job_ctx| async move {
            installer.install(&plan, options, &job_ctx).await
        })
    }

    async fn install(
        &self,
        plan: &InstallPlan,
        mut options: DownloadOptions,
        job_ctx: &JobContext,
    ) -> Result<Installed, Error> {
        let id = &plan.installation.id;
        if is_running(id) {
            let context = format!("the mods of installation {id}");
            return Err(Error::new(ErrorKind::GameRunning, context));
        }
        let partial = options.paths.cache_partial();
        // Among the partial downloads, whose old ones are deleted, should this one be cut off.
        let folder = blocking(move || {
            let made = fs::create_dir_all(&partial).and_then(|()| TempDir::new_in(&partial));
            made.map_err(|err| Error::io(&partial, err))
        });
        let folder = folder.await?;
        options.stage = Stage::Downloading;
        let places = plan.add.iter().enumerate();
        let files: Vec<PathBuf> = places
            // Two mods may call their files the same.
            .map(|(place, one)| folder.path().join(place.to_string()).join(&one.file_name))
            .collect();
        let items = plan.add.iter().zip(&files).map(|(one, file)| {
            DownloadItem::new(vec![one.url.clone()], file)
                .size(one.size)
                .hash(one.sha512)
                .use_files_cache(true)
        });
        let client = self.modrinth.client();
        let ended = match download(client, items.collect(), &options, job_ctx).await {
            Ok(_) => self.put_in(plan, &files, job_ctx).await,
            Err(err) => Err(plan.name_the_damaged(err)),
        };
        // It deletes the files.
        let _ = blocking(move || folder.close().map_err(|err| Error::io("", err))).await;
        ended
    }

    async fn put_in(
        &self,
        plan: &InstallPlan,
        files: &[PathBuf],
        job_ctx: &JobContext,
    ) -> Result<Installed, Error> {
        let mut done = Installed::default();
        let ended = self.change_folder(plan, files, job_ctx, &mut done).await;
        if ended.is_err() {
            self.take_back(&plan.installation, &done).await;
        }
        ended.map(|()| done)
    }

    async fn change_folder(
        &self,
        plan: &InstallPlan,
        files: &[PathBuf],
        job_ctx: &JobContext,
        done: &mut Installed,
    ) -> Result<(), Error> {
        let stop = || {
            let is_cancelled = job_ctx.cancel.is_cancelled();
            let cancelled = || Error::new(ErrorKind::Cancelled, "the install was cancelled");
            (!is_cancelled).then_some(()).ok_or_else(cancelled)
        };
        for (one, file) in plan.add.iter().zip(files) {
            stop()?;
            match self.mods.add_file(&plan.installation, file, NEW).await? {
                Added::Done(name) => done.added.push(name),
                Added::Ask(Question::Replace { old: files, .. }) => {
                    let title = one.title.clone();
                    done.kept.push(Kept { title, files });
                }
                Added::Ask(question) => return Err(refused(question.sentence())),
            }
        }
        for one in &plan.switch_on {
            stop()?;
            let name = self
                .mods
                .set_enabled(&plan.installation, &one.file_name, true);
            done.switched_on.push(name.await?);
        }
        Ok(())
    }

    async fn take_back(&self, installation: &Installation, done: &Installed) {
        let stays = |file: &str, err: Error| {
            let error = &err as &dyn std::error::Error;
            tracing::warn!(error, "{file} stays as the install left it");
        };
        for file in &done.switched_on {
            if let Err(err) = self.mods.set_enabled(installation, file, false).await {
                stays(file, err);
            }
        }
        for file in &done.added {
            if let Err(err) = self.mods.remove(installation, file).await {
                stays(file, err);
            }
        }
    }
}

impl InstallPlan {
    /// Whether the project is in the mods folder, whichever version of it. Then it is listed here.
    fn has(&mut self, project: &Project, there: &[InstalledMod]) -> bool {
        let mut files = there
            .iter()
            .filter(|one| one.version.project_id == project.id);
        let Some(first) = files.next() else {
            return false;
        };
        let on = std::iter::once(first).chain(files).find(|one| one.enabled);
        let present = |one: &InstalledMod| PresentMod {
            title: project.title.clone(),
            file_name: one.file_name.clone(),
        };
        match on {
            Some(on) => self.already_there.push(present(on)),
            None => self.switch_on.push(present(first)),
        }
        true
    }

    /// Adds a mod, and what it needs to the ones to look at.
    fn put(
        &mut self,
        title: &str,
        version: &Version,
        depth: usize,
        next: &mut VecDeque<Wanted>,
    ) -> Result<(), Error> {
        self.add.push(PlannedMod::new(title, version)?);
        let needed = version.dependencies.iter();
        let needed = needed.filter(|other| other.dependency_type == DependencyType::Required);
        next.extend(needed.map(|dependency| Wanted {
            dependency: dependency.clone(),
            needed_by: title.to_owned(),
            depth: depth + 1,
        }));
        Ok(())
    }

    /// The engine names the address of the file that arrived damaged. The player knows the mod.
    fn name_the_damaged(&self, err: Error) -> Error {
        let text = err.to_string();
        let is_its = |one: &&PlannedMod| text.starts_with(&format!("{}: ", one.url));
        match self.add.iter().find(is_its) {
            Some(one) if err.kind() == ErrorKind::Corrupted => refused(format!(
                "Modrinth sent a damaged file for {}. Nothing was installed. Try again.",
                one.title
            ))
            .with_source(err),
            _ => err,
        }
    }
}

impl PlannedMod {
    fn new(title: &str, version: &Version) -> Result<Self, Error> {
        let unusable = || {
            let id = &version.id;
            Error::new(
                ErrorKind::ServerDown,
                format!("version {id} of {title} has no file to download"),
            )
        };
        let mut files = version.files.iter();
        let file = files.find(|file| file.primary).or(version.files.last());
        let VersionFile {
            url,
            filename,
            size,
            hashes,
            ..
        } = file.ok_or_else(unusable)?;
        let name = safe_file_name(filename, ".jar").ok_or_else(|| {
            let name = filename.replace(char::is_control, "?");
            refused(format!(
                "Modrinth sent a file name Prism Rust won't write: {name}."
            ))
        })?;
        let sha512 = Hash::from_hex(&hashes.sha512).filter(|hash| matches!(hash, Hash::Sha512(_)));
        Ok(Self {
            title: title.to_owned(),
            version: version.clone(),
            file_name: name,
            size: *size,
            url: Url::parse(url).map_err(|err| unusable().with_source(err))?,
            sha512: sha512.ok_or_else(unusable)?,
        })
    }
}

impl Dependency {
    /// Whether this version is what the dependency is about: with a version's id, that one alone.
    fn means(&self, version: &Version) -> bool {
        match (&self.version_id, &self.project_id) {
            (Some(id), _) => *id == version.id,
            (None, Some(id)) => *id == version.project_id,
            (None, None) => false,
        }
    }
}

fn gone(parent: &str) -> Error {
    refused(format!(
        "{parent} needs a mod that isn't on Modrinth anymore."
    ))
}

fn hash(path: &Path, old: Option<&Hashed>) -> io::Result<Hashed> {
    let about = fs::metadata(path)?;
    let (size, changed) = (about.len(), about.modified().ok());
    if let Some(old) = old.filter(|old| (old.size, old.changed) == (size, changed)) {
        return Ok(old.clone());
    }
    let mut file = File::open(path)?;
    let mut hasher = Sha512::new();
    let mut buffer = vec![0; 256 * 1024];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => hasher.update(&buffer[..read]),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
    Ok(Hashed {
        size,
        changed,
        sha512: Hash::Sha512(hasher.finalize().into()).to_string(),
    })
}

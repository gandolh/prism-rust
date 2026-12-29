//! Modrinth's modpacks: reading an `.mrpack` file, which anybody can have made, and making a new
//! installation of one. The installation is built beside the others under a name that hides it, and gets
//! its own name when it is whole.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;
use tempfile::TempDir;
use tokio::runtime::Handle;
use zip::ZipArchive;
use zip::result::ZipError;

use super::api::{Hashes, Modrinth, Version, VersionFile};
use super::install::newest;
use crate::error::{Error, ErrorKind};
use crate::fs::{remove_retry, rename_retry};
use crate::installation::{Entry, Installation, InstallationStore};
use crate::loader::{LoaderKind, LoaderSupport, Side};
use crate::meta::cache::blocking;
use crate::meta::manifest::{
    ManifestEntry, VersionManifest, VersionSupport, VersionType, is_storable,
};
use crate::modplatform::is_device_name;
use crate::net::Url;
use crate::net::download::{DownloadItem, DownloadOptions, Hash, download};
use crate::paths::DataPaths;
use crate::task::{JobContext, JobHandle, Stage, spawn_job};

const INDEX: &str = "modrinth.index.json";
const LONGEST_INDEX: u64 = 64 * 1024 * 1024;
/// The files that come inside the pack, for a player's game. What the second holds goes on top of the
/// first.
const OVERRIDES: [&str; 2] = ["overrides/", "client-overrides/"];
/// The same for a server.
const SERVER_OVERRIDES: [&str; 2] = ["overrides/", "server-overrides/"];
/// All of them together, unpacked. A small file can say it holds far more.
const MOST_COPIED: u64 = 8 * 1024 * 1024 * 1024;
/// Where the packs on Modrinth may have their files.
const USUAL_HOSTS: [&str; 4] = [
    "cdn.modrinth.com",
    "github.com",
    "raw.githubusercontent.com",
    "gitlab.com",
];
/// Modrinth's names of the loaders, for its lists and for a pack's own.
const LOADERS: [(LoaderKind, &str, &str); 4] = [
    (LoaderKind::Fabric, "fabric", "fabric-loader"),
    (LoaderKind::Quilt, "quilt", "quilt-loader"),
    (LoaderKind::Forge, "forge", "forge"),
    (LoaderKind::NeoForge, "neoforge", "neoforge"),
];
/// How the folder of an unfinished installation starts. The dot hides it from the list.
const UNFINISHED: &str = ".pack-";
const UNREADABLE: &str = "This file isn't a Modrinth modpack Prism Rust can read.";

/// Which loaders this build installs: [`crate::loader::support`].
pub type Support = fn(LoaderKind, Side, &ManifestEntry) -> LoaderSupport;

/// What a pack says it is made of, as far as a player's game goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackIndex {
    pub name: String,
    pub minecraft: String,
    pub loader: Option<(LoaderKind, String)>,
    /// Without those for a server alone.
    pub files: Vec<PackFile>,
}

/// A file the pack names and doesn't hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackFile {
    /// Inside the game folder, with `/` between its parts. It leads nowhere else on any system.
    pub path: String,
    /// Tried in order.
    pub urls: Vec<Url>,
    pub size: u64,
    pub sha512: Hash,
    /// It is the player's to choose.
    pub optional: bool,
}

/// What installing a pack takes. Making it downloads nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackPlan {
    pub name: String,
    pub minecraft: String,
    pub loader: Option<(LoaderKind, String)>,
    pub files: Vec<PackFile>,
    pub optional: Vec<PackFile>,
}

/// A pack that was read and can be installed. A downloaded one is deleted with the last copy of this.
#[derive(Debug, Clone)]
pub struct Pack {
    pub plan: PackPlan,
    file: PathBuf,
    _downloaded: Option<Arc<TempDir>>,
}

impl PartialEq for Pack {
    fn eq(&self, other: &Self) -> bool {
        self.plan == other.plan && self.file == other.file
    }
}

/// What the player said before the install.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choices {
    /// The paths of the optional files to have.
    pub optional: Vec<String>,
    /// The hosts that aren't Modrinth's usual ones and may be asked.
    pub hosts: Vec<String>,
}

/// Finds a pack's versions, reads a pack and installs it.
pub struct PackInstaller {
    modrinth: Arc<Modrinth>,
    store: Arc<InstallationStore>,
    paths: DataPaths,
    support: Support,
}

/// `modrinth.index.json`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Index {
    format_version: u32,
    game: String,
    name: String,
    files: Vec<IndexFile>,
    dependencies: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IndexFile {
    path: String,
    hashes: Hashes,
    #[serde(rename = "env")]
    sides: Option<Sides>,
    downloads: Vec<String>,
    file_size: u64,
}

/// `required`, `optional` or `unsupported`.
#[derive(Deserialize)]
struct Sides {
    client: Option<String>,
    server: Option<String>,
}

/// A file or a folder the pack holds, for the game folder.
pub(crate) struct Override {
    /// Its place in the archive.
    entry: usize,
    /// Its place in [`OVERRIDES`], or in [`SERVER_OVERRIDES`].
    layer: usize,
    pub(crate) path: String,
    is_folder: bool,
    /// Unpacked, as the archive says.
    size: u64,
}

impl Override {
    /// In the folder of this side alone.
    pub(crate) fn is_for_one_side(&self) -> bool {
        self.layer == 1
    }
}

fn refused(words: impl Into<String>) -> Error {
    Error::new(ErrorKind::Unsupported, words)
}

fn unreadable() -> Error {
    refused(UNREADABLE)
}

fn cancelled() -> Error {
    Error::new(ErrorKind::Cancelled, "the install was cancelled")
}

fn outside(path: &str) -> Error {
    let path = path.replace(char::is_control, "?");
    refused(format!(
        "This modpack tries to write outside its folder ({path}). Nothing was installed."
    ))
}

fn unknown_part(key: &str) -> Error {
    let key = key.replace(char::is_control, "?");
    refused(format!(
        "This modpack needs something called \"{key}\", which Prism Rust doesn't know."
    ))
}

/// Whether a file with this path is in the game folder on every system, under the name it says.
fn stays_inside(path: &str) -> bool {
    let is_name = |part: &str| {
        !matches!(part, "" | "." | "..") && !part.ends_with(['.', ' ']) && !is_device_name(part)
    };
    !path.contains(['\\', ':']) && !path.contains(char::is_control) && path.split('/').all(is_name)
}

pub(crate) fn place_in(folder: &Path, path: &str) -> Result<PathBuf, Error> {
    let place = folder.join(path);
    let is_inside = stays_inside(path) && place.starts_with(folder);
    is_inside.then_some(place).ok_or_else(|| outside(path))
}

fn open_archive(file: &Path) -> Result<ZipArchive<File>, Error> {
    let opened = File::open(file).map_err(|err| Error::io(file, err))?;
    ZipArchive::new(opened).map_err(|err| not_a_pack(file, err))
}

fn not_a_pack(file: &Path, err: ZipError) -> Error {
    match err {
        ZipError::Io(err) if err.raw_os_error().is_some() => Error::io(file, err),
        err => unreadable().with_source(err),
    }
}

/// Reads an `.mrpack` file and checks all it says: the format, the loader, and where each file would go.
/// Blocks.
pub fn read_index(file: &Path) -> Result<PackIndex, Error> {
    read_index_for(file, Side::Client)
}

/// The same with the files for this side, and what is optional there.
pub(crate) fn read_index_for(file: &Path, side: Side) -> Result<PackIndex, Error> {
    let mut archive = open_archive(file)?;
    let mut text = Vec::new();
    let entry = archive
        .by_name(INDEX)
        .map_err(|err| not_a_pack(file, err))?;
    let read = entry.take(LONGEST_INDEX).read_to_end(&mut text);
    read.map_err(|err| not_a_pack(file, ZipError::Io(err)))?;
    let index: Index =
        serde_json::from_slice(&text).map_err(|err| unreadable().with_source(err))?;
    let index = checked(index, side)?;
    overrides(&mut archive, file, side)?;
    Ok(index)
}

fn checked(index: Index, side: Side) -> Result<PackIndex, Error> {
    let name = index.name.split_whitespace().collect::<Vec<_>>().join(" ");
    if index.format_version != 1 || index.game != "minecraft" || name.is_empty() {
        return Err(unreadable());
    }
    let mut minecraft = None;
    let mut loader: Option<(LoaderKind, &str, String)> = None;
    for (key, version) in index.dependencies {
        if key == "minecraft" {
            minecraft = Some(version);
            continue;
        }
        let known = LOADERS.iter().find(|(_, _, own)| *own == key);
        let (kind, _, own) = known.ok_or_else(|| unknown_part(&key))?;
        if let Some((_, first, _)) = loader {
            return Err(refused(format!(
                "This modpack asks for two mod loaders, {first} and {own}. An installation has one."
            )));
        }
        loader = Some((*kind, own, version));
    }
    let minecraft = minecraft.ok_or_else(unreadable)?;
    let loader = loader.map(|(kind, _, version)| {
        let own = version.strip_prefix(&format!("{minecraft}-"));
        (kind, own.map(str::to_owned).unwrap_or(version))
    });
    // It becomes part of a path when the loader is installed.
    if loader
        .as_ref()
        .is_some_and(|(_, version)| !is_storable(version))
    {
        return Err(unreadable());
    }
    let mut files = Vec::new();
    for file in index.files {
        if !stays_inside(&file.path) {
            return Err(outside(&file.path));
        }
        let own = file.sides.and_then(|sides| match side {
            Side::Client => sides.client,
            Side::Server => sides.server,
        });
        if own.as_deref() == Some("unsupported") {
            continue;
        }
        let sha512 = Hash::from_hex(&file.hashes.sha512);
        let sha512 = sha512.filter(|hash| matches!(hash, Hash::Sha512(_)));
        let urls = file.downloads.iter().map(|url| on_the_web(url));
        let urls: Option<Vec<Url>> = urls.collect();
        let urls = urls.filter(|urls| !urls.is_empty());
        files.push(PackFile {
            path: file.path,
            urls: urls.ok_or_else(unreadable)?,
            size: file.file_size,
            sha512: sha512.ok_or_else(unreadable)?,
            optional: own.as_deref() == Some("optional"),
        });
    }
    Ok(PackIndex {
        name,
        minecraft,
        loader,
        files,
    })
}

fn on_the_web(url: &str) -> Option<Url> {
    let url = Url::parse(url).ok()?;
    let is_there = matches!(url.scheme(), "https" | "http") && url.host_str().is_some();
    is_there.then_some(url)
}

/// What the pack holds for the game folder of this side. Links are left out.
fn overrides(
    archive: &mut ZipArchive<File>,
    file: &Path,
    side: Side,
) -> Result<Vec<Override>, Error> {
    let layers = match side {
        Side::Client => OVERRIDES,
        Side::Server => SERVER_OVERRIDES,
    };
    let mut found = Vec::new();
    let mut size: u64 = 0;
    for place in 0..archive.len() {
        let entry = archive
            .by_index_raw(place)
            .map_err(|err| not_a_pack(file, err))?;
        let name = entry
            .name()
            .map_err(|err| not_a_pack(file, err))?
            .into_owned();
        // One that was packed with the other slash is meant for the game folder too.
        let slashed = name.replace('\\', "/");
        let layer = layers.iter().position(|layer| slashed.starts_with(layer));
        let Some(layer) = layer.filter(|_| !entry.is_symlink()) else {
            continue;
        };
        let whole = name.strip_suffix('/').unwrap_or(&name);
        if !stays_inside(whole) || entry.enclosed_name().is_none() {
            return Err(outside(&name));
        }
        let Some(path) = whole.get(layers[layer].len()..) else {
            // The folder of the overrides itself.
            continue;
        };
        size = size.saturating_add(entry.size());
        if size > MOST_COPIED {
            return Err(refused(
                "This modpack holds more than 8 GB of files. Nothing was installed.",
            ));
        }
        found.push(Override {
            entry: place,
            layer,
            path: path.to_owned(),
            is_folder: entry.is_dir(),
            size: entry.size(),
        });
    }
    found.sort_by_key(|one| one.layer);
    Ok(found)
}

/// Whether this build makes an installation of these, and what that takes.
pub fn plan(
    index: PackIndex,
    manifest: &VersionManifest,
    support: Support,
) -> Result<PackPlan, Error> {
    let game = playable(manifest, &index.minecraft)?;
    if let Some((kind, _)) = index.loader {
        installs(kind, game, support)?;
    }
    let (optional, files) = index.files.into_iter().partition(|file| file.optional);
    Ok(PackPlan {
        name: index.name,
        minecraft: index.minecraft,
        loader: index.loader,
        files,
        optional,
    })
}

pub(crate) fn playable<'a>(
    manifest: &'a VersionManifest,
    game: &str,
) -> Result<&'a ManifestEntry, Error> {
    let entry = manifest.versions.iter().find(|entry| entry.id == game);
    let entry = entry.filter(|entry| entry.support() == VersionSupport::Playable);
    entry.ok_or_else(|| {
        let game = game.replace(char::is_control, "?");
        refused(format!(
            "This modpack is for Minecraft {game}, which Prism Rust doesn't support."
        ))
    })
}

fn installs(kind: LoaderKind, game: &ManifestEntry, support: Support) -> Result<(), Error> {
    match support(kind, Side::Client, game) {
        LoaderSupport::Yes => Ok(()),
        LoaderSupport::NotYet => Err(refused(format!(
            "This modpack needs {} for Minecraft {}, which this version of Prism Rust can't install yet.",
            kind.name(),
            game.id
        ))),
    }
}

/// What Modrinth says of a pack's version, checked before its file is downloaded. It can name several
/// versions of the game and several loaders, and one pair that works is enough: the file has the exact
/// ones.
fn check_version(
    version: &Version,
    manifest: &VersionManifest,
    support: Support,
) -> Result<(), Error> {
    let mut refusal = Ok(());
    for game in &version.game_versions {
        let game = match playable(manifest, game) {
            Ok(game) => game,
            Err(err) => {
                refusal = refusal.and(Err(err));
                continue;
            }
        };
        if version.loaders.is_empty() {
            return Ok(());
        }
        for name in &version.loaders {
            let known = LOADERS.iter().find(|(_, own, _)| own == name);
            let checked = match known {
                Some((kind, _, _)) => installs(*kind, game, support),
                None => Err(unknown_part(name)),
            };
            match checked {
                Ok(()) => return Ok(()),
                Err(err) => refusal = Err(err),
            }
        }
    }
    refusal
}

impl PackPlan {
    /// Every host that isn't a usual one, of the files that have to be there and of these optional ones.
    pub fn foreign_hosts(&self, optional: &[String]) -> Vec<String> {
        let chosen = self.optional.iter();
        let chosen = chosen.filter(|file| optional.contains(&file.path));
        let urls = self.files.iter().chain(chosen).flat_map(|file| &file.urls);
        let hosts: BTreeSet<&str> = urls
            .filter_map(Url::host_str)
            .filter(|host| !USUAL_HOSTS.contains(host))
            .collect();
        hosts.into_iter().map(str::to_owned).collect()
    }

    /// The one copy of these words, for the app and the dev CLI.
    pub fn hosts_question(hosts: &[String]) -> String {
        let hosts = match hosts {
            [others @ .., last] if !others.is_empty() => {
                format!("{} and {last}", others.join(", "))
            }
            _ => hosts.concat(),
        };
        format!(
            "This modpack wants to download files from {hosts}, which aren't Modrinth's usual places. \
             Download them anyway?"
        )
    }

    pub(crate) fn wanted(&self, choices: &Choices) -> Result<Vec<PackFile>, Error> {
        let mut wanted = self.files.clone();
        for path in &choices.optional {
            let file = self.optional.iter().find(|file| file.path == *path);
            wanted.push(file.cloned().ok_or_else(|| {
                let words = format!("This modpack has no optional file {path}.");
                Error::new(ErrorKind::Invalid, words)
            })?);
        }
        let mut hosts = self.foreign_hosts(&choices.optional);
        hosts.retain(|host| !choices.hosts.contains(host));
        if hosts.is_empty() {
            Ok(wanted)
        } else {
            Err(refused(Self::hosts_question(&hosts)))
        }
    }

    /// The engine names the address of the file that arrived damaged. The player knows the pack.
    pub(crate) fn name_the_damaged(&self, err: Error) -> Error {
        let text = err.to_string();
        let is_its = |file: &&PackFile| {
            let mut urls = file.urls.iter();
            urls.any(|url| text.starts_with(&format!("{url}: ")))
        };
        match self.files.iter().chain(&self.optional).find(is_its) {
            Some(file) if err.kind() == ErrorKind::Corrupted => refused(format!(
                "A file in this modpack didn't match its checksum ({}). Nothing was installed. Try again.",
                file.path
            ))
            .with_source(err),
            _ => err,
        }
    }
}

impl PackInstaller {
    pub fn new(
        modrinth: Arc<Modrinth>,
        store: Arc<InstallationStore>,
        paths: &DataPaths,
        support: Support,
    ) -> Self {
        Self {
            modrinth,
            store,
            paths: paths.clone(),
            support,
        }
    }

    pub fn modrinth(&self) -> &Modrinth {
        &self.modrinth
    }

    async fn manifest(&self) -> Result<VersionManifest, Error> {
        VersionManifest::load(self.modrinth.client(), &self.paths).await
    }

    /// A pack's versions for this version of the game, or for every release this build plays: the one to
    /// recommend, then the newest first.
    pub async fn versions(&self, project: &str, game: Option<&str>) -> Result<Vec<Version>, Error> {
        let manifest;
        let games: Vec<&str> = match game {
            Some(game) => vec![game],
            // Modrinth takes an empty list for "none of them".
            None => {
                manifest = self.manifest().await?;
                let playable = manifest.versions.iter().filter(|entry| {
                    entry.kind == VersionType::Release
                        && entry.support() == VersionSupport::Playable
                });
                playable.map(|entry| &*entry.id).collect()
            }
        };
        let loaders = LOADERS.map(|(_, name, _)| name);
        let versions = self.modrinth.project_versions(project, &loaders, &games);
        let mut versions = versions.await?;
        versions.retain(|version| !version.files.is_empty());
        versions.sort_by(|one, other| other.date_published.cmp(&one.date_published));
        let first = newest(&versions).map(|newest| newest.id.clone());
        versions.sort_by_key(|version| Some(&version.id) != first.as_ref());
        Ok(versions)
    }

    /// Downloads the file of a pack's version and reads it.
    pub fn fetch(
        self: &Arc<Self>,
        version: Version,
        options: DownloadOptions,
        handle: &Handle,
    ) -> JobHandle<Pack> {
        let installer = Arc::clone(self);
        spawn_job(handle, |job_ctx| async move {
            installer.download_pack(&version, options, &job_ctx).await
        })
    }

    async fn download_pack(
        &self,
        version: &Version,
        mut options: DownloadOptions,
        job_ctx: &JobContext,
    ) -> Result<Pack, Error> {
        let manifest = self.manifest().await?;
        check_version(version, &manifest, self.support)?;
        let mut files = version.files.iter();
        let file = files.find(|file| file.primary).or(version.files.last());
        let is_pack = |file: &&VersionFile| file.filename.to_ascii_lowercase().ends_with(".mrpack");
        let file = file.filter(is_pack).ok_or_else(unreadable)?;
        let sha512 = Hash::from_hex(&file.hashes.sha512);
        let sha512 = sha512.filter(|hash| matches!(hash, Hash::Sha512(_)));
        let url = Url::parse(&file.url).map_err(|err| unreadable().with_source(err))?;
        let partial = self.paths.cache_partial();
        // Among the partial downloads, whose old ones are deleted, should this one be cut off.
        let folder = blocking(move || {
            let made = fs::create_dir_all(&partial).and_then(|()| TempDir::new_in(&partial));
            made.map_err(|err| Error::io(&partial, err))
        });
        let folder = folder.await?;
        // Modrinth's own name for it can hold what a file's name can't.
        let place = folder.path().join("pack.mrpack");
        let item = DownloadItem::new(vec![url], &place)
            .size(file.size)
            .hash(sha512.ok_or_else(unreadable)?)
            .use_files_cache(true);
        options.stage = Stage::Downloading;
        let downloaded = download(self.modrinth.client(), vec![item], &options, job_ctx).await;
        downloaded.map_err(|err| match err.kind() {
            ErrorKind::Corrupted => {
                let words = "Modrinth sent a damaged modpack. Nothing was installed. Try again.";
                refused(words).with_source(err)
            }
            _ => err,
        })?;
        self.read(place, Some(Arc::new(folder))).await
    }

    /// Reads a pack from a file of the player's.
    pub async fn open(&self, file: PathBuf) -> Result<Pack, Error> {
        self.read(file, None).await
    }

    async fn read(&self, file: PathBuf, downloaded: Option<Arc<TempDir>>) -> Result<Pack, Error> {
        let own = file.clone();
        let index = blocking(move || read_index(&own)).await?;
        let manifest = self.manifest().await?;
        Ok(Pack {
            plan: plan(index, &manifest, self.support)?,
            file,
            _downloaded: downloaded,
        })
    }

    /// Makes an installation of the pack, or leaves nothing behind. While the pack's own files are
    /// copied, the job is at [`Stage::Preparing`] and counts them.
    pub fn install(
        self: &Arc<Self>,
        pack: Pack,
        choices: Choices,
        options: DownloadOptions,
        handle: &Handle,
    ) -> JobHandle<Installation> {
        let installer = Arc::clone(self);
        spawn_job(handle, |job_ctx| async move {
            installer.make(&pack, &choices, options, &job_ctx).await
        })
    }

    async fn make(
        &self,
        pack: &Pack,
        choices: &Choices,
        options: DownloadOptions,
        job_ctx: &JobContext,
    ) -> Result<Installation, Error> {
        let wanted = pack.plan.wanted(choices)?;
        let folder = self.paths.installations();
        let staging = blocking(move || {
            let made = fs::create_dir_all(&folder).and_then(|()| {
                let mut named = tempfile::Builder::new();
                named.prefix(UNFINISHED).tempdir_in(&folder)
            });
            made.map_err(|err| Error::io(&folder, err))
        });
        let staging = staging.await?;
        let made = self
            .fill(staging.path(), pack, &wanted, options, job_ctx)
            .await;
        let left = staging.keep();
        if let Err(err) = blocking(move || remove_retry(&left)).await {
            let error = &err as &dyn std::error::Error;
            tracing::warn!(
                error,
                "an unfinished installation stays until the next start"
            );
        }
        made
    }

    async fn fill(
        &self,
        staging: &Path,
        pack: &Pack,
        wanted: &[PackFile],
        mut options: DownloadOptions,
        job_ctx: &JobContext,
    ) -> Result<Installation, Error> {
        let plan = &pack.plan;
        let game = staging.join("game");
        let items = wanted.iter().map(|file| {
            let item = DownloadItem::new(file.urls.clone(), place_in(&game, &file.path)?)
                .size(file.size)
                .hash(file.sha512)
                .use_files_cache(is_never_changed(&file.path));
            Ok(item)
        });
        let items = items.collect::<Result<Vec<_>, Error>>()?;
        options.stage = Stage::Downloading;
        let downloaded = download(self.modrinth.client(), items, &options, job_ctx).await;
        downloaded.map_err(|err| plan.name_the_damaged(err))?;

        let (file, folder, ctx) = (pack.file.clone(), game.clone(), job_ctx.clone());
        blocking(move || copy_overrides(&file, &folder, Side::Client, |_| true, &ctx)).await?;

        let name = self.free_name(&plan.name).await?;
        let staged = InstallationStore::new(&DataPaths {
            root: staging.to_owned(),
            ..self.paths.clone()
        });
        let loader = plan.loader.as_ref();
        let loader = loader.map(|(kind, version)| (*kind, &**version));
        let new = loop {
            let new = staged.create_with_loader(&name, &plan.minecraft, loader, None);
            let new = new.await?;
            if !self.store.folder(&new.id).exists() {
                break new;
            }
        };
        let own_game = staged.game_folder(&new.id);
        let (from, to) = (staged.folder(&new.id), self.store.folder(&new.id));
        let cancel = job_ctx.cancel.clone();
        blocking(move || {
            rename_retry(&game, &own_game)?;
            if cancel.is_cancelled() {
                return Err(cancelled());
            }
            rename_retry(&from, &to)
        })
        .await?;
        Ok(new)
    }

    /// The pack's name, with a number after it when an installation has it already.
    async fn free_name(&self, name: &str) -> Result<String, Error> {
        let entries = self.store.list().await?;
        let is_taken = |name: &str| {
            entries
                .iter()
                .any(|entry| matches!(entry, Entry::Ready(one) if one.name == name))
        };
        let mut free = name.to_owned();
        let mut number = 2;
        while is_taken(&free) {
            free = format!("{name} ({number})");
            number += 1;
        }
        Ok(free)
    }
}

/// Whether the game only reads the file. In the files cache it can be the same file as another
/// installation's, so nothing that the game writes to goes there.
pub(crate) fn is_never_changed(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    [".jar", ".jar.disabled", ".zip"]
        .iter()
        .any(|ending| path.ends_with(ending))
}

/// Unpacks what the pack holds for this side into the game folder, on top of what was downloaded, and
/// says what that was: all that `wants` says yes to. Every path and size is checked again here: the file
/// may have changed since it was read.
pub(crate) fn copy_overrides(
    file: &Path,
    game: &Path,
    side: Side,
    wants: impl Fn(&str) -> bool,
    job_ctx: &JobContext,
) -> Result<Vec<Override>, Error> {
    fs::create_dir_all(game).map_err(|err| Error::io(game, err))?;
    let mut archive = open_archive(file)?;
    let mut all = overrides(&mut archive, file, side)?;
    all.retain(|one| wants(&one.path));
    let size = all.iter().map(|one| one.size).sum();
    job_ctx.start_stage(Stage::Preparing, all.len() as u64, size);
    let mut buffer = vec![0; 256 * 1024];
    for one in &all {
        let place = place_in(game, &one.path)?;
        let fail = |err| Error::io(&place, err);
        if one.is_folder {
            fs::create_dir_all(&place).map_err(fail)?;
        } else {
            if let Some(parent) = place.parent() {
                fs::create_dir_all(parent).map_err(|err| Error::io(parent, err))?;
            }
            // Written into, a downloaded file would change in the files cache as well.
            match fs::remove_file(&place) {
                Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(fail(err)),
                _ => {}
            }
            let mut new = File::create_new(&place).map_err(fail)?;
            let entry = archive
                .by_index(one.entry)
                .map_err(|err| not_a_pack(file, err))?;
            // No more than it says, or the limit on their sizes would be none.
            let mut entry = entry.take(one.size + 1);
            let mut written = 0;
            loop {
                if job_ctx.cancel.is_cancelled() {
                    return Err(cancelled());
                }
                let read = match entry.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(read) => read,
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                    Err(err) => return Err(not_a_pack(file, ZipError::Io(err))),
                };
                new.write_all(&buffer[..read]).map_err(fail)?;
                written += read as u64;
                job_ctx
                    .progress
                    .send_modify(|progress| progress.bytes_done += read as u64);
            }
            if written != one.size {
                return Err(unreadable());
            }
        }
        job_ctx
            .progress
            .send_modify(|progress| progress.files_done += 1);
    }
    Ok(all)
}

/// The unfinished installations an earlier start left when it was cut off. Reads names only, so it is
/// for the start of the program, before anything can begin an install: a folder made after this was
/// read belongs to an install that runs, and isn't in the answer.
pub fn unfinished(paths: &DataPaths) -> Vec<PathBuf> {
    let Ok(folders) = fs::read_dir(paths.installations()) else {
        return Vec::new();
    };
    let named = folders.flatten().filter(|folder| {
        let name = folder.file_name();
        name.to_string_lossy().starts_with(UNFINISHED)
    });
    named.map(|folder| folder.path()).collect()
}

/// Deletes the folders that [`unfinished`] named. Blocks.
pub fn delete_listed(folders: &[PathBuf]) {
    for folder in folders {
        match remove_retry(folder) {
            Ok(()) => tracing::info!("deleted an unfinished installation"),
            Err(err) => {
                let error = &err as &dyn std::error::Error;
                tracing::warn!(error, "an unfinished installation stays");
            }
        }
    }
}

/// Deletes the unfinished installations of an earlier start that was cut off. For the start of the
/// program, before any install, by whoever holds the data folder's lock. Blocks.
pub fn delete_unfinished(paths: &DataPaths) {
    delete_listed(&unfinished(paths));
}

#[cfg(test)]
mod tests;

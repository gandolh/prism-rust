//! An installer jar: where it is, what it says, and the libraries it lists or brings along.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use reqwest::{Method, StatusCode};
use serde::Deserialize;
use serde_json::Value;
use sha1::{Digest, Sha1};
use tempfile::NamedTempFile;
use zip::ZipArchive;
use zip::result::ZipError;

use super::legacy::{self, Legacy};
use super::versions::Artifact;
use super::{Maker, or_cancelled, spec0};
use crate::endpoints::Endpoints;
use crate::error::{Error, ErrorKind};
use crate::install::libraries::{self, LibraryFile, from_name};
use crate::loader::Side;
use crate::meta::cache::blocking;
use crate::meta::rules::RuleContext;
use crate::meta::version::{Library, Version};
use crate::net::Url;
use crate::net::client::{Client, kind_of};
use crate::net::download::{DownloadItem, DownloadOptions, Hash, Verify, download};
use crate::paths::DataPaths;
use crate::task::JobContext;

/// The entry that says how to install.
pub(super) const PROFILE: &str = "install_profile.json";

/// An installer on disk that was read.
#[derive(Debug)]
pub(crate) struct Installer {
    pub(crate) maker: Maker,
    pub(crate) file: PathBuf,
    pub(crate) sha1: Hash,
    pub(crate) profile: InstallProfile,
    /// The loader's version file, to merge onto the game's.
    pub(crate) version: Version,
    /// That file as it came.
    pub(crate) version_text: Vec<u8>,
}

/// `install_profile.json`, as `spec: 0` and `spec: 1` have it. What only the installer's own window
/// shows is left out.
#[derive(Debug, Deserialize)]
pub(crate) struct InstallProfile {
    /// The version of the game.
    pub(crate) minecraft: String,
    /// Where in the jar the loader's version file is.
    pub(super) json: String,
    /// What the processors need. The game needs some of them too, and its version file may not list
    /// those.
    pub(crate) libraries: Vec<Library>,
    pub(crate) data: BTreeMap<String, Sided>,
    pub(super) processors: Vec<Processor>,
    /// What an installer of the oldest kind has in place of these.
    #[serde(skip)]
    pub(super) legacy: Option<Arc<Legacy>>,
}

/// A value for a player's game, and one for a server.
#[derive(Debug, Deserialize)]
pub(crate) struct Sided {
    client: String,
    server: String,
}

/// A Java program to run.
#[derive(Debug, Deserialize)]
pub(crate) struct Processor {
    /// Both, when there are none.
    sides: Option<Vec<String>>,
    pub(crate) jar: String,
    pub(crate) classpath: Vec<String>,
    pub(crate) args: Vec<String>,
    /// From a file it makes to that file's SHA-1.
    #[serde(default)]
    pub(crate) outputs: BTreeMap<String, String>,
}

impl Sided {
    pub(crate) fn on(&self, side: Side) -> &str {
        match side {
            Side::Client => &self.client,
            Side::Server => &self.server,
        }
    }
}

/// The installers' word for a side.
pub(crate) fn side_name(side: Side) -> &'static str {
    match side {
        Side::Client => "client",
        Side::Server => "server",
    }
}

impl InstallProfile {
    /// The ones to run, in their order.
    pub(crate) fn processors(&self, side: Side) -> Vec<&Processor> {
        let runs = |processor: &&Processor| {
            let sides = processor.sides.as_ref();
            sides.is_none_or(|sides| sides.iter().any(|name| name == side_name(side)))
        };
        self.processors.iter().filter(runs).collect()
    }
}

/// Where an installer is kept, in the libraries folder at its place in the Maven repository, and
/// where it comes from. It stays there: a repair reads it again, and so does a server's install.
pub(super) struct Place {
    maker: Maker,
    url: Url,
    file: PathBuf,
}

pub(super) fn place(
    maker: Maker,
    (artifact, version): &Artifact,
    paths: &DataPaths,
) -> Result<Place, Error> {
    let endpoints = Endpoints::live()?;
    let (group, repository) = match maker {
        Maker::Forge => ("net.minecraftforge", Some(endpoints.forge_maven)),
        Maker::NeoForge => (
            "net.neoforged",
            endpoints.neoforge_maven.join("releases/").ok(),
        ),
    };
    let mut library = library_named(&format!("{group}:{artifact}:{version}:installer"));
    library.url = repository;
    let listed = from_name(&library, None)?;
    let no_url = || Error::new(ErrorKind::Other, listed.path.clone());
    Ok(Place {
        maker,
        url: listed.url.clone().ok_or_else(no_url)?,
        file: inside(&paths.libraries(), &listed.path),
    })
}

impl Place {
    /// The installer, downloaded when it is missing or damaged. `None` when the server has none.
    pub(super) async fn fetch(
        &self,
        client: &Client,
        options: &DownloadOptions,
        job_ctx: &JobContext,
    ) -> Result<Option<Installer>, Error> {
        let known = match options.verify {
            Verify::Quick => self.saved_sha1().await?,
            Verify::Full => None,
        };
        let sha1 = match known {
            Some(sha1) => sha1,
            None => match or_cancelled(job_ctx, self.fetch_sha1(client)).await? {
                Some(sha1) => sha1,
                None => return Ok(None),
            },
        };
        let item = DownloadItem::new(vec![self.url.clone()], &self.file).hash(sha1);
        download(client, vec![item], options, job_ctx).await?;
        self.read(sha1).await.map(Some)
    }

    /// The installer as it is on disk, if it is.
    pub(super) async fn read_saved(&self) -> Result<Option<Installer>, Error> {
        match self.saved_sha1().await? {
            Some(sha1) if self.file.is_file() => self.read(sha1).await.map(Some),
            _ => Ok(None),
        }
    }

    /// Beside the jar, as the repository has it, so that a later start knows it with no network.
    fn sha1_file(&self) -> PathBuf {
        let mut name = self.file.clone().into_os_string();
        name.push(".sha1");
        name.into()
    }

    async fn saved_sha1(&self) -> Result<Option<Hash>, Error> {
        let file = self.sha1_file();
        blocking(move || match std::fs::read_to_string(&file) {
            Ok(text) => Ok(sha1_in(&text)),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(Error::io(&file, err)),
        })
        .await
    }

    async fn fetch_sha1(&self, client: &Client) -> Result<Option<Hash>, Error> {
        let mut url = self.url.clone();
        url.set_path(&format!("{}.sha1", url.path()));
        let answer = client.send(client.request(Method::GET, &url)?).await?;
        let status = answer.status();
        if status == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !status.is_success() {
            let answered = format!("{url} answered {status}");
            return Err(Error::new(ErrorKind::ServerDown, answered));
        }
        let text = answer
            .text()
            .await
            .map_err(|err| Error::new(kind_of(&err), url.as_str()).with_source(err))?;
        let sha1 = sha1_in(&text).ok_or_else(|| Error::new(ErrorKind::Corrupted, url.as_str()))?;
        let file = self.sha1_file();
        blocking(move || {
            make_parent(&file)?;
            std::fs::write(&file, sha1.to_string()).map_err(|err| Error::io(&file, err))
        })
        .await?;
        Ok(Some(sha1))
    }

    async fn read(&self, sha1: Hash) -> Result<Installer, Error> {
        let (maker, file) = (self.maker, self.file.clone());
        blocking(move || read(maker, file, sha1)).await
    }
}

/// Reads both lists. Blocks.
pub(super) fn read(maker: Maker, file: PathBuf, sha1: Hash) -> Result<Installer, Error> {
    let mut jar = open(&file)?;
    let profile = parse_profile(maker, &entry(&mut jar, &file, PROFILE)?)?;
    let version_text = match &profile.legacy {
        Some(legacy) => legacy.version_text.clone(),
        None => entry(&mut jar, &file, &profile.json)?,
    };
    let version = serde_json::from_slice(&version_text)
        .map_err(|err| Error::new(ErrorKind::Corrupted, profile.json.clone()).with_source(err))?;
    Ok(Installer {
        maker,
        sha1,
        profile,
        version,
        version_text,
        file,
    })
}

/// The keys say which kind of installer it is, and never the version: Forge for 1.12.2 has two kinds.
pub(super) fn parse_profile(maker: Maker, bytes: &[u8]) -> Result<InstallProfile, Error> {
    let damaged = |err| Error::new(ErrorKind::Corrupted, PROFILE).with_source(err);
    let profile: Value = serde_json::from_slice(bytes).map_err(damaged)?;
    let parsed = match profile["spec"].as_u64() {
        Some(0) => spec0::parse(profile),
        Some(1) => InstallProfile::deserialize(profile),
        None if legacy::is_legacy(&profile) => return legacy::parse(profile),
        _ => {
            let name = maker.name();
            return Err(Error::new(
                ErrorKind::Unsupported,
                format!("This {name} version needs a newer Prism Rust."),
            ));
        }
    };
    parsed.map_err(damaged)
}

impl Installer {
    /// The list of versions says which game each is for, and here the installer says it itself.
    pub(super) fn check_game(&self, game: &str) -> Result<(), Error> {
        let builds_on = self.version.inherits_from.as_deref();
        if self.profile.minecraft == game && builds_on == Some(game) {
            return Ok(());
        }
        let (id, own) = (&self.version.id, &self.profile.minecraft);
        tracing::warn!("{id} is for {own} and builds on {builds_on:?}, not on {game}");
        let name = self.maker.name();
        Err(Error::new(
            ErrorKind::Unsupported,
            format!("{name} sent a profile for another Minecraft version."),
        ))
    }
}

/// Which libraries go where.
pub(crate) struct Libraries<'a> {
    pub(crate) side: Side,
    pub(crate) rule_ctx: &'a RuleContext,
    pub(crate) folder: &'a Path,
}

/// Where the libraries came from.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Sources {
    /// In place, from the installer or a server.
    pub(crate) brought: BTreeSet<PathBuf>,
    /// The ones that neither has: only the processors make them.
    pub(crate) unlisted: Vec<LibraryFile>,
}

impl Libraries<'_> {
    /// Puts every library in the folder: one that is there and right stays, then comes the installer's
    /// own copy, then its server.
    pub(crate) async fn put(
        &self,
        installer: &Arc<Installer>,
        client: &Client,
        options: &DownloadOptions,
        job_ctx: &JobContext,
    ) -> Result<Sources, Error> {
        let mut every = installer.version.clone();
        let has_programs = !installer.profile.processors(self.side).is_empty();
        // The last builds for 1.12.2 list a file here though they have no program that reads it.
        if has_programs || self.side == Side::Client {
            every
                .libraries
                .extend_from_slice(&installer.profile.libraries);
        }
        let files = libraries::resolve(&every, self.rule_ctx)?.classpath;
        if let Some(legacy) = &installer.profile.legacy {
            let jar = &installer.file;
            return legacy
                .put(jar, files, self.folder, client, options, job_ctx)
                .await;
        }
        let (source, folder) = (Arc::clone(installer), self.folder.to_owned());
        let (files, sources) = blocking(move || {
            let mut sources = Sources::default();
            let mut jar = open(&source.file)?;
            for file in &files {
                let name = format!("maven/{}", file.path);
                let has_copy = put_copy(&mut jar, &source.file, &name, file, &folder)?;
                if has_copy || file.url.is_some() {
                    sources.brought.insert(inside(&folder, &file.path));
                } else {
                    sources.unlisted.push(file.clone());
                }
            }
            Ok((files, sources))
        })
        .await?;
        let items = files.into_iter().filter_map(|file| {
            let item = DownloadItem::new(vec![file.url?], inside(self.folder, &file.path));
            Some(item.size(file.size).hash(file.sha1))
        });
        download(client, items.collect(), options, job_ctx).await?;
        Ok(sources)
    }
}

/// Whether the installer brings this library along, as the entry `name`, and then it is in place and
/// right. A copy that is damaged counts as none while a server has the library.
pub(super) fn put_copy(
    jar: &mut ZipArchive<File>,
    installer: &Path,
    name: &str,
    file: &LibraryFile,
    folder: &Path,
) -> Result<bool, Error> {
    let broken = |err| broken(installer, err);
    let mut copy = match jar.by_name(name) {
        Ok(copy) => copy,
        Err(ZipError::FileNotFound) => return Ok(false),
        Err(err) => return Err(broken(err)),
    };
    let dest = inside(folder, &file.path);
    // Without a checksum the size is all there is to compare.
    let is_there = match file.sha1 {
        Some(sha1) => is_right(&dest, sha1),
        None => dest
            .metadata()
            .is_ok_and(|facts| facts.len() == copy.size()),
    };
    if is_there {
        return Ok(true);
    }
    make_parent(&dest)?;
    let parent = dest.parent().unwrap_or(folder);
    let mut temp = NamedTempFile::new_in(parent).map_err(|err| Error::io(parent, err))?;
    io::copy(&mut copy, &mut temp).map_err(|err| Error::io(&dest, err))?;
    temp.flush().map_err(|err| Error::io(&dest, err))?;
    if let Some(sha1) = file.sha1
        && !is_right(temp.path(), sha1)
    {
        let what = format!("{} in {}", file.path, installer.display());
        if file.url.is_none() {
            return Err(Error::new(ErrorKind::Corrupted, what));
        }
        tracing::warn!("{what} is damaged, so it is downloaded");
        return Ok(false);
    }
    temp.persist(&dest)
        .map_err(|err| Error::io(&dest, err.error))?;
    Ok(true)
}

/// Blocks.
pub(super) fn open(file: &Path) -> Result<ZipArchive<File>, Error> {
    let opened = File::open(file).map_err(|err| Error::io(file, err))?;
    ZipArchive::new(opened).map_err(|err| broken(file, err))
}

/// An entry's bytes. The lists write its path with a `/` in front.
pub(super) fn entry(jar: &mut ZipArchive<File>, file: &Path, name: &str) -> Result<Vec<u8>, Error> {
    let name = name.trim_start_matches('/');
    let mut entry = jar.by_name(name).map_err(|err| {
        Error::new(
            ErrorKind::Corrupted,
            format!("{name} in {}", file.display()),
        )
        .with_source(err)
    })?;
    let mut bytes = Vec::new();
    entry
        .read_to_end(&mut bytes)
        .map_err(|err| Error::new(ErrorKind::Corrupted, name).with_source(err))?;
    Ok(bytes)
}

fn broken(file: &Path, err: ZipError) -> Error {
    match err {
        ZipError::Io(err) => Error::io(file, err),
        err => Error::new(ErrorKind::Corrupted, file.display().to_string()).with_source(err),
    }
}

/// The place in the libraries folder of `group:artifact:version[:classifier][@extension]`.
pub(super) fn artifact_path(name: &str) -> Result<String, Error> {
    Ok(from_name(&library_named(name), None)?.path)
}

pub(super) fn library_named(name: &str) -> Library {
    Library {
        name: name.to_owned(),
        downloads: None,
        natives: BTreeMap::new(),
        extract: Default::default(),
        rules: Vec::new(),
        url: None,
        sha1: None,
        size: None,
    }
}

/// `path` has `/` between its parts, and none that leads out of the folder.
pub(super) fn inside(folder: &Path, path: &str) -> PathBuf {
    path.split('/')
        .fold(folder.to_owned(), |place, part| place.join(part))
}

pub(super) fn make_parent(file: &Path) -> Result<(), Error> {
    match file.parent() {
        Some(folder) => std::fs::create_dir_all(folder).map_err(|err| Error::io(folder, err)),
        None => Ok(()),
    }
}

/// Some tools write the file's name after the hash.
pub(super) fn sha1_in(text: &str) -> Option<Hash> {
    let hash = text.split_whitespace().next().and_then(Hash::from_hex);
    hash.filter(|hash| matches!(hash, Hash::Sha1(_)))
}

/// Whether the file is there with this SHA-1.
pub(super) fn is_right(file: &Path, sha1: Hash) -> bool {
    sha1_of(file).is_ok_and(|actual| actual == sha1)
}

pub(super) fn sha1_of(file: &Path) -> Result<Hash, Error> {
    let fail = |err| Error::io(file, err);
    let mut opened = File::open(file).map_err(fail)?;
    let mut hasher = Sha1::new();
    let mut buffer = vec![0; 256 * 1024];
    loop {
        match opened.read(&mut buffer) {
            Ok(0) => return Ok(Hash::Sha1(hasher.finalize().into())),
            Ok(read) => hasher.update(&buffer[..read]),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(fail(err)),
        }
    }
}

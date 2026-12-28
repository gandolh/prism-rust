//! Fabric and Quilt: each has a server that answers with finished profiles, and Quilt's is made after
//! Fabric's.

use std::path::PathBuf;

use reqwest::{Method, StatusCode};
use serde::Deserialize;
use serde_json::Value;
use tokio::task::JoinSet;

use super::{LoaderKind, LoaderVersion, profile_file};
use crate::endpoints::Endpoints;
use crate::error::{Error, ErrorKind};
use crate::fs::write_atomic;
use crate::install::{InstallOptions, libraries};
use crate::meta::cache::{CachedJson, blocking, read_saved};
use crate::meta::manifest::is_storable;
use crate::meta::version::{Library, Version};
use crate::net::Url;
use crate::net::client::{Client, kind_of};
use crate::net::download::{DownloadOptions, Hash, download};
use crate::paths::DataPaths;
use crate::task::{JobContext, Stage};

pub(super) const FABRIC: FabricLike = FabricLike {
    kind: LoaderKind::Fabric,
    meta: |endpoints| &endpoints.fabric_meta,
    api: "v2",
    prefix: "fabric-loader",
};
pub(super) const QUILT: FabricLike = FabricLike {
    kind: LoaderKind::Quilt,
    meta: |endpoints| &endpoints.quilt_meta,
    api: "v3",
    prefix: "quilt-loader",
};

/// What the two differ in.
pub(super) struct FabricLike {
    kind: LoaderKind,
    /// The server with its lists and profiles.
    meta: fn(&Endpoints) -> &Url,
    /// The first part of that server's paths.
    api: &'static str,
    /// What its profiles' ids start with.
    prefix: &'static str,
}

/// An entry of a list. The rest of it is in the profile again.
#[derive(Deserialize)]
struct Listed {
    loader: ListedLoader,
}

#[derive(Deserialize)]
struct ListedLoader {
    version: String,
    /// Quilt has none.
    stable: Option<bool>,
}

impl From<ListedLoader> for LoaderVersion {
    fn from(listed: ListedLoader) -> Self {
        let mut version = Self {
            version: listed.version,
            stable: false,
        };
        version.stable = listed.stable.unwrap_or(!version.is_beta());
        version
    }
}

impl FabricLike {
    pub(super) async fn versions(
        &self,
        game: &str,
        client: &Client,
        paths: &DataPaths,
    ) -> Result<Vec<LoaderVersion>, Error> {
        if !is_storable(game) {
            return Err(Error::new(
                ErrorKind::Invalid,
                format!("{game} isn't a version of Minecraft."),
            ));
        }
        let folder = paths.meta().join(self.prefix);
        let list = CachedJson::new(
            folder.join(format!("{game}.json")),
            self.url(client, &[game])?,
        );
        let listed: Vec<Listed> = list
            .load_or(client, none_listed)
            .await
            .map_err(|err| self.unreachable(err))?;
        let mut versions: Vec<LoaderVersion> = listed
            .into_iter()
            .map(|listed| listed.loader.into())
            .collect();
        // Fabric's are in their order.
        if self.kind == LoaderKind::Quilt {
            versions.sort_by_cached_key(|version| std::cmp::Reverse(Number::of(&version.version)));
        }
        Ok(versions)
    }

    pub(super) fn profile_id(&self, version: &str, game: &str) -> String {
        format!("{}-{version}-{game}", self.prefix)
    }

    pub(super) async fn install(
        &self,
        version: &str,
        game: &str,
        client: &Client,
        paths: &DataPaths,
        options: &InstallOptions,
        job_ctx: &JobContext,
    ) -> Result<(), Error> {
        let stage = Stage::InstallingLoader(self.kind.name());
        let file = profile_file(&self.profile_id(version, game), paths)?;
        let on_disk = file.clone();
        let stored = blocking(move || read_saved::<Version>(&on_disk)).await?;
        let profile = match stored {
            Some(stored) if without_hash(&stored.value).next().is_none() => stored.value,
            _ => {
                job_ctx.start_stage(stage, 0, 0);
                let fetched = self.fetch(version, game, client, options.concurrency);
                let fetched = job_ctx.cancel.run_until_cancelled(fetched).await;
                let (text, profile) = fetched.unwrap_or_else(|| {
                    Err(Error::new(ErrorKind::Cancelled, "a loader's profile"))
                })?;
                store(file, text).await?;
                profile
            }
        };
        let mut download_options = DownloadOptions::new(paths, options.concurrency);
        download_options.verify = options.verify;
        download_options.stage = stage;
        let items = libraries::items_of(&profile, paths)?;
        download(client, items, &download_options, job_ctx).await?;
        Ok(())
    }

    /// The profile and its text, with a hash for every library: where the profile has none, the one
    /// the repository keeps beside the jar.
    async fn fetch(
        &self,
        version: &str,
        game: &str,
        client: &Client,
        concurrency: u8,
    ) -> Result<(String, Version), Error> {
        let url = self.url(client, &[game, version, "profile", "json"])?;
        let answer = client.send(client.request(Method::GET, &url)?).await?;
        let status = answer.status();
        // Quilt lists versions whose profile it doesn't have.
        if matches!(status, StatusCode::BAD_REQUEST | StatusCode::NOT_FOUND) {
            return Err(self.no_profile(version, game));
        }
        if !status.is_success() {
            return Err(Error::new(
                ErrorKind::ServerDown,
                format!("{url} answered {status}"),
            ));
        }
        let damaged = || Error::new(ErrorKind::Corrupted, url.as_str());
        let bytes = answer
            .bytes()
            .await
            .map_err(|err| Error::new(kind_of(&err), url.as_str()).with_source(err))?;
        let mut text: Value =
            serde_json::from_slice(&bytes).map_err(|err| damaged().with_source(err))?;
        let mut profile = Version::deserialize(&text).map_err(|err| damaged().with_source(err))?;
        if profile.inherits_from.as_deref() != Some(game) {
            return Err(self.wrong_version(&profile));
        }
        if profile.id != self.profile_id(version, game) {
            return Err(damaged());
        }

        let wanted: Vec<(usize, Url)> = without_hash(&profile)
            .map(|place| Ok((place, sha1_url(&profile.libraries[place])?)))
            .collect::<Result<_, Error>>()?;
        for some in wanted.chunks(concurrency.clamp(1, 16).into()) {
            let mut tasks = JoinSet::new();
            for (place, url) in some.iter().cloned() {
                let client = client.clone();
                tasks.spawn(async move {
                    let sha1 = fetch_sha1(&client, &url).await;
                    (place, url, sha1)
                });
            }
            while let Some(done) = tasks.join_next().await {
                let (place, url, sha1) = done.map_err(|err| {
                    Error::new(ErrorKind::Other, "a checksum's task stopped").with_source(err)
                })?;
                let sha1 = sha1?.ok_or_else(|| self.no_checksum(&url))?;
                profile.libraries[place].sha1 = Some(sha1);
                text["libraries"][place]["sha1"] = sha1.to_string().into();
            }
        }
        Ok((text.to_string(), profile))
    }

    fn url(&self, client: &Client, parts: &[&str]) -> Result<Url, Error> {
        let mut url = (self.meta)(client.endpoints()).clone();
        let no_path = |()| Error::new(ErrorKind::Other, "a loader's server has no paths");
        url.path_segments_mut()
            .map_err(no_path)?
            .pop_if_empty()
            .extend([self.api, "versions", "loader"])
            .extend(parts);
        Ok(url)
    }

    fn unreachable(&self, err: Error) -> Error {
        if !matches!(err.kind(), ErrorKind::Offline | ErrorKind::ServerDown) {
            return err;
        }
        let name = self.kind.name();
        Error::new(
            ErrorKind::Unsupported,
            format!(
                "Can't reach {name}'s server to list its versions. Check your connection. \
                 Installations already set up still start."
            ),
        )
        .with_source(err)
    }

    fn no_profile(&self, version: &str, game: &str) -> Error {
        let name = self.kind.name();
        Error::new(
            ErrorKind::Unsupported,
            format!(
                "{name}'s server doesn't have {name} {version} for Minecraft {game}. Pick another \
                 {name} version."
            ),
        )
    }

    fn wrong_version(&self, profile: &Version) -> Error {
        tracing::warn!("{} is for {:?}", profile.id, profile.inherits_from);
        let name = self.kind.name();
        Error::new(
            ErrorKind::Unsupported,
            format!("{name} sent a profile for another Minecraft version. Try again later."),
        )
    }

    fn no_checksum(&self, url: &Url) -> Error {
        let name = self.kind.name();
        let file = url.path().rsplit('/').next().unwrap_or_default();
        let library = file.trim_end_matches(".sha1");
        Error::new(
            ErrorKind::Unsupported,
            format!("{name}'s server didn't give a checksum for {library}. Try again later."),
        )
    }
}

/// How each of the two servers says that it has no loader for a version of the game: Fabric with a 400
/// and an empty list, Quilt with a 404 that names the reason.
fn none_listed(status: StatusCode, body: &[u8]) -> Option<Vec<u8>> {
    let body: Value = serde_json::from_slice(body).ok()?;
    let none = match status {
        StatusCode::BAD_REQUEST => body.as_array().is_some_and(Vec::is_empty),
        StatusCode::NOT_FOUND => body["code"] == "not_found",
        _ => false,
    };
    none.then(|| b"[]".to_vec())
}

/// The places of the libraries that nothing says the hash of.
fn without_hash(profile: &Version) -> impl Iterator<Item = usize> {
    let libraries = profile.libraries.iter().enumerate();
    libraries
        .filter(|(_, library)| library.downloads.is_none() && library.sha1.is_none())
        .map(|(place, _)| place)
}

/// Beside the jar, in every Maven repository.
fn sha1_url(library: &Library) -> Result<Url, Error> {
    let file = libraries::from_name(library, None)?;
    let mut url = file
        .url
        .ok_or_else(|| Error::new(ErrorKind::Other, file.path))?;
    url.set_path(&format!("{}.sha1", url.path()));
    Ok(url)
}

/// `None` when the repository has none to give.
async fn fetch_sha1(client: &Client, url: &Url) -> Result<Option<Hash>, Error> {
    let answer = client.send(client.request(Method::GET, url)?).await?;
    if !answer.status().is_success() {
        return Ok(None);
    }
    let text = answer
        .text()
        .await
        .map_err(|err| Error::new(kind_of(&err), url.as_str()).with_source(err))?;
    // Some tools write the file's name after it.
    let hash = text.split_whitespace().next().and_then(Hash::from_hex);
    Ok(hash.filter(|hash| matches!(hash, Hash::Sha1(_))))
}

async fn store(file: PathBuf, text: String) -> Result<(), Error> {
    blocking(move || {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder).map_err(|err| Error::io(folder, err))?;
        }
        write_atomic(&file, text.as_bytes())
    })
    .await
}

/// A version's number, in the order the versions came out: `0.20.0-beta.9`, `0.20.0-beta.10`, `0.20.0`.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Number {
    parts: Vec<Part>,
    is_finished: bool,
    suffix: Vec<Part>,
}

/// A number comes before a word, as in semantic versions.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Digits(u64),
    Word(String),
}

impl Number {
    fn of(version: &str) -> Self {
        let parts = |text: &str| -> Vec<Part> {
            text.split('.')
                .map(|part| match part.parse() {
                    Ok(number) => Part::Digits(number),
                    Err(_) => Part::Word(part.to_owned()),
                })
                .collect()
        };
        let (number, suffix) = version
            .split_once('-')
            .map_or((version, None), |(number, suffix)| (number, Some(suffix)));
        Self {
            parts: parts(number),
            is_finished: suffix.is_none(),
            suffix: suffix.map(parts).unwrap_or_default(),
        }
    }
}

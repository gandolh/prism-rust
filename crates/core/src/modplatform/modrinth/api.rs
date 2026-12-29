//! The calls to Modrinth's API, version 2. What it says that isn't read here is skipped, and what it
//! leaves out is empty.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard, PoisonError};

use reqwest::header::CONTENT_TYPE;
use reqwest::{Method, StatusCode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};

use crate::error::{Error, ErrorKind};
use crate::meta::cache::CachedJson;
use crate::net::Url;
use crate::net::client::{Client, Conditional, kind_of};
use crate::net::download::Hash;
use crate::paths::DataPaths;

/// How many hits one search answers with.
pub const PAGE: u64 = 20;
const SEARCHES_KEPT: usize = 50;
const TOO_OLD: &str = "This Prism Rust is too old for Modrinth. Get a newer build.";

/// Modrinth, as this session knows it. One for the whole program: it remembers the last searches.
pub struct Modrinth {
    client: Client,
    paths: DataPaths,
    /// The oldest first.
    searches: Mutex<VecDeque<KeptSearch>>,
}

struct KeptSearch {
    url: Url,
    etag: String,
    page: SearchPage,
}

/// What to look for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Mod,
    Modpack,
}

/// One page of a search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Search {
    pub kind: Kind,
    /// Empty for the most downloaded ones.
    pub text: String,
    /// The version of the game. `None` for any.
    pub game: Option<String>,
    /// Modrinth's names of loaders, of which one is enough. Empty for any.
    pub loaders: Vec<&'static str>,
    /// How many hits come before this page.
    pub offset: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct SearchPage {
    pub hits: Vec<Hit>,
    /// On every page together.
    pub total_hits: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Hit {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub author: String,
    pub downloads: u64,
    /// The versions of the game it is for, in no useful order.
    pub versions: Vec<String>,
    /// Its loaders are among them.
    pub categories: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Project {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub project_type: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Version {
    pub id: String,
    pub project_id: String,
    pub version_number: String,
    pub version_type: VersionType,
    /// In UTC, as `2026-12-08T17:22:04.273663Z`, so the order of the texts is the order in time.
    pub date_published: String,
    pub loaders: Vec<String>,
    pub game_versions: Vec<String>,
    /// Where it runs: `client_only` and the like.
    pub environment: Option<String>,
    pub files: Vec<VersionFile>,
    pub dependencies: Vec<Dependency>,
}

/// The steadiest first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VersionType {
    Release,
    Beta,
    /// And whatever Modrinth may add.
    #[default]
    #[serde(other)]
    Alpha,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct VersionFile {
    pub url: String,
    pub filename: String,
    /// The one to install. A version can have none.
    pub primary: bool,
    pub size: u64,
    pub hashes: Hashes,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Hashes {
    pub sha1: String,
    pub sha512: String,
}

/// One or both of the ids are there. A file from somewhere else has neither.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Dependency {
    pub project_id: Option<String>,
    /// Only this version will do.
    pub version_id: Option<String>,
    pub dependency_type: DependencyType,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DependencyType {
    Required,
    Incompatible,
    /// Inside the mod's own file.
    Embedded,
    /// And whatever Modrinth may add.
    #[default]
    #[serde(other)]
    Optional,
}

/// Which hash files are looked up by. Modrinth takes any other for a SHA-1 unless it is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HashAlgo {
    Sha1,
    Sha512,
}

/// A refusal that says something is an answer too, and the metadata cache keeps it as one.
#[derive(Deserialize)]
#[serde(untagged)]
enum Answer<T> {
    Refused { refused: u16 },
    Whole(T),
}

fn refusal(status: StatusCode, _body: &[u8]) -> Option<Vec<u8>> {
    let says_something = matches!(status, StatusCode::NOT_FOUND | StatusCode::GONE);
    says_something.then(|| {
        json!({ "refused": status.as_u16() })
            .to_string()
            .into_bytes()
    })
}

impl<T> Answer<T> {
    /// `asked` is what the player reads when Modrinth has no such thing.
    fn whole(self, asked: &str) -> Result<T, Error> {
        match self {
            Self::Whole(answer) => Ok(answer),
            Self::Refused { refused } if refused == StatusCode::GONE.as_u16() => {
                Err(Error::new(ErrorKind::Unsupported, TOO_OLD))
            }
            Self::Refused { .. } => {
                let words = format!("Modrinth has nothing called {asked}.");
                Err(Error::new(ErrorKind::Invalid, words))
            }
        }
    }
}

impl Modrinth {
    pub fn new(client: Client, paths: &DataPaths) -> Self {
        Self {
            client,
            paths: paths.clone(),
            searches: Mutex::default(),
        }
    }

    pub(super) fn client(&self) -> &Client {
        &self.client
    }

    /// Asks each time, and spares the answer when Modrinth says it is still the one from before.
    pub async fn search(&self, search: &Search) -> Result<SearchPage, Error> {
        let url = self.search_url(search);
        let (etag, page) = self.kept(&url).unzip();
        let answer = self
            .client
            .get_conditional_or(&url, etag.as_deref(), None, refusal);
        match answer.await? {
            Conditional::NotModified => {
                page.ok_or_else(|| Error::new(ErrorKind::ServerDown, url.as_str()))
            }
            Conditional::Fresh { bytes, etag, .. } => {
                let answer: Answer<SearchPage> = parse(&url, &bytes)?;
                let page = answer.whole(&search.text)?;
                if let Some(etag) = etag {
                    self.keep(KeptSearch {
                        url,
                        etag,
                        page: page.clone(),
                    });
                }
                Ok(page)
            }
        }
    }

    /// By its id, or by the name in its address.
    pub async fn project(&self, id: &str) -> Result<Project, Error> {
        let url = self.url(&["project", id], &[]);
        self.stored(url, id).await
    }

    /// The versions for one of these loaders and one of these versions of the game, in no order.
    pub async fn project_versions(
        &self,
        project: &str,
        loaders: &[&str],
        games: &[&str],
    ) -> Result<Vec<Version>, Error> {
        let (loaders, games) = (json!(loaders).to_string(), json!(games).to_string());
        let query = [
            ("loaders", &*loaders),
            ("game_versions", &*games),
            ("include_changelog", "false"),
        ];
        let url = self.url(&["project", project, "version"], &query);
        self.stored(url, project).await
    }

    /// Those of these versions that there are.
    pub async fn versions(&self, ids: &[&str]) -> Result<Vec<Version>, Error> {
        let url = self.url(&["versions"], &[("ids", &json!(ids).to_string())]);
        self.stored(url, &ids.join(", ")).await
    }

    /// The version each file belongs to, by the file's hash. A file Modrinth doesn't know is left out.
    pub async fn version_files(
        &self,
        hashes: &[String],
        algo: HashAlgo,
    ) -> Result<HashMap<String, Version>, Error> {
        if hashes.is_empty() {
            return Ok(HashMap::new());
        }
        let body = json!({ "hashes": hashes, "algorithm": algo });
        self.post(&["version_files"], &body).await
    }

    /// For each file, by its hash, the newest version of its project that is one of these types and for
    /// one of these loaders and versions of the game. It may be the file's own.
    pub async fn version_files_update(
        &self,
        hashes: &[String],
        algo: HashAlgo,
        loaders: &[&str],
        games: &[&str],
        types: &[VersionType],
    ) -> Result<HashMap<String, Version>, Error> {
        if hashes.is_empty() {
            return Ok(HashMap::new());
        }
        let body = json!({
            "hashes": hashes,
            "algorithm": algo,
            "loaders": loaders,
            "game_versions": games,
            "version_types": types,
        });
        self.post(&["version_files", "update"], &body).await
    }

    fn search_url(&self, search: &Search) -> Url {
        let kind = match search.kind {
            Kind::Mod => "mod",
            Kind::Modpack => "modpack",
        };
        // One of each inner list has to be true, and every inner list.
        let mut facets = vec![vec![format!("project_type:{kind}")]];
        facets.extend(
            search
                .game
                .iter()
                .map(|game| vec![format!("versions:{game}")]),
        );
        if !search.loaders.is_empty() {
            let loaders = search.loaders.iter();
            facets.push(loaders.map(|name| format!("categories:{name}")).collect());
        }
        let text = search.text.trim();
        let order = if text.is_empty() {
            "downloads"
        } else {
            "relevance"
        };
        let query = [
            ("query", text),
            ("facets", &json!(facets).to_string()),
            ("index", order),
            ("offset", &search.offset.to_string()),
            ("limit", &PAGE.to_string()),
        ];
        self.url(&["search"], &query)
    }

    fn url(&self, path: &[&str], query: &[(&str, &str)]) -> Url {
        let mut url = self.client.endpoints().modrinth_api.clone();
        // Refused only by an address that has no path at all, which `Endpoints` never holds.
        if let Ok(mut parts) = url.path_segments_mut() {
            parts.pop_if_empty().push("v2").extend(path);
        }
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        url
    }

    /// Through the metadata cache on disk: with no network, what was there last time is used.
    async fn stored<T>(&self, url: Url, asked: &str) -> Result<T, Error>
    where
        T: DeserializeOwned + Send + 'static,
    {
        // The ids differ in capitals alone, which one file name can't on Windows.
        let name = Hash::Sha1(Sha1::digest(url.as_str()).into());
        let file = self.paths.meta().join(format!("modrinth/{name}.json"));
        let stored = CachedJson::new(file, url);
        let answer: Answer<T> = stored.load_or(&self.client, refusal).await?;
        answer.whole(asked)
    }

    async fn post<T: DeserializeOwned>(&self, path: &[&str], body: &Value) -> Result<T, Error> {
        let url = self.url(path, &[]);
        let request = self.client.request(Method::POST, &url)?;
        let request = request
            .header(CONTENT_TYPE, "application/json")
            .body(body.to_string());
        let response = self.client.send(request).await?;
        let status = response.status();
        if status == StatusCode::GONE {
            return Err(Error::new(ErrorKind::Unsupported, TOO_OLD));
        }
        if !status.is_success() {
            let words = format!("{url} answered {status}");
            return Err(Error::new(ErrorKind::ServerDown, words));
        }
        let bytes = response.bytes().await;
        let bytes =
            bytes.map_err(|err| Error::new(kind_of(&err), url.as_str()).with_source(err))?;
        parse(&url, &bytes)
    }

    fn kept(&self, url: &Url) -> Option<(String, SearchPage)> {
        let searches = self.searches();
        let kept = searches.iter().find(|kept| kept.url == *url)?;
        Some((kept.etag.clone(), kept.page.clone()))
    }

    fn keep(&self, new: KeptSearch) {
        let mut searches = self.searches();
        searches.retain(|kept| kept.url != new.url);
        if searches.len() == SEARCHES_KEPT {
            searches.pop_front();
        }
        searches.push_back(new);
    }

    fn searches(&self) -> MutexGuard<'_, VecDeque<KeptSearch>> {
        self.searches.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn parse<T: DeserializeOwned>(url: &Url, bytes: &[u8]) -> Result<T, Error> {
    serde_json::from_slice(bytes)
        .map_err(|err| Error::new(ErrorKind::Corrupted, url.as_str()).with_source(err))
}

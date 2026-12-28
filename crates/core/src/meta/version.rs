//! One version's JSON file: what the game needs on disk and how it is started.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Deserialize;

use super::cache::{self, NO_ETAG, blocking};
use super::manifest::{ManifestEntry, VersionManifest, VersionType, is_storable};
use super::rules::{Rule, RuleContext, allows};
use super::{some_sha1, url_or_empty};
use crate::error::{Error, ErrorKind};
use crate::net::Url;
use crate::net::client::{Client, Conditional};
use crate::net::download::Hash;
use crate::paths::DataPaths;

/// Mojang's file, or a loader's, which names the version it builds on in `inherits_from`. Old files
/// lack fields and new ones add some, so only three are required.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub id: String,
    pub main_class: String,
    pub libraries: Vec<Library>,
    #[serde(rename = "type")]
    pub kind: Option<VersionType>,
    pub inherits_from: Option<String>,
    pub arguments: Option<Arguments>,
    /// The game's arguments in one string, in versions before 17w43a.
    pub minecraft_arguments: Option<String>,
    #[serde(default)]
    pub downloads: Downloads,
    pub asset_index: Option<AssetIndex>,
    pub assets: Option<String>,
    pub java_version: Option<JavaVersion>,
    #[serde(default)]
    pub logging: Logging,
    pub release_time: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct Arguments {
    pub game: Vec<Arg>,
    pub jvm: Vec<Arg>,
    /// What the official launcher starts its editable Java options with, from 26.1 on.
    pub default_user_jvm: Vec<Arg>,
}

/// Every string here is one argument, spaces included. They hold `${...}` placeholders.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Arg {
    Plain(String),
    Ruled {
        #[serde(default)]
        rules: Vec<Rule>,
        value: ArgValue,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum ArgValue {
    One(String),
    Many(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Library {
    /// `group:artifact:version`, with `:classifier` or `@extension` after it in some.
    pub name: String,
    /// Mojang's files always have it. In a loader's file the place comes from `name` and `url`.
    pub downloads: Option<LibraryDownloads>,
    /// From an [`crate::platform::Os::rule_name`] to a key of `downloads.classifiers`, which may
    /// hold `${arch}`.
    #[serde(default)]
    pub natives: BTreeMap<String, String>,
    #[serde(default)]
    pub extract: Extract,
    #[serde(default)]
    pub rules: Vec<Rule>,
    /// The Maven repository that has it, in a loader's file.
    #[serde(default, deserialize_with = "url_or_empty")]
    pub url: Option<Url>,
    /// Of the jar in that repository.
    #[serde(default, deserialize_with = "some_sha1")]
    pub sha1: Option<Hash>,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct LibraryDownloads {
    /// Missing when the library is only native code.
    pub artifact: Option<RemoteFile>,
    #[serde(default)]
    pub classifiers: BTreeMap<String, RemoteFile>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Extract {
    /// Paths starting with one of these stay in the jar.
    #[serde(default)]
    pub exclude: Vec<String>,
}

/// A file on a server. Mojang always gives its URL, SHA-1 and size.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RemoteFile {
    /// Its place in the libraries folder; only libraries have one.
    pub path: Option<String>,
    /// `None` also for the empty one Forge gives a jar that its installer makes.
    #[serde(default, deserialize_with = "url_or_empty")]
    pub url: Option<Url>,
    #[serde(default, deserialize_with = "some_sha1")]
    pub sha1: Option<Hash>,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Downloads {
    pub client: Option<RemoteFile>,
    pub server: Option<RemoteFile>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetIndex {
    pub id: String,
    /// Of all the assets together.
    pub total_size: Option<u64>,
    #[serde(flatten)]
    pub file: RemoteFile,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JavaVersion {
    /// The name of one of Mojang's runtimes.
    pub component: String,
    pub major_version: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Logging {
    pub client: Option<LogConfig>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct LogConfig {
    /// The Java argument, with `${path}` for the file's place.
    pub argument: String,
    pub file: LogFile,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct LogFile {
    /// Its file name.
    pub id: String,
    #[serde(flatten)]
    pub file: RemoteFile,
}

impl Version {
    /// The version Mojang lists under this id, from `versions/<id>/<id>.json`. The file is
    /// downloaded when it is missing or isn't the one Mojang lists now, which happens: old files get
    /// new contents. When that fails, the one on disk is used, with a warning in the log.
    pub async fn load(id: &str, client: &Client, paths: &DataPaths) -> Result<Self, Error> {
        let entry = match VersionManifest::load(client, paths).await {
            Ok(manifest) => Ok(manifest.find(id)?.clone()),
            // With no list at all, a version that is on disk still starts.
            Err(err) if is_storable(id) => Err(err),
            Err(err) => return Err(err),
        };
        let file = paths.versions().join(id).join(format!("{id}.json"));
        let on_disk = file.clone();
        let mut saved = blocking(move || cache::read_saved::<Self>(&on_disk)).await?;
        let fetched = match entry {
            Ok(entry) => {
                if let Some(saved) = saved.take_if(|saved| saved.sha1 == Some(entry.sha1)) {
                    return Ok(saved.value);
                }
                Self::fetch(&entry, client, saved.is_some(), file).await
            }
            Err(err) => Err(err),
        };
        cache::or_saved(fetched, saved, id)
    }

    async fn fetch(
        entry: &ManifestEntry,
        client: &Client,
        has_saved: bool,
        file: PathBuf,
    ) -> Result<Self, Error> {
        let etag = has_saved.then_some(NO_ETAG);
        let damaged = || Error::new(ErrorKind::Corrupted, entry.url.as_str());
        let Conditional::Fresh { bytes, .. } =
            client.get_conditional(&entry.url, etag, None).await?
        else {
            return Err(damaged());
        };
        if cache::sha1_of(&bytes) != entry.sha1 {
            return Err(damaged());
        }
        let url = entry.url.clone();
        blocking(move || {
            // The right bytes, so whatever is wrong with them isn't damage.
            let version = serde_json::from_slice(&bytes)
                .map_err(|err| Error::new(ErrorKind::Other, url.as_str()).with_source(err))?;
            cache::save_or_warn(&[(file, bytes)]);
            Ok(version)
        })
        .await
    }

    /// Whether the file says how to start the game in `arguments`, as every one does since 17w43a,
    /// and not in `minecraft_arguments`.
    pub fn is_modern(&self) -> bool {
        self.arguments.is_some()
    }
}

impl Library {
    pub fn applies(&self, context: &RuleContext) -> bool {
        allows(&self.rules, context)
    }
}

impl Arg {
    /// The arguments this stands for on that computer: none, one or several.
    pub fn values(&self, context: &RuleContext) -> &[String] {
        match self {
            Self::Plain(value) => std::slice::from_ref(value),
            Self::Ruled { rules, value } if allows(rules, context) => match value {
                ArgValue::One(value) => std::slice::from_ref(value),
                ArgValue::Many(values) => values,
            },
            Self::Ruled { .. } => &[],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EMPTY_VERSION: &str = r#"{"id": "26.9", "mainClass": "Main", "libraries": []}"#;

    #[test]
    fn three_fields_are_enough_and_new_ones_do_no_harm() {
        let least: Version = serde_json::from_str(EMPTY_VERSION).unwrap();
        assert_eq!(least.id, "26.9");
        assert!(!least.is_modern());
        let newer = EMPTY_VERSION.replace('{', r#"{"shaders": {"level": 4}, "#);
        assert_eq!(serde_json::from_str::<Version>(&newer).unwrap(), least);

        let no_libraries = r#"{"id": "26.9", "mainClass": "Main"}"#;
        serde_json::from_str::<Version>(no_libraries).unwrap_err();
    }

    #[test]
    fn a_loaders_libraries_have_no_downloads_or_no_url() {
        let fabric: Library = serde_json::from_str(
            r#"{"name": "net.fabricmc:intermediary:1.20.1", "url": "https://maven.fabricmc.net/"}"#,
        )
        .unwrap();
        assert_eq!(fabric.downloads, None);
        assert_eq!(fabric.url.unwrap().as_str(), "https://maven.fabricmc.net/");

        let forge: Library = serde_json::from_str(
            r#"{"name": "net.minecraftforge:forge:1.20.1-47.4.0:client", "downloads": {"artifact": {
                "path": "net/minecraftforge/forge/1.20.1-47.4.0/forge-1.20.1-47.4.0-client.jar",
                "url": "", "sha1": "2e78ccd27d8b41f8450ba452a9d47689ee544578", "size": 5}}}"#,
        )
        .unwrap();
        let jar = forge.downloads.unwrap().artifact.unwrap();
        assert_eq!(jar.url, None);
        assert_eq!(
            jar.sha1.unwrap().to_string(),
            "2e78ccd27d8b41f8450ba452a9d47689ee544578"
        );
    }

    /// Read as "no SHA-1", it would switch the check off.
    #[test]
    fn a_sha1_that_is_none_is_refused() {
        for sha1 in ["", "2e78", &"0".repeat(128)] {
            let file = format!(r#"{{"sha1": "{sha1}"}}"#);
            serde_json::from_str::<RemoteFile>(&file).unwrap_err();
        }
    }
}

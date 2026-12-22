//! Mojang's list of every version.

use std::fmt;

use serde::Deserialize;

use super::cache::CachedJson;
use super::{sha1, url};
use crate::error::{Error, ErrorKind};
use crate::net::Url;
use crate::net::client::Client;
use crate::net::download::Hash;
use crate::paths::DataPaths;

/// 17w43a: the first version file that has `arguments`. No newer one lacks them.
const FIRST_MODERN: &str = "2017-10-25T14:43:50+00:00";
/// 1.7.10
const OLDEST_SUPPORTED: &str = "2014-05-14T17:29:23+00:00";

/// Newest first, as Mojang lists them.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(from = "Listed")]
pub struct VersionManifest {
    pub latest: Latest,
    pub versions: Vec<ManifestEntry>,
    /// Ids that can't be a folder's name.
    left_out: Vec<String>,
}

#[derive(Deserialize)]
struct Listed {
    latest: Latest,
    versions: Vec<ManifestEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Latest {
    pub release: String,
    /// The latest release, when nothing newer is out.
    pub snapshot: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestEntry {
    /// Safe as a folder's name. It may hold spaces.
    pub id: String,
    #[serde(rename = "type")]
    pub kind: VersionType,
    #[serde(deserialize_with = "url")]
    pub url: Url,
    /// When Mojang last changed the version's file.
    pub time: String,
    /// `2017-10-25T14:43:50+00:00`. Mojang writes them all in UTC, so comparing two as text
    /// compares the moments.
    pub release_time: String,
    /// Of the version's file. It changes when Mojang publishes the file again.
    #[serde(deserialize_with = "sha1")]
    pub sha1: Hash,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "String")]
pub enum VersionType {
    Release,
    Snapshot,
    OldBeta,
    OldAlpha,
    Other(String),
}

/// Whether this build of Prism Rust starts a version, on any computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionSupport {
    Playable,
    /// Planned, but not in this build.
    Later,
    Never,
}

impl VersionManifest {
    /// Mojang's list as it is now, or the saved one when the server can't be asked.
    pub async fn load(client: &Client, paths: &DataPaths) -> Result<Self, Error> {
        let path = "mc/game/version_manifest_v2.json";
        let url = client.endpoints().piston_meta.join(path);
        let url = url.map_err(|err| Error::new(ErrorKind::Other, path).with_source(err))?;
        let file = paths.meta().join("version_manifest_v2.json");
        CachedJson::new(file, url).load(client).await
    }

    pub fn find(&self, id: &str) -> Result<&ManifestEntry, Error> {
        if let Some(entry) = self.versions.iter().find(|entry| entry.id == id) {
            return Ok(entry);
        }
        Err(if self.left_out.iter().any(|left_out| left_out == id) {
            Error::new(
                ErrorKind::Corrupted,
                "Mojang's version list has an entry Prism Rust can't store.",
            )
        } else {
            Error::new(
                ErrorKind::Invalid,
                format!("Minecraft {id} isn't in Mojang's version list."),
            )
        })
    }
}

impl From<Listed> for VersionManifest {
    fn from(listed: Listed) -> Self {
        let (versions, left_out): (Vec<_>, Vec<_>) = listed
            .versions
            .into_iter()
            .partition(|entry| is_storable(&entry.id));
        let left_out: Vec<String> = left_out.into_iter().map(|entry| entry.id).collect();
        for id in &left_out {
            tracing::warn!("left out of the version list: {id:?} can't be a folder's name");
        }
        Self {
            latest: listed.latest,
            versions,
            left_out,
        }
    }
}

impl ManifestEntry {
    pub fn support(&self) -> VersionSupport {
        let is_from = |oldest| self.release_time.as_str() >= oldest;
        match self.kind {
            VersionType::Release | VersionType::Snapshot if is_from(FIRST_MODERN) => {
                VersionSupport::Playable
            }
            VersionType::Release | VersionType::Snapshot if is_from(OLDEST_SUPPORTED) => {
                VersionSupport::Later
            }
            _ => VersionSupport::Never,
        }
    }
}

impl VersionType {
    /// Mojang's name for it.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Release => "release",
            Self::Snapshot => "snapshot",
            Self::OldBeta => "old_beta",
            Self::OldAlpha => "old_alpha",
            Self::Other(name) => name,
        }
    }
}

impl From<String> for VersionType {
    fn from(name: String) -> Self {
        match name.as_str() {
            "release" => Self::Release,
            "snapshot" => Self::Snapshot,
            "old_beta" => Self::OldBeta,
            "old_alpha" => Self::OldAlpha,
            _ => Self::Other(name),
        }
    }
}

impl fmt::Display for VersionType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Whether a version's files can go in a folder with this name, inside the versions folder and
/// nowhere else.
pub(super) fn is_storable(id: &str) -> bool {
    !matches!(id, "" | "." | "..")
        && !id.contains(|c: char| matches!(c, '/' | '\\' | ':') || c.is_control())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, kind: &str, release_time: &str) -> String {
        format!(
            r#"{{"id": "{id}", "type": "{kind}", "url": "https://piston-meta.mojang.com/x.json",
                "time": "2026-01-01T00:00:00+00:00", "releaseTime": "{release_time}",
                "sha1": "2e78ccd27d8b41f8450ba452a9d47689ee544578", "complianceLevel": 1}}"#
        )
    }

    fn listing(entries: &[String]) -> VersionManifest {
        let text = format!(
            r#"{{"latest": {{"release": "a", "snapshot": "b"}}, "versions": [{}]}}"#,
            entries.join(",")
        );
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn a_new_kind_of_version_is_kept_and_never_played() {
        let time = "2026-12-01T00:00:00+00:00";
        let manifest = listing(&[entry("x", "experiment", time), entry("y", "old_beta", time)]);
        assert_eq!(manifest.versions[0].kind.to_string(), "experiment");
        for version in &manifest.versions {
            assert_eq!(version.support(), VersionSupport::Never, "{}", version.id);
        }
    }

    #[test]
    fn an_id_that_is_no_folder_name_is_left_out_and_refused_by_name() {
        let time = "2026-12-01T00:00:00+00:00";
        let bad = ["", ".", "..", "../26.9", "a\\\\b", "C:x", "line\\nbreak"];
        let mut entries: Vec<String> = bad.iter().map(|id| entry(id, "release", time)).collect();
        entries.push(entry("1.14 Pre-Release 1", "snapshot", time));
        let manifest = listing(&entries);
        let kept: Vec<&str> = manifest.versions.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(kept, ["1.14 Pre-Release 1"]);
        for id in ["", ".", "..", "../26.9", "a\\b", "C:x", "line\nbreak"] {
            let err = manifest.find(id).unwrap_err();
            assert_eq!(err.kind(), ErrorKind::Corrupted, "{id:?}");
            assert_eq!(
                err.to_string(),
                "Mojang's version list has an entry Prism Rust can't store."
            );
        }

        // Not in the list at all.
        for id in ["9.9", "../other"] {
            let err = manifest.find(id).unwrap_err();
            assert_eq!(err.kind(), ErrorKind::Invalid);
            assert_eq!(
                err.sentence(),
                format!("Minecraft {id} isn't in Mojang's version list.")
            );
        }
    }
}

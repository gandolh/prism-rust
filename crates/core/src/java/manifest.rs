//! One runtime's file list, with every path checked: nothing in it can reach outside the runtime's
//! folder.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::error::{Error, ErrorKind};
use crate::net::Url;
use crate::net::download::Hash;

/// The folder packed downloads wait in, inside the folder being installed.
pub(super) const PACKED_FOLDER: &str = ".lzma";

/// Paths are relative to the runtime's folder, with `/`, in the order of their names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub files: Vec<File>,
    pub directories: Vec<Directory>,
    pub links: Vec<Link>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub path: String,
    /// Mode 0755 on Unix.
    pub executable: bool,
    pub raw: Remote,
    /// The same bytes packed as "LZMA alone".
    pub lzma: Option<Remote>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Directory {
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub path: String,
    /// As written: relative to the link's own folder.
    pub target: String,
    /// Where the target is, relative to the runtime's folder.
    pub resolved: String,
}

/// A download of a file or of its packed form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    pub url: Url,
    pub sha1: Hash,
    pub size: u64,
}

#[derive(Deserialize)]
struct Listed {
    files: BTreeMap<String, ListedEntry>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum ListedEntry {
    File {
        #[serde(default)]
        executable: bool,
        downloads: ListedDownloads,
    },
    Directory,
    Link {
        target: String,
    },
}

#[derive(Deserialize)]
struct ListedDownloads {
    raw: ListedRemote,
    lzma: Option<ListedRemote>,
}

#[derive(Deserialize)]
struct ListedRemote {
    url: String,
    sha1: String,
    size: u64,
}

/// Reads a manifest. A path or a link that would leave the runtime's folder makes all of it
/// Corrupted.
pub fn parse(bytes: &[u8]) -> Result<Manifest, Error> {
    let listed: Listed = serde_json::from_slice(bytes).map_err(|err| {
        Error::new(ErrorKind::Other, "a Java runtime's file list can't be read").with_source(err)
    })?;
    let links: BTreeSet<&str> = listed
        .files
        .iter()
        .filter(|(_, entry)| matches!(entry, ListedEntry::Link { .. }))
        .map(|(path, _)| path.as_str())
        .collect();

    let mut manifest = Manifest {
        files: Vec::new(),
        directories: Vec::new(),
        links: Vec::new(),
    };
    for (path, entry) in &listed.files {
        check_path(path, &links)?;
        let path = path.clone();
        match entry {
            ListedEntry::File {
                executable,
                downloads,
            } => manifest.files.push(File {
                executable: *executable,
                raw: remote(&downloads.raw)?,
                lzma: downloads.lzma.as_ref().map(remote).transpose()?,
                path,
            }),
            ListedEntry::Directory => manifest.directories.push(Directory { path }),
            ListedEntry::Link { target } => manifest.links.push(Link {
                resolved: resolve_target(&path, target, &links)?,
                target: target.clone(),
                path,
            }),
        }
    }
    Ok(manifest)
}

fn refused(what: &str) -> Error {
    Error::new(
        ErrorKind::Corrupted,
        format!("{what:?} isn't a path a Java runtime can have"),
    )
}

/// Whether this can be one file or folder's name, on every system.
pub(super) fn is_name(part: &str) -> bool {
    !matches!(part, "" | "." | "..") && !part.contains(['/', '\\', ':', '\0'])
}

/// Relative, without `..`, not in our own folder and not through a link, which would put it
/// somewhere else than it says.
fn check_path(path: &str, links: &BTreeSet<&str>) -> Result<(), Error> {
    if !path.split('/').all(is_name) || path.split('/').next() == Some(PACKED_FOLDER) {
        return Err(refused(path));
    }
    let through_a_link = path
        .match_indices('/')
        .any(|(end, _)| links.contains(&path[..end]));
    if through_a_link {
        return Err(refused(path));
    }
    Ok(())
}

/// Where a link leads. It has to stay inside the runtime's folder, and no folder on the way may be
/// a link itself: the system would follow that one first, and `..` would then mean something else.
fn resolve_target(path: &str, target: &str, links: &BTreeSet<&str>) -> Result<String, Error> {
    let mut at: Vec<&str> = path.split('/').collect();
    at.pop();
    let mut parts = target.split('/').peekable();
    while let Some(part) = parts.next() {
        match part {
            "." => {}
            ".." => {
                at.pop().ok_or_else(|| refused(target))?;
            }
            name if is_name(name) => {
                at.push(name);
                if parts.peek().is_some() && links.contains(at.join("/").as_str()) {
                    return Err(refused(target));
                }
            }
            // Also the empty one a leading `/` gives.
            _ => return Err(refused(target)),
        }
    }
    if at.is_empty() {
        return Err(refused(target));
    }
    Ok(at.join("/"))
}

fn remote(listed: &ListedRemote) -> Result<Remote, Error> {
    let damaged = || Error::new(ErrorKind::Other, format!("a bad download: {}", listed.url));
    let sha1 = match Hash::from_hex(&listed.sha1) {
        Some(hash @ Hash::Sha1(_)) => hash,
        _ => return Err(damaged()),
    };
    let url = Url::parse(&listed.url).map_err(|err| damaged().with_source(err))?;
    Ok(Remote {
        url,
        sha1,
        size: listed.size,
    })
}

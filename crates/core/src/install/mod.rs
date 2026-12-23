//! Puts on disk everything a version needs to start, except Java: the client jar, the libraries, the
//! assets and the logging config, in the official launcher's layout.

pub mod assets;
pub mod client_jar;
pub mod libraries;
pub mod logging;
pub mod natives;
pub mod plan;

#[cfg(test)]
mod tests;

use std::path::PathBuf;

use crate::error::{Error, ErrorKind};
use crate::meta::manifest::VersionSupport;
use crate::meta::rules::RuleContext;
use crate::meta::version::{RemoteFile, Version};
use crate::net::client::Client;
use crate::net::download::{DownloadItem, DownloadOptions, DownloadReport, Verify, download};
use crate::paths::DataPaths;
use crate::task::{JobContext, Stage};
use natives::NativeArchive;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstallOptions {
    /// Files in flight, 1 to 16: `Settings::concurrent_downloads`.
    pub concurrency: u8,
    /// [`Verify::Full`] is "repair".
    pub verify: Verify,
}

/// What an install did, and what a start of the game needs from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallReport {
    /// Every file the version needs, once each.
    pub files_checked: u64,
    pub files_downloaded: u64,
    pub bytes_downloaded: u64,
    /// The libraries in their order, then the client jar.
    pub classpath: Vec<PathBuf>,
    /// The jars to unpack into the natives folder before each start.
    pub natives: Vec<NativeArchive>,
    /// The Java argument for the logging config, when the version lists one.
    pub log_argument: Option<String>,
}

/// Downloads what is missing or damaged of `version`'s files, for the computer `rule_ctx` describes.
/// The asset index goes first because it lists the rest.
pub async fn install(
    version: &Version,
    rule_ctx: &RuleContext,
    paths: &DataPaths,
    client: &Client,
    options: &InstallOptions,
    job_ctx: &JobContext,
) -> Result<InstallReport, Error> {
    check_supported(version)?;
    let libraries = libraries::resolve(version, rule_ctx)?;
    let (index_item, index_path) = assets::index_item(version, paths)?;

    let mut download_options = DownloadOptions::new(paths, options.concurrency);
    download_options.verify = options.verify;
    download_options.stage = Stage::Preparing;
    let index_report = download(client, vec![index_item], &download_options, job_ctx).await?;

    let index = assets::read_index(index_path).await?;
    if index.is_old_layout() {
        return Err(later(&version.id));
    }
    let plan = plan::build(version, &libraries, &index, paths, client)?;
    download_options.stage = Stage::DownloadingGame;
    let report = download(client, plan.items, &download_options, job_ctx).await?;

    let total = DownloadReport {
        files_checked: index_report.files_checked + report.files_checked,
        files_downloaded: index_report.files_downloaded + report.files_downloaded,
        bytes_downloaded: index_report.bytes_downloaded + report.bytes_downloaded,
    };
    Ok(InstallReport {
        files_checked: total.files_checked,
        files_downloaded: total.files_downloaded,
        bytes_downloaded: total.bytes_downloaded,
        classpath: plan.classpath,
        natives: plan.natives,
        log_argument: plan.log_argument,
    })
}

/// Refuses one of Mojang's versions from before 1.7.10. A loader's file on top of a version is let
/// through: its time isn't the game's, and Forge's for 1.7.10 say 1960.
pub(crate) fn check_supported(version: &Version) -> Result<(), Error> {
    let (Some(kind), Some(time), None) =
        (&version.kind, &version.release_time, &version.inherits_from)
    else {
        return Ok(());
    };
    match VersionSupport::of(kind, time) {
        VersionSupport::Playable => Ok(()),
        VersionSupport::Never => Err(Error::new(
            ErrorKind::Unsupported,
            "Prism Rust plays Minecraft 1.7.10 and newer.",
        )),
    }
}

fn later(id: &str) -> Error {
    Error::new(
        ErrorKind::Unsupported,
        format!("Minecraft {id} comes in a later update of Prism Rust."),
    )
}

/// A path written with `/` in a version file, as this system writes it. One that could leave the
/// folder it is joined to is refused.
fn relative(path: &str) -> Result<PathBuf, Error> {
    let parts: Vec<&str> = path.split('/').collect();
    let unsafe_part = |part: &&str| {
        matches!(*part, "" | "." | "..") || part.contains(['\\', ':']) || part.contains('\0')
    };
    if parts.iter().any(unsafe_part) {
        return Err(Error::new(
            ErrorKind::Corrupted,
            format!("{path:?} isn't a path a game file can have"),
        ));
    }
    Ok(parts.iter().collect())
}

/// An id that names one file or folder.
fn file_name(id: &str) -> Result<PathBuf, Error> {
    if id.contains('/') {
        return Err(Error::new(
            ErrorKind::Corrupted,
            format!("{id:?} isn't a file name"),
        ));
    }
    relative(id)
}

/// The download of a file a version lists, which Mojang always gives with a URL.
fn item(file: &RemoteFile, dest: PathBuf) -> Result<DownloadItem, Error> {
    let Some(url) = file.url.clone() else {
        let dest = dest.display();
        return Err(Error::new(
            ErrorKind::Other,
            format!("the version lists no URL for {dest}"),
        ));
    };
    Ok(DownloadItem::new(vec![url], dest)
        .size(file.size)
        .hash(file.sha1))
}

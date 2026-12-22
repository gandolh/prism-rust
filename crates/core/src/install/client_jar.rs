//! The game's own jar, at `versions/<id>/<id>.jar`.

use std::path::PathBuf;

use super::{file_name, item as download_item};
use crate::error::{Error, ErrorKind};
use crate::meta::version::Version;
use crate::net::download::DownloadItem;
use crate::paths::DataPaths;

/// The download and where it lands.
pub fn item(version: &Version, paths: &DataPaths) -> Result<(DownloadItem, PathBuf), Error> {
    let id = &version.id;
    let Some(file) = &version.downloads.client else {
        return Err(Error::new(
            ErrorKind::Other,
            format!("Minecraft {id} lists no client jar"),
        ));
    };
    file_name(id)?;
    let dest = paths.versions().join(id).join(format!("{id}.jar"));
    Ok((download_item(file, dest.clone())?, dest))
}

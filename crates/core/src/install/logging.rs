//! Mojang's logging config, which closes Log4Shell in the versions that list an affected log4j.

use super::{file_name, item as download_item};
use crate::error::Error;
use crate::meta::version::Version;
use crate::net::download::DownloadItem;
use crate::paths::DataPaths;

/// The download into `assets/log_configs/<id>`, and the Java argument with its path filled in.
/// `None` when the version lists no config.
pub fn item(version: &Version, paths: &DataPaths) -> Result<Option<(DownloadItem, String)>, Error> {
    let Some(config) = &version.logging.client else {
        return Ok(None);
    };
    let dest = paths
        .assets()
        .join("log_configs")
        .join(file_name(&config.file.id)?);
    let argument = config.argument.replace("${path}", &dest.to_string_lossy());
    Ok(Some((download_item(&config.file.file, dest)?, argument)))
}

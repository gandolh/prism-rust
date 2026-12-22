//! The sounds, languages and other files the game reads by name: an index that lists them, and the
//! objects themselves, stored under their hash.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde::Deserialize;

use super::{file_name, item};
use crate::error::{Error, ErrorKind};
use crate::meta::version::Version;
use crate::net::client::Client;
use crate::net::download::{DownloadItem, Hash};
use crate::paths::DataPaths;

#[derive(Debug, Deserialize)]
pub struct AssetList {
    /// From the object's name in the game, such as `icons/icon_16x16.png`.
    objects: BTreeMap<String, Object>,
    #[serde(rename = "virtual", default)]
    is_virtual: bool,
    #[serde(default)]
    map_to_resources: bool,
}

#[derive(Debug, Deserialize)]
struct Object {
    hash: String,
    size: u64,
}

impl AssetList {
    /// The layouts from before 1.7.3, which want the objects copied out under their names.
    pub fn is_old_layout(&self) -> bool {
        self.is_virtual || self.map_to_resources
    }
}

/// The index's download and where it lands, `assets/indexes/<id>.json`.
pub fn index_item(version: &Version, paths: &DataPaths) -> Result<(DownloadItem, PathBuf), Error> {
    let Some(index) = &version.asset_index else {
        let id = &version.id;
        return Err(Error::new(
            ErrorKind::Other,
            format!("Minecraft {id} lists no asset index"),
        ));
    };
    file_name(&index.id)?;
    let name = format!("{}.json", index.id);
    let dest = paths.assets().join("indexes").join(name);
    Ok((item(&index.file, dest.clone())?, dest))
}

/// Reads an index that the download engine has checked.
pub async fn read_index(path: PathBuf) -> Result<AssetList, Error> {
    let read = tokio::task::spawn_blocking(move || {
        let bytes = fs::read(&path).map_err(|err| Error::io(&path, err))?;
        // The right bytes, so whatever is wrong with them isn't damage.
        serde_json::from_slice(&bytes).map_err(|err| {
            Error::new(ErrorKind::Other, path.display().to_string()).with_source(err)
        })
    });
    read.await.map_err(|err| {
        Error::new(ErrorKind::Other, "reading the asset index stopped").with_source(err)
    })?
}

/// One download per object, to `assets/objects/<first two hex>/<hash>`. Names that share a hash
/// share the file, which the engine takes once.
pub fn object_items(
    list: &AssetList,
    paths: &DataPaths,
    client: &Client,
) -> Result<Vec<DownloadItem>, Error> {
    let folder = paths.assets().join("objects");
    let base = &client.endpoints().resources;
    list.objects
        .iter()
        .map(|(name, object)| {
            let damaged = || {
                Error::new(
                    ErrorKind::Other,
                    format!("the asset index gives {name} a hash that is none"),
                )
            };
            let hash = Hash::from_hex(&object.hash)
                .filter(|hash| matches!(hash, Hash::Sha1(_)))
                .ok_or_else(damaged)?;
            // The hash's own spelling, so the path and the URL are lowercase and safe.
            let hex = hash.to_string();
            let (start, _) = hex.split_at(2);
            let url = base
                .join(&format!("{start}/{hex}"))
                .map_err(|err| damaged().with_source(err))?;
            let dest = folder.join(start).join(&hex);
            Ok(DownloadItem::new(vec![url], dest)
                .size(object.size)
                .hash(hash))
        })
        .collect()
}

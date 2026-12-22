//! Every file of one version, as one list for the download engine.

use std::path::PathBuf;

use super::assets::{self, AssetList};
use super::libraries::{LibraryFile, ResolvedLibraries};
use super::natives::NativeArchive;
use super::{client_jar, logging, relative};
use crate::error::Error;
use crate::meta::version::Version;
use crate::net::client::Client;
use crate::net::download::DownloadItem;
use crate::paths::DataPaths;

#[derive(Debug)]
pub struct Plan {
    pub items: Vec<DownloadItem>,
    /// The libraries in their order, then the client jar.
    pub classpath: Vec<PathBuf>,
    pub natives: Vec<NativeArchive>,
    pub log_argument: Option<String>,
}

pub fn build(
    version: &Version,
    libraries: &ResolvedLibraries,
    index: &AssetList,
    paths: &DataPaths,
    client: &Client,
) -> Result<Plan, Error> {
    let mut items = Vec::new();
    let (jar, jar_path) = client_jar::item(version, paths)?;
    items.push(jar);

    let folder = paths.libraries();
    let mut place = |file: &LibraryFile| -> Result<PathBuf, Error> {
        let dest = folder.join(relative(&file.path)?);
        // Without a URL it is a jar that a loader's installer makes, and there is nothing to get.
        if let Some(url) = &file.url {
            let item = DownloadItem::new(vec![url.clone()], &dest);
            items.push(item.size(file.size).hash(file.sha1));
        }
        Ok(dest)
    };
    let mut classpath = Vec::with_capacity(libraries.classpath.len() + 1);
    for file in &libraries.classpath {
        classpath.push(place(file)?);
    }
    let mut natives = Vec::with_capacity(libraries.natives.len());
    for jar in &libraries.natives {
        natives.push(NativeArchive {
            path: place(&jar.file)?,
            exclude: jar.exclude.clone(),
        });
    }
    classpath.push(jar_path);

    items.extend(assets::object_items(index, paths, client)?);
    let log_argument = match logging::item(version, paths)? {
        Some((item, argument)) => {
            items.push(item);
            Some(argument)
        }
        None => None,
    };
    Ok(Plan {
        items,
        classpath,
        natives,
        log_argument,
    })
}

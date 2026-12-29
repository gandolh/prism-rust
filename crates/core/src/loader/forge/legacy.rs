//! `install_profile.json` without a `spec`: Forge for 1.7.10 to 1.12.1, and for 1.12.2 up to build
//! 2847. It holds the loader's version file itself, as `versionInfo`. There is no program to run: this
//! Forge changes the game while it starts.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{Value, json};

use super::installer::{
    InstallProfile, PROFILE, Sources, artifact_path, inside, library_named, open, put_copy,
    sha1_in, sha1_of,
};
use crate::endpoints::Endpoints;
use crate::error::{Error, ErrorKind};
use crate::fs::remove_retry;
use crate::install::libraries::{LibraryFile, from_name};
use crate::meta::cache::blocking;
use crate::net::Url;
use crate::net::client::Client;
use crate::net::download::{DownloadItem, DownloadOptions, Hash, download};
use crate::task::JobContext;

/// What only this kind of installer says.
#[derive(Debug)]
pub(super) struct Legacy {
    /// The loader's version file.
    pub(super) version_text: Vec<u8>,
    /// The entry of the installer that is Forge's own jar.
    jar: String,
    /// Where that jar is when the installer lacks it.
    universal: Option<Url>,
    /// By a library's place in the libraries folder. A file is right with any of its checksums, and
    /// some libraries have none.
    checksums: BTreeMap<String, Vec<Hash>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    install: Install,
    version_info: Value,
    #[serde(default)]
    optionals: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Install {
    /// The version of the game.
    minecraft: String,
    /// Forge's own jar, under the name it has among the libraries.
    path: String,
    file_path: String,
}

pub(super) fn is_legacy(profile: &Value) -> bool {
    profile["install"].is_object() && profile["versionInfo"].is_object()
}

/// For a profile that [`is_legacy`].
pub(super) fn parse(profile: Value) -> Result<InstallProfile, Error> {
    let damaged = |err| Error::new(ErrorKind::Corrupted, PROFILE).with_source(err);
    let Listed {
        install,
        mut version_info,
        optionals,
    } = Listed::deserialize(profile).map_err(damaged)?;
    if !optionals.is_empty() {
        return Err(Error::new(
            ErrorKind::Unsupported,
            "This Forge version has optional parts Prism Rust can't install.",
        ));
    }
    let mut checksums = BTreeMap::new();
    let libraries = version_info["libraries"].as_array_mut();
    for library in libraries.into_iter().flatten() {
        // One without a name is refused with the rest of the version file.
        let Some(name) = library["name"].as_str() else {
            continue;
        };
        let path = artifact_path(name)?;
        if name == install.path {
            // The server doesn't have it under this name, so nothing may ask for it there.
            library["downloads"] = json!({"artifact": {"path": path, "url": ""}});
            continue;
        }
        let listed = library["checksums"].as_array().into_iter().flatten();
        let listed: Option<Vec<Hash>> = listed.map(|sha1| sha1_in(sha1.as_str()?)).collect();
        let listed = listed.ok_or_else(|| {
            let what = format!("the checksums of {name} in {PROFILE}");
            Error::new(ErrorKind::Corrupted, what)
        })?;
        if !listed.is_empty() {
            checksums.insert(path, listed);
        }
    }
    let mut universal = library_named(&format!("{}:universal", install.path));
    universal.url = Some(Endpoints::live()?.forge_maven);
    Ok(InstallProfile {
        minecraft: install.minecraft,
        json: PROFILE.to_owned(),
        libraries: Vec::new(),
        data: BTreeMap::new(),
        processors: Vec::new(),
        legacy: Some(Arc::new(Legacy {
            version_text: version_info.to_string().into_bytes(),
            jar: install.file_path,
            universal: from_name(&universal, None)?.url,
            checksums,
        })),
    })
}

impl Legacy {
    /// Puts Forge's jar and the other libraries in the folder.
    pub(super) async fn put(
        self: &Arc<Self>,
        installer: &Path,
        files: Vec<LibraryFile>,
        folder: &Path,
        client: &Client,
        options: &DownloadOptions,
        job_ctx: &JobContext,
    ) -> Result<Sources, Error> {
        let brought = files.iter().map(|file| inside(folder, &file.path));
        let brought = brought.collect();
        let (this, installer, place) = (Arc::clone(self), installer.to_owned(), folder.to_owned());
        let wanted = blocking(move || this.wanted(&installer, files, &place)).await?;
        // The engine takes one checksum a file, so they arrive without any.
        let items = wanted.iter().filter_map(|file| {
            let url = file.url.clone()?;
            Some(DownloadItem::new(vec![url], inside(folder, &file.path)))
        });
        download(client, items.collect(), options, job_ctx).await?;
        let (this, place) = (Arc::clone(self), folder.to_owned());
        blocking(move || {
            for file in &wanted {
                if this.check(file, &place)? == Some(false) {
                    let what = format!("{} has none of its checksums", file.path);
                    return Err(Error::new(ErrorKind::Corrupted, what));
                }
            }
            Ok(())
        })
        .await?;
        Ok(Sources {
            brought,
            unlisted: Vec::new(),
        })
    }

    /// The files the engine has to look at, after Forge's jar came out of the installer.
    fn wanted(
        &self,
        installer: &Path,
        files: Vec<LibraryFile>,
        folder: &Path,
    ) -> Result<Vec<LibraryFile>, Error> {
        let mut jar = open(installer)?;
        let mut wanted = Vec::with_capacity(files.len());
        for mut file in files {
            if file.url.is_none() {
                if put_copy(&mut jar, installer, &self.jar, &file, folder)? {
                    continue;
                }
                file.url.clone_from(&self.universal);
            }
            let is_there = inside(folder, &file.path).is_file();
            if !is_there || self.check(&file, folder)? != Some(true) {
                wanted.push(file);
            }
        }
        Ok(wanted)
    }

    /// Whether the file has one of its checksums, if it has any. One that has none of them is deleted,
    /// because the engine would keep it.
    fn check(&self, file: &LibraryFile, folder: &Path) -> Result<Option<bool>, Error> {
        let Some(checksums) = self.checksums.get(&file.path) else {
            return Ok(None);
        };
        let place = inside(folder, &file.path);
        let is_right = checksums.contains(&sha1_of(&place)?);
        if !is_right {
            remove_retry(&place)?;
        }
        Ok(Some(is_right))
    }
}

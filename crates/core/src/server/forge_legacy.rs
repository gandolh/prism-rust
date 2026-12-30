//! Servers with Forge for 1.7.10 to 1.16.5. Both kinds of their installers start from a jar in the
//! server's own folder, which finds the libraries and Mojang's jar by the names written in it.
//!
//! `spec: 0` brings that jar along, and has programs to run, except in the last builds for 1.12.2. The
//! oldest kind has none, and lists with `serverreq` which of its libraries a server needs.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::Start;
use super::forge::{PROFILE, Plan, entry, lacks, own_jar};
use super::store::blocking;
use crate::error::{Error, ErrorKind};
use crate::loader::forge::installer::Installer;

/// What an installer of either kind says about a server.
#[derive(Deserialize)]
struct Lists {
    /// None in the oldest kind.
    spec: Option<u64>,
    /// `spec: 0`: the Maven name of the jar that starts the server.
    path: Option<String>,
    /// The oldest kind.
    install: Option<Install>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Install {
    /// Forge's jar: its entry in the installer, and its name in the server's folder.
    file_path: String,
}

/// The loader's version file of the oldest kind, as far as a server asks.
#[derive(Deserialize)]
struct VersionInfo {
    libraries: Vec<Listed>,
}

#[derive(Deserialize)]
struct Listed {
    name: String,
    #[serde(default)]
    serverreq: bool,
}

/// What the install does, and the installer to do it with: of the oldest kind, with the libraries of a
/// server alone.
pub(super) async fn prepare(installer: Arc<Installer>) -> Result<(Arc<Installer>, Plan), Error> {
    blocking(move || {
        let file = &installer.file;
        let lists = entry(file, PROFILE)?.ok_or_else(|| lacks(file, PROFILE))?;
        let lists: Lists = read(&lists)?;
        let plan = plan(&lists, &installer.profile.minecraft)?;
        if lists.spec.is_some() {
            return Ok((installer, plan));
        }
        let wanted = server_libraries(&installer.version_text)?;
        let mut installer = Arc::into_inner(installer)
            .ok_or_else(|| Error::new(ErrorKind::Other, "the installer is in use"))?;
        let libraries = &mut installer.version.libraries;
        libraries.retain(|library| wanted.contains(&library.name));
        Ok((Arc::new(installer), plan))
    })
    .await
}

fn read<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, Error> {
    serde_json::from_slice(bytes)
        .map_err(|err| Error::new(ErrorKind::Corrupted, PROFILE).with_source(err))
}

fn plan(lists: &Lists, minecraft: &str) -> Result<Plan, Error> {
    let damaged = |what: String| Error::new(ErrorKind::Corrupted, what);
    let (from, to) = match (lists.spec, &lists.path, &lists.install) {
        (Some(_), Some(path), _) => own_jar(path)?,
        (None, _, Some(install)) => {
            let name = &install.file_path;
            // A name in the folder itself, and none of the player's files.
            if !name.ends_with(".jar") || name.contains(['/', '\\', ':']) {
                return Err(damaged(format!("the installer writes to {name}")));
            }
            (name.clone(), name.clone())
        }
        _ => return Err(damaged(format!("{PROFILE} names no jar for a server"))),
    };
    Ok(Plan {
        // The jar that starts the server looks for this name, and no other.
        game_jar: format!("minecraft_server.{minecraft}.jar"),
        start: Start::Jar(to.clone()),
        own_jar: Some((from, to)),
        extracted: Vec::new(),
        args_file: None,
    })
}

/// The names of the libraries of the oldest kind that a server needs.
fn server_libraries(version_info: &[u8]) -> Result<BTreeSet<String>, Error> {
    let version: VersionInfo = read(version_info)?;
    let wanted = version.libraries.into_iter().filter(|one| one.serverreq);
    Ok(wanted.map(|library| library.name).collect())
}

#[cfg(test)]
mod tests;

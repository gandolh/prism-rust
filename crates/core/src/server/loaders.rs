//! Servers with Fabric or Quilt: what each one starts from, and putting that in the server's folder.

use std::fs::{self, File};
use std::io::{self, Cursor, Read as _, Write as _};
use std::path::Path;

use reqwest::{Method, StatusCode};
use serde::Deserialize;
use serde_json::Value;
use sysinfo::{MemoryRefreshKind, RefreshKind, System};
use zip::write::SimpleFileOptions;
use zip::{DateTime, ZipArchive, ZipWriter};

use super::model::{DEFAULT_MEMORY_MB, LOADER_MEMORY_MB, Server};
use super::properties::Properties;
use super::store::blocking;
use crate::error::{Error, ErrorKind};
use crate::fs::{remove_retry, write_atomic};
use crate::install::libraries;
use crate::installation::memory::{automatic_memory_mb, total_memory_mb};
use crate::loader::{LoaderKind, LoaderSupport, Side, support};
use crate::meta::cache::{CachedJson, read_saved};
use crate::meta::manifest::{ManifestEntry, VersionManifest, is_storable};
use crate::meta::version::Library;
use crate::net::Url;
use crate::net::client::{Client, kind_of};
use crate::net::download::{DownloadItem, DownloadOptions, Hash, download};
use crate::paths::DataPaths;
use crate::settings::Settings;
use crate::task::{JobContext, Stage};

const VANILLA_JAR: &str = "server.jar";
const FABRIC_JAR: &str = "fabric-server-launch.jar";
const QUILT_JAR: &str = "quilt-server-launch.jar";
/// In Fabric's jar: the versions it was made for.
const FABRICS_VERSIONS: &str = "install.properties";
const MANIFEST: &str = "META-INF/MANIFEST.MF";
/// Of a manifest's line, without its end.
const LONGEST_LINE: usize = 72;
/// The first loader with a server of this kind.
const OLDEST_FABRIC: [u32; 2] = [0, 12];

/// What a start gives to Java.
pub(super) fn start_jar(server: &Server) -> &'static str {
    match server.loader() {
        Some((LoaderKind::Fabric, _)) => FABRIC_JAR,
        Some((LoaderKind::Quilt, _)) => QUILT_JAR,
        _ => VANILLA_JAR,
    }
}

/// Where Mojang's jar goes, in the server's folder. The loader looks for it there.
pub(super) fn game_jar(server: &Server) -> String {
    match server.loader() {
        Some((LoaderKind::Fabric, _)) => {
            format!(".fabric/server/{}-server.jar", server.minecraft())
        }
        _ => VANILLA_JAR.to_owned(),
    }
}

/// Why this build makes no server with this loader. The one copy of these words, for the app and the
/// dev CLI.
pub fn not_yet(kind: LoaderKind, game: &str) -> Error {
    let name = kind.name();
    let words =
        format!("This version of Prism Rust can't make {name} servers for Minecraft {game} yet.");
    Error::new(ErrorKind::Unsupported, words)
}

/// Whether this build makes a server of this version of the game with this loader.
pub fn check_loader(kind: LoaderKind, version: &str, game: &ManifestEntry) -> Result<(), Error> {
    if support(kind, Side::Server, game) == LoaderSupport::NotYet {
        return Err(not_yet(kind, &game.id));
    }
    check_version(kind, version)
}

pub(super) fn check_version(kind: LoaderKind, version: &str) -> Result<(), Error> {
    if !is_storable(version) {
        let words = format!("{version} isn't a version of {}.", kind.name());
        return Err(Error::new(ErrorKind::Invalid, words));
    }
    let mut numbers = version
        .split(['.', '-', '+'])
        .map_while(|part| part.parse().ok());
    let number = [numbers.next(), numbers.next()].map(Option::unwrap_or_default);
    if kind == LoaderKind::Fabric && number < OLDEST_FABRIC {
        let words = "Fabric servers need Fabric Loader 0.12 or newer. Pick a newer loader version.";
        return Err(Error::new(ErrorKind::Unsupported, words));
    }
    Ok(())
}

/// Before anything of a new server is downloaded.
pub(super) async fn check(
    server: &Server,
    client: &Client,
    paths: &DataPaths,
) -> Result<(), Error> {
    let Some((kind, version)) = server.loader() else {
        return Ok(());
    };
    let manifest = VersionManifest::load(client, paths).await?;
    check_loader(kind, version, manifest.find(server.minecraft())?)
}

/// Makes what the server's loader starts from be there and right. What is there already is only
/// checked, with no network.
pub(super) async fn prepare(
    server: &Server,
    folder: &Path,
    paths: &DataPaths,
    client: &Client,
    ctx: &JobContext,
) -> Result<(), Error> {
    let Some((kind, version)) = server.loader() else {
        return Ok(());
    };
    check_version(kind, version)?;
    let game = server.minecraft();
    let work = async {
        match kind {
            LoaderKind::Fabric => {
                prepare_fabric_server(version, game, folder, paths, client, ctx).await
            }
            LoaderKind::Quilt => {
                prepare_quilt_server(version, game, folder, paths, client, ctx).await
            }
            // `forge` makes these, and nothing comes here for one.
            LoaderKind::Forge | LoaderKind::NeoForge => Err(not_yet(kind, game)),
        }
    };
    let done = ctx.cancel.run_until_cancelled(work).await;
    done.unwrap_or_else(|| Err(Error::new(ErrorKind::Cancelled, "a loader's server")))
}

/// Fabric's server has a jar ready for each version of the loader and the game. It brings the loader's
/// libraries by itself at the first start.
async fn prepare_fabric_server(
    version: &str,
    game: &str,
    folder: &Path,
    paths: &DataPaths,
    client: &Client,
    ctx: &JobContext,
) -> Result<(), Error> {
    #[derive(Deserialize)]
    struct Installer {
        version: String,
        stable: bool,
    }
    let jar = folder.join(FABRIC_JAR);
    let is_right = || {
        let (jar, version, game) = (jar.clone(), version.to_owned(), game.to_owned());
        blocking(move || {
            let is_right = is_fabrics_jar(&jar, &version, &game)?;
            if !is_right && jar.exists() {
                // Nothing says what its hash should be, so the download would take it for right.
                remove_retry(&jar)?;
            }
            Ok(is_right)
        })
    };
    if is_right().await? {
        return Ok(());
    }
    let name = LoaderKind::Fabric.name();
    let server = &client.endpoints().fabric_meta;
    let list = CachedJson::new(
        paths.meta().join("fabric-installers.json"),
        address(server, &["v2", "versions", "installer"])?,
    );
    let installers: Vec<Installer> = list.load(client).await?;
    // The newest first.
    let installer = installers.iter().find(|one| one.stable);
    let installer = installer
        .or(installers.first())
        .ok_or_else(|| damaged(name))?;
    let parts = [
        "v2",
        "versions",
        "loader",
        game,
        version,
        &installer.version,
        "server",
        "jar",
    ];
    let item = DownloadItem::new(vec![address(server, &parts)?], &jar);
    let mut options = DownloadOptions::new(paths, 1);
    options.stage = Stage::InstallingLoader(name);
    download(client, vec![item], &options, ctx).await?;
    if is_right().await? {
        Ok(())
    } else {
        Err(damaged(name))
    }
}

/// Whether the jar is whole and made for these versions.
fn is_fabrics_jar(jar: &Path, version: &str, game: &str) -> Result<bool, Error> {
    let opened = match File::open(jar) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
        opened => opened.map_err(|err| Error::io(jar, err))?,
    };
    let Ok(mut archive) = ZipArchive::new(opened) else {
        return Ok(false);
    };
    for place in 0..archive.len() {
        // The archive has a sum for each of its files.
        let entry = archive.by_index(place);
        if entry.is_err()
            || entry.is_ok_and(|mut entry| io::copy(&mut entry, &mut io::sink()).is_err())
        {
            return Ok(false);
        }
    }
    let mut text = Vec::new();
    if let Ok(mut entry) = archive.by_name(FABRICS_VERSIONS)
        && entry.read_to_end(&mut text).is_err()
    {
        return Ok(false);
    }
    let made_for = Properties::parse(&text);
    Ok(made_for.get("fabric-loader-version") == Some(version)
        && made_for.get("game-version") == Some(game))
}

/// What Quilt's server says about a server.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QuiltServer {
    inherits_from: String,
    launcher_main_class: String,
    libraries: Vec<Library>,
}

/// Quilt has no jar ready. It says what goes in one, and which libraries the server needs.
async fn prepare_quilt_server(
    version: &str,
    game: &str,
    folder: &Path,
    paths: &DataPaths,
    client: &Client,
    ctx: &JobContext,
) -> Result<(), Error> {
    let name = LoaderKind::Quilt.name();
    if !is_storable(game) {
        return Err(damaged(name));
    }
    let file = paths.meta().join("quilt-loader");
    let file = file.join(format!("server-{game}-{version}.json"));
    let on_disk = file.clone();
    let saved = blocking(move || read_saved::<QuiltServer>(&on_disk)).await?;
    let is_whole = |server: &QuiltServer| server.libraries.iter().all(|one| one.sha1.is_some());
    let server = match saved.map(|saved| saved.value).filter(is_whole) {
        Some(server) => server,
        None => {
            ctx.start_stage(Stage::InstallingLoader(name), 0, 0);
            let (text, server) = fetch_quilt_server(version, game, client).await?;
            blocking(move || {
                if let Some(folder) = file.parent() {
                    fs::create_dir_all(folder).map_err(|err| Error::io(folder, err))?;
                }
                write_atomic(&file, text.as_bytes())
            })
            .await?;
            server
        }
    };
    let (mut items, mut class_path) = (Vec::new(), Vec::new());
    for library in &server.libraries {
        let file = libraries::from_name(library, None)?;
        let place = format!("libraries/{}", file.path);
        let url = file.url.ok_or_else(|| damaged(name))?;
        items.push(DownloadItem::new(vec![url], folder.join(&place)).hash(file.sha1));
        class_path.push(place);
    }
    let mut options = DownloadOptions::new(paths, 4);
    options.stage = Stage::InstallingLoader(name);
    download(client, items, &options, ctx).await?;
    let jar = launch_jar(&server.launcher_main_class, &class_path)?;
    let place = folder.join(QUILT_JAR);
    blocking(move || {
        if fs::read(&place).is_ok_and(|there| there == jar) {
            return Ok(());
        }
        write_atomic(&place, &jar)
    })
    .await
}

/// With a hash for every library: the one its repository keeps beside the jar, where Quilt says none.
async fn fetch_quilt_server(
    version: &str,
    game: &str,
    client: &Client,
) -> Result<(String, QuiltServer), Error> {
    let name = LoaderKind::Quilt.name();
    let parts = ["v3", "versions", "loader", game, version, "server", "json"];
    let url = address(&client.endpoints().quilt_meta, &parts)?;
    // Quilt lists versions that it doesn't have this of.
    let bytes = fetch(client, &url).await?.ok_or_else(|| {
        let words = format!(
            "{name}'s server doesn't have {name} {version} for Minecraft {game}. Pick another {name} \
             version."
        );
        Error::new(ErrorKind::Unsupported, words)
    })?;
    let read = |err| damaged(name).with_source(err);
    let mut text: Value = serde_json::from_slice(&bytes).map_err(read)?;
    let mut server = QuiltServer::deserialize(&text).map_err(read)?;
    if server.inherits_from != game {
        return Err(damaged(name));
    }
    for (place, library) in server.libraries.iter_mut().enumerate() {
        if library.sha1.is_some() {
            continue;
        }
        let file = libraries::from_name(library, None)?;
        let mut url = file.url.ok_or_else(|| damaged(name))?;
        url.set_path(&format!("{}.sha1", url.path()));
        let sum = fetch(client, &url).await?.unwrap_or_default();
        // Some tools write the file's name after it.
        let sum = String::from_utf8_lossy(&sum);
        let sha1 = sum.split_whitespace().next().and_then(Hash::from_hex);
        let sha1 = sha1.filter(|sha1| matches!(sha1, Hash::Sha1(_)));
        let sha1 = sha1.ok_or_else(|| {
            let words = format!(
                "{name}'s server didn't give a checksum for {}. Try again later.",
                library.name
            );
            Error::new(ErrorKind::Unsupported, words)
        })?;
        text["libraries"][place]["sha1"] = sha1.to_string().into();
        library.sha1 = Some(sha1);
    }
    Ok((text.to_string(), server))
}

/// `None` when the server has no such thing.
async fn fetch(client: &Client, url: &Url) -> Result<Option<Vec<u8>>, Error> {
    let answer = client.send(client.request(Method::GET, url)?).await?;
    let status = answer.status();
    if matches!(status, StatusCode::BAD_REQUEST | StatusCode::NOT_FOUND) {
        return Ok(None);
    }
    if !status.is_success() {
        let context = format!("{url} answered {status}");
        return Err(Error::new(ErrorKind::ServerDown, context));
    }
    let bytes = answer.bytes().await;
    let bytes = bytes.map_err(|err| Error::new(kind_of(&err), url.as_str()).with_source(err))?;
    Ok(Some(bytes.to_vec()))
}

fn address(server: &Url, parts: &[&str]) -> Result<Url, Error> {
    let mut url = server.clone();
    let no_path = |()| Error::new(ErrorKind::Other, "a loader's server has no paths");
    url.path_segments_mut()
        .map_err(no_path)?
        .pop_if_empty()
        .extend(parts);
    Ok(url)
}

fn damaged(name: &str) -> Error {
    let words = format!("{name}'s server sent something Prism Rust can't use. Try again later.");
    Error::new(ErrorKind::Unsupported, words)
}

/// A jar with nothing in it but where the libraries are and what to start of them.
fn launch_jar(main_class: &str, class_path: &[String]) -> Result<Vec<u8>, Error> {
    // One of these would end the entry, or the line.
    let breaks = |text: &String| text.contains(char::is_whitespace);
    if breaks(&main_class.to_owned()) || class_path.iter().any(breaks) {
        return Err(damaged(LoaderKind::Quilt.name()));
    }
    let write = || {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        // Without the time of this start, so the same libraries give the same file.
        let options = SimpleFileOptions::default().last_modified_time(DateTime::default());
        zip.start_file(MANIFEST, options)?;
        zip.write_all(&manifest(main_class, class_path))?;
        zip.finish()
    };
    let written =
        write().map_err(|err| Error::new(ErrorKind::Other, QUILT_JAR).with_source(err))?;
    Ok(written.into_inner())
}

/// Java takes no line of more than 72 bytes: the rest of one goes on the next, after a space.
fn manifest(main_class: &str, class_path: &[String]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for line in [
        "Manifest-Version: 1.0".to_owned(),
        format!("Main-Class: {main_class}"),
        format!("Class-Path: {}", class_path.join(" ")),
    ] {
        let (first, mut rest) = line.as_bytes().split_at(line.len().min(LONGEST_LINE));
        bytes.extend(first);
        while !rest.is_empty() {
            let (next, after) = rest.split_at(rest.len().min(LONGEST_LINE - 1));
            bytes.extend(b"\r\n ");
            bytes.extend(next);
            rest = after;
        }
        bytes.extend(b"\r\n");
    }
    bytes.extend(b"\r\n");
    bytes
}

/// What a start gives the server, in MiB: what the player chose, or else what [`usual_memory_mb`]
/// says for a server with a loader. Blocks.
pub(super) fn memory_for(server: &Server, paths: &DataPaths) -> Result<u32, Error> {
    if server.memory_mb.is_some() || server.loader().is_none() {
        return Ok(server.memory());
    }
    let game = Settings::load(paths)?.settings.default_memory_mb;
    let game = game.unwrap_or_else(|| automatic_memory_mb(total_memory_mb()));
    let ram = MemoryRefreshKind::nothing().with_ram();
    let system = System::new_with_specifics(RefreshKind::nothing().with_memory(ram));
    let free = system.map_or(0, |system| system.available_memory()) / (1024 * 1024);
    Ok(usual_memory_mb(
        u32::try_from(free).unwrap_or(u32::MAX),
        game,
    ))
}

/// 4 GB, or what the game leaves of the free memory when that is less: both run on this computer. A
/// server without a loader starts with 2 GB, and one with mods can't do with less.
fn usual_memory_mb(free_mb: u32, game_mb: u32) -> u32 {
    let left = free_mb.saturating_sub(game_mb);
    left.clamp(DEFAULT_MEMORY_MB, LOADER_MEMORY_MB)
}

#[cfg(test)]
mod tests;

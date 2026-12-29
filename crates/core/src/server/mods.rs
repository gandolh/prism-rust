//! Which mods may run on a server, and filling a new one from an installation or a modpack. Nothing is
//! taken away from where it was: a mod is copied, or it is named with the reason why not.

mod folder;

use std::cell::RefCell;
use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;
use sha2::{Digest, Sha512};
use zip::ZipArchive;

use super::loaders::check_loader;
use super::model::Server;
use super::properties::{self, ONLINE_MODE};
use super::store::{blocking, read_properties, write_properties};
use crate::error::{Error, ErrorKind};
use crate::fs::remove_retry;
use crate::loader::{Side, accepted_mod_loaders};
use crate::meta::manifest::VersionManifest;
use crate::modplatform::modrinth::{
    Choices, HashAlgo, Modrinth, PackPlan, Version, copy_overrides, is_never_changed, place_in,
    playable, read_index, read_index_for,
};
use crate::mods::{Fit, ModInfo};
use crate::net::client::Client;
use crate::net::download::{DownloadItem, DownloadOptions, Hash, download};
use crate::paths::DataPaths;
use crate::task::{JobContext, Stage};
pub use folder::ServerMod;
use folder::{FOLDER, copy, files_in, is_on};

/// Modrinth's words for a version that does nothing on a server.
const FOR_PLAYERS: [&str; 3] = [
    "client_only",
    "singleplayer_only",
    "client_only_server_optional",
];
/// Its word for a version nobody has said anything about.
const NOT_SAID: &str = "unknown";
/// Real ones are a few kB.
const MOST_BYTES: u64 = 1024 * 1024;
/// What decides who gets in and who commands, and what the launcher keeps about the server. These are
/// the player's to say, so a modpack doesn't bring them.
const THE_PLAYERS: [&str; 7] = [
    "eula.txt",
    "server.toml",
    "server.toml.bak",
    "ops.json",
    "whitelist.json",
    "banned-players.json",
    "banned-ips.json",
];
/// The same for single settings: anybody could get in otherwise.
const KEPT_SAFE: [(&str, &str); 3] = [
    (ONLINE_MODE, "true"),
    ("enable-rcon", "false"),
    ("management-server-enabled", "false"),
];

/// Whether a mod runs on a server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerSide {
    Yes,
    /// It is for the game window alone.
    No,
    /// Nothing says it.
    Unknown,
}

impl ServerSide {
    /// Beside a mod in a server's list. The one copy of these words, for the app and the dev CLI.
    pub fn text(self) -> &'static str {
        match self {
            Self::Yes => "May run on a server",
            Self::No => "Only for the game window",
            Self::Unknown => "Can't tell if it runs on a server",
        }
    }
}

/// What a new server is filled with.
pub enum Source {
    Nothing,
    /// The mods in an installation's game folder.
    Installation {
        game_folder: PathBuf,
        modrinth: Arc<Modrinth>,
    },
    Pack(ServerPack, Choices),
}

/// What came of filling a server.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Notes {
    pub left_out: Vec<LeftOut>,
    /// The files that are on the server although nothing says that they run there.
    pub unsure: Vec<String>,
}

/// A file that isn't on the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftOut {
    pub file: String,
    pub why: Why,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// It is for the game window alone, and this is who says so.
    ForPlayers(SaidBy),
    /// It is made for these loaders, in [`ModInfo::fit_text`]'s words.
    Misfit(String),
    /// Only the player decides what it says.
    ThePlayers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaidBy {
    Modrinth,
    Mod,
    Pack,
}

impl Notes {
    /// The one copy of these words, for the app and the dev CLI.
    pub fn unsure_text(file: &str) -> String {
        format!("Prism Rust couldn't tell if {file} works on a server")
    }
}

impl Why {
    /// The one copy of these words, for the app and the dev CLI.
    pub fn text(&self) -> String {
        match self {
            Self::ForPlayers(SaidBy::Modrinth) => "Only for the game window, says Modrinth",
            Self::ForPlayers(SaidBy::Mod) => "Only for the game window, says the mod",
            Self::ForPlayers(SaidBy::Pack) => "Only for the game window, says the modpack",
            Self::Misfit(made_for) => made_for,
            Self::ThePlayers => "Yours to decide, not the modpack's",
        }
        .to_owned()
    }
}

/// Modrinth's word comes first, and then the jar's own.
pub fn server_side(
    jar: &Path,
    accepted: &[&str],
    modrinths: Option<&Version>,
) -> Result<ServerSide, Error> {
    match said_by_modrinth(modrinths) {
        ServerSide::Unknown => said_by_jar(jar, accepted),
        said => Ok(said),
    }
}

fn said_by_modrinth(version: Option<&Version>) -> ServerSide {
    match version.and_then(|version| version.environment.as_deref()) {
        None | Some(NOT_SAID) => ServerSide::Unknown,
        Some(says) if FOR_PLAYERS.contains(&says) => ServerSide::No,
        Some(_) => ServerSide::Yes,
    }
}

/// By the file that the first of these loaders reads. Forge's and NeoForge's say nothing that counts.
/// Blocks.
fn said_by_jar(jar: &Path, accepted: &[&str]) -> Result<ServerSide, Error> {
    let opened = File::open(jar).map_err(|err| Error::io(jar, err))?;
    let Ok(mut archive) = ZipArchive::new(opened) else {
        return Ok(ServerSide::Unknown);
    };
    for loader in accepted {
        let file = match *loader {
            "fabric" => "fabric.mod.json",
            "quilt" => "quilt.mod.json",
            _ => continue,
        };
        let Ok(entry) = archive.by_name(file) else {
            continue;
        };
        let mut bytes = Vec::new();
        if entry.take(MOST_BYTES).read_to_end(&mut bytes).is_err() {
            return Ok(ServerSide::Unknown);
        }
        // People write these by hand, with line breaks inside their texts.
        let text = String::from_utf8_lossy(&bytes).replace(char::is_control, " ");
        let Ok(says) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) else {
            return Ok(ServerSide::Unknown);
        };
        let says = if *loader == "quilt" {
            &says["minecraft"]["environment"]
        } else {
            &says["environment"]
        };
        return Ok(match says.as_str() {
            Some("client") => ServerSide::No,
            _ => ServerSide::Yes,
        });
    }
    Ok(ServerSide::Unknown)
}

/// Modrinth's names of the loaders whose mods run on the server. Empty without a loader.
fn accepted_by(server: &Server) -> &'static [&'static str] {
    let loader = server.loader();
    loader.map_or(&[], |(kind, _)| {
        accepted_mod_loaders(kind, server.minecraft())
    })
}

/// Blocks.
fn sha512(file: &Path) -> Result<String, Error> {
    let mut hasher = Sha512::new();
    let read = File::open(file).and_then(|mut file| {
        let mut buffer = vec![0; 256 * 1024];
        loop {
            match file.read(&mut buffer) {
                Ok(0) => return Ok(()),
                Ok(read) => hasher.update(&buffer[..read]),
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) => return Err(err),
            }
        }
    });
    read.map_err(|err| Error::io(file, err))?;
    Ok(Hash::Sha512(hasher.finalize().into()).to_string())
}

fn cancelled() -> Error {
    Error::new(ErrorKind::Cancelled, "making the server")
}

/// Puts `source`'s files into a new server's folder.
pub(super) async fn fill(
    source: &Source,
    server: &Server,
    folder: &Path,
    client: &Client,
    options: DownloadOptions,
    ctx: &JobContext,
) -> Result<Notes, Error> {
    match source {
        Source::Nothing => Ok(Notes::default()),
        Source::Installation {
            game_folder,
            modrinth,
        } => {
            let mods = game_folder.join(FOLDER);
            copy_from_installation(&mods, server, folder, modrinth, ctx).await
        }
        Source::Pack(pack, choices) => {
            copy_from_pack(pack, choices, server, folder, client, options, ctx).await
        }
    }
}

/// Copies the mods that are switched on, fit the server's loader and may run on a server.
async fn copy_from_installation(
    mods: &Path,
    server: &Server,
    folder: &Path,
    modrinth: &Modrinth,
    ctx: &JobContext,
) -> Result<Notes, Error> {
    let accepted = accepted_by(server);
    if accepted.is_empty() {
        return Ok(Notes::default());
    }
    ctx.start_stage(Stage::Preparing, 0, 0);
    let from = mods.to_owned();
    let look = move || {
        let mut notes = Notes::default();
        let mut jars = Vec::new();
        for file in files_in(&from)?.into_iter().filter(|file| is_on(file)) {
            let jar = from.join(&file);
            let about = ModInfo::read(&jar, accepted)?;
            if about.fit == Fit::No {
                let why = Why::Misfit(about.fit_text());
                notes.left_out.push(LeftOut { file, why });
            } else {
                jars.push((file, sha512(&jar)?));
            }
        }
        Ok((notes, jars))
    };
    let (mut notes, jars) = blocking(look).await?;
    let hashes: Vec<String> = jars.iter().map(|(_, hash)| hash.clone()).collect();
    let asked = modrinth.version_files(&hashes, HashAlgo::Sha512);
    let known = ctx.cancel.run_until_cancelled(asked).await;
    let known = known.ok_or_else(cancelled)??;
    let (from, to, ctx) = (mods.to_owned(), folder.join(FOLDER), ctx.clone());
    blocking(move || {
        ctx.start_stage(Stage::Preparing, jars.len() as u64, 0);
        for (file, hash) in jars {
            if ctx.cancel.is_cancelled() {
                return Err(cancelled());
            }
            let (jar, answer) = (from.join(&file), known.get(&hash));
            let said_by = match said_by_modrinth(answer) {
                ServerSide::Unknown => SaidBy::Mod,
                _ => SaidBy::Modrinth,
            };
            let side = server_side(&jar, accepted, answer)?;
            if side != ServerSide::No {
                copy(&jar, &to, &file)?;
            }
            notes.add(file, side, said_by);
            ctx.progress
                .send_modify(|progress| progress.files_done += 1);
        }
        Ok(notes)
    })
    .await
}

impl Notes {
    fn add(&mut self, file: String, side: ServerSide, said_by: SaidBy) {
        match side {
            ServerSide::Yes => {}
            ServerSide::No => {
                let why = Why::ForPlayers(said_by);
                self.left_out.push(LeftOut { file, why });
            }
            ServerSide::Unknown => self.unsure.push(file),
        }
    }
}

/// A modpack's file, as a server takes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerPack {
    /// Its files for a server, those the player chooses from apart.
    pub plan: PackPlan,
    file: PathBuf,
    /// What the pack itself keeps from a server.
    left_out: Vec<LeftOut>,
}

/// Reads an `.mrpack` file, and says whether this build makes a server of it. Downloads none of the
/// pack.
pub async fn read_pack(
    file: PathBuf,
    client: &Client,
    paths: &DataPaths,
) -> Result<ServerPack, Error> {
    let own = file.clone();
    let read = move || Ok((read_index_for(&own, Side::Server)?, read_index(&own)?));
    let (index, for_players) = blocking(read).await?;
    let manifest = VersionManifest::load(client, paths).await?;
    let game = playable(&manifest, &index.minecraft)?;
    if let Some((kind, version)) = &index.loader {
        check_loader(*kind, version, game)?;
    }
    let mut left_out = Vec::new();
    let mut leave_out = |path: &str, why| {
        let file = path.strip_prefix("mods/").unwrap_or(path).to_owned();
        left_out.push(LeftOut { file, why });
    };
    let on_servers: HashSet<&str> = index.files.iter().map(|file| &*file.path).collect();
    for file in &for_players.files {
        if !on_servers.contains(&*file.path) {
            leave_out(&file.path, Why::ForPlayers(SaidBy::Pack));
        }
    }
    let (files, players_own): (Vec<_>, Vec<_>) = index
        .files
        .into_iter()
        .partition(|file| !is_the_players(&file.path));
    for file in &players_own {
        leave_out(&file.path, Why::ThePlayers);
    }
    let (optional, files) = files.into_iter().partition(|file| file.optional);
    Ok(ServerPack {
        plan: PackPlan {
            name: index.name,
            minecraft: index.minecraft,
            loader: index.loader,
            files,
            optional,
        },
        file,
        left_out,
    })
}

/// In whatever letters: some systems don't tell them apart.
fn is_the_players(path: &str) -> bool {
    THE_PLAYERS.iter().any(|own| own.eq_ignore_ascii_case(path))
}

async fn copy_from_pack(
    pack: &ServerPack,
    choices: &Choices,
    server: &Server,
    folder: &Path,
    client: &Client,
    mut options: DownloadOptions,
    ctx: &JobContext,
) -> Result<Notes, Error> {
    let mut items = Vec::new();
    for file in pack.plan.wanted(choices)? {
        let item = DownloadItem::new(file.urls, place_in(folder, &file.path)?)
            .size(file.size)
            .hash(file.sha512)
            .use_files_cache(is_never_changed(&file.path));
        items.push(item);
    }
    options.stage = Stage::Downloading;
    let downloaded = download(client, items, &options, ctx).await;
    downloaded.map_err(|err| pack.plan.name_the_damaged(err))?;

    let accepted = accepted_by(server);
    let mut notes = Notes {
        left_out: pack.left_out.clone(),
        unsure: Vec::new(),
    };
    let (file, folder, ctx) = (pack.file.clone(), folder.to_owned(), ctx.clone());
    blocking(move || {
        let the_players = RefCell::new(Vec::new());
        let wants = |path: &str| {
            let is_theirs = is_the_players(path);
            if is_theirs {
                let (file, why) = (path.to_owned(), Why::ThePlayers);
                the_players.borrow_mut().push(LeftOut { file, why });
            }
            !is_theirs
        };
        let copied = copy_overrides(&file, &folder, Side::Server, wants, &ctx)?;
        notes.left_out.extend(the_players.take());
        // What the pack has for servers alone is there on purpose. The rest says nothing of its mods.
        let on_purpose = copied.iter().filter(|one| one.is_for_one_side());
        let on_purpose: HashSet<&str> = on_purpose.map(|one| &*one.path).collect();
        for one in copied.iter().filter(|one| !on_purpose.contains(&*one.path)) {
            let Some(name) = one.path.strip_prefix("mods/") else {
                continue;
            };
            let jar = place_in(&folder, &one.path)?;
            if accepted.is_empty() || name.contains('/') || !is_on(name) || !jar.is_file() {
                continue;
            }
            let side = server_side(&jar, accepted, None)?;
            if side == ServerSide::No {
                remove_retry(&jar)?;
            }
            notes.add(name.to_owned(), side, SaidBy::Mod);
        }
        keep_safe(&folder)?;
        Ok(notes)
    })
    .await
}

fn keep_safe(folder: &Path) -> Result<(), Error> {
    if !folder.join(properties::FILE).exists() {
        return Ok(());
    }
    let mut properties = read_properties(folder)?;
    for (key, value) in KEPT_SAFE {
        if properties.get(key).is_some() {
            properties.set(key, value);
        }
    }
    write_properties(folder, &properties)
}

#[cfg(test)]
mod tests;

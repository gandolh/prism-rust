//! Mod loaders: which ones there are, what each can do with a version of the game, and putting one on
//! disk. The loaders are known, so what differs between them is a `match` on [`LoaderKind`].

mod fabric_like;
pub mod forge;

#[cfg(test)]
mod tests;

use std::path::PathBuf;

use crate::error::{Error, ErrorKind};
use crate::install::InstallOptions;
use crate::meta::cache::{blocking, read_saved};
use crate::meta::manifest::{ManifestEntry, is_storable};
use crate::meta::version::Version;
use crate::net::client::Client;
use crate::paths::DataPaths;
use crate::task::JobContext;
use fabric_like::{FABRIC, QUILT};
use forge::Maker;

/// 1.13. Most of Forge's installers for older ones have another shape.
const FORGES_OLDEST_GAME: &str = "2018-07-18T15:11:46+00:00";
/// 1.20.1, where NeoForge began.
const NEOFORGES_OLDEST_GAME: &str = "2023-06-12T13:25:51+00:00";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LoaderKind {
    Fabric,
    Quilt,
    Forge,
    NeoForge,
}

/// Who runs the game: a player, or a server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Client,
    Server,
}

/// Whether this build installs a loader. [`ManifestEntry::support`] says whether the version of the
/// game itself plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoaderSupport {
    Yes,
    NotYet,
}

/// One version of a loader, for one version of the game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderVersion {
    pub version: String,
    /// Fabric says so of its newest finished version alone, and so does Forge of the one it promotes.
    /// Quilt and NeoForge say it of none, so there it is every version that is no beta.
    pub stable: bool,
}

impl LoaderVersion {
    /// Its number ends in `-beta.4` or the like.
    pub fn is_beta(&self) -> bool {
        self.version.contains('-')
    }
}

impl LoaderKind {
    pub const ALL: [Self; 4] = [Self::Fabric, Self::Quilt, Self::Forge, Self::NeoForge];

    /// Prism's, as an installation's file has it.
    pub fn uid(self) -> &'static str {
        match self {
            Self::Fabric => "net.fabricmc.fabric-loader",
            Self::Quilt => "org.quiltmc.quilt-loader",
            Self::Forge => "net.minecraftforge",
            Self::NeoForge => "net.neoforged",
        }
    }

    pub fn from_uid(uid: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.uid() == uid)
    }

    /// What players call it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Fabric => "Fabric",
            Self::Quilt => "Quilt",
            Self::Forge => "Forge",
            Self::NeoForge => "NeoForge",
        }
    }
}

/// Whether this build puts the loader on this version of the game, on that side. Nothing else decides
/// it. That the loader has a version for the game is another question: [`versions`] answers it.
pub fn support(kind: LoaderKind, side: Side, game: &ManifestEntry) -> LoaderSupport {
    let oldest = match (kind, side) {
        (LoaderKind::Fabric | LoaderKind::Quilt, Side::Client | Side::Server) => {
            return LoaderSupport::Yes;
        }
        (LoaderKind::Forge, Side::Client) => FORGES_OLDEST_GAME,
        (LoaderKind::NeoForge, Side::Client) => NEOFORGES_OLDEST_GAME,
        (LoaderKind::Forge | LoaderKind::NeoForge, Side::Server) => return LoaderSupport::NotYet,
    };
    if game.release_time.as_str() >= oldest {
        LoaderSupport::Yes
    } else {
        LoaderSupport::NotYet
    }
}

/// Modrinth's names of the loaders whose mods run here, the loader's own first.
pub fn accepted_mod_loaders(kind: LoaderKind, game_version: &str) -> &'static [&'static str] {
    match kind {
        LoaderKind::Fabric => &["fabric"],
        LoaderKind::Quilt => &["quilt", "fabric"],
        LoaderKind::Forge => &["forge"],
        // There NeoForge was still Forge with another name.
        LoaderKind::NeoForge if game_version == "1.20.1" => &["neoforge", "forge"],
        LoaderKind::NeoForge => &["neoforge"],
    }
}

/// The loader's versions for this version of the game, newest first. Empty when it has none, which is
/// no error: [`no_version`] has the words for it.
pub async fn versions(
    kind: LoaderKind,
    game: &str,
    client: &Client,
    paths: &DataPaths,
) -> Result<Vec<LoaderVersion>, Error> {
    match kind {
        LoaderKind::Fabric => FABRIC.versions(game, client, paths).await,
        LoaderKind::Quilt => QUILT.versions(game, client, paths).await,
        LoaderKind::Forge => forge::versions(Maker::Forge, game, client, paths).await,
        LoaderKind::NeoForge => forge::versions(Maker::NeoForge, game, client, paths).await,
    }
}

/// The one to recommend of a list from [`versions`]: the newest stable one, or the newest of all.
pub fn default_version(versions: &[LoaderVersion]) -> Option<&LoaderVersion> {
    let stable = versions.iter().find(|version| version.stable);
    stable.or(versions.first())
}

/// Puts the loader on disk for this version of the game: its profile, where [`stored_profile`] reads
/// it, and the files that lists. For Forge and NeoForge the game and its Java come first, because
/// their setup runs on them. What is there already is only checked, with no network.
pub async fn install(
    kind: LoaderKind,
    version: &str,
    game: &str,
    client: &Client,
    paths: &DataPaths,
    options: &InstallOptions,
    job_ctx: &JobContext,
) -> Result<(), Error> {
    match kind {
        LoaderKind::Fabric => {
            let install = FABRIC.install(version, game, client, paths, options, job_ctx);
            install.await
        }
        LoaderKind::Quilt => {
            let install = QUILT.install(version, game, client, paths, options, job_ctx);
            install.await
        }
        LoaderKind::Forge => {
            let maker = Maker::Forge;
            forge::install(maker, version, game, client, paths, options, job_ctx).await
        }
        LoaderKind::NeoForge => {
            let maker = Maker::NeoForge;
            forge::install(maker, version, game, client, paths, options, job_ctx).await
        }
    }
}

/// The profile [`install`] stored, to merge onto the version of the game.
pub async fn stored_profile(
    kind: LoaderKind,
    version: &str,
    game: &str,
    paths: &DataPaths,
) -> Result<Version, Error> {
    let id = match kind {
        LoaderKind::Fabric => FABRIC.profile_id(version, game),
        LoaderKind::Quilt => QUILT.profile_id(version, game),
        LoaderKind::Forge | LoaderKind::NeoForge => {
            forge::installed(kind, version, game, paths)
                .await?
                .profile_id
        }
    };
    let file = profile_file(&id, paths)?;
    let saved = blocking(move || read_saved(&file)).await?;
    saved.map(|saved| saved.value).ok_or_else(|| {
        let missing = format!("the loader profile {id} isn't installed");
        Error::new(ErrorKind::Other, missing)
    })
}

/// Where the profile with this id is, in the official launcher's layout.
fn profile_file(id: &str, paths: &DataPaths) -> Result<PathBuf, Error> {
    if !is_storable(id) {
        return Err(Error::new(
            ErrorKind::Invalid,
            format!("{id} can't be the name of a folder."),
        ));
    }
    Ok(paths.versions().join(id).join(format!("{id}.json")))
}

/// For an empty list of versions.
pub fn no_version(kind: LoaderKind, game: &str) -> Error {
    let name = kind.name();
    Error::new(
        ErrorKind::Unsupported,
        format!(
            "{name} has no version for Minecraft {game}. Pick another Minecraft version or set the \
             loader to None."
        ),
    )
}

/// For a part of an installation that this build can't start. Without it, a modded world would open
/// with its mods missing.
pub(crate) fn not_yet(part: &str) -> Error {
    Error::new(
        ErrorKind::Unsupported,
        format!("This version of Prism Rust can't start an installation with {part} yet."),
    )
}

//! The versions there are. Forge has one list for every version of the game and says elsewhere which it
//! recommends. NeoForge's numbers hold the game's.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Deserialize;

use super::Maker;
use crate::error::{Error, ErrorKind};
use crate::loader::LoaderVersion;
use crate::meta::cache::{CachedJson, blocking, read_saved_as};
use crate::net::Url;
use crate::net::client::Client;
use crate::paths::DataPaths;

/// The version of the game that NeoForge's first artifact is for, when it was still Forge with
/// another name.
const RENAMED_FORGE: &str = "1.20.1";

#[derive(Deserialize)]
struct Promotions {
    /// From `1.20.1-recommended` or `1.20.1-latest` to a Forge version.
    promos: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct NeoForgeList {
    versions: Vec<String>,
}

/// Newest first, and empty for a game without any.
pub(super) async fn versions(
    maker: Maker,
    game: &str,
    client: &Client,
    paths: &DataPaths,
) -> Result<Vec<LoaderVersion>, Error> {
    let listed = match maker {
        Maker::Forge => forge(game, client, paths).await,
        Maker::NeoForge => neoforge(game, client, paths).await,
    };
    let mut versions = listed.map_err(|err| unreachable(maker, err))?;
    versions.sort_by_cached_key(|version| Reverse(Number::of(&version.version)));
    Ok(versions)
}

/// The one version its authors promote is the stable one, so that it is the one to take.
async fn forge(
    game: &str,
    client: &Client,
    paths: &DataPaths,
) -> Result<Vec<LoaderVersion>, Error> {
    let list = forge_list(client, paths)?;
    let list = list.load_as(client, version_elements, |_, _| None).await?;
    let url = "net/minecraftforge/forge/promotions_slim.json";
    let promotions = CachedJson::new(
        paths.meta().join("forge").join("promotions_slim.json"),
        joined(&client.endpoints().forge_files, url)?,
    );
    let Promotions { promos } = promotions.load(client).await?;
    let promoted = promos
        .get(&format!("{game}-recommended"))
        .or_else(|| promos.get(&format!("{game}-latest")));
    let versions = list.iter().filter_map(|maven| forge_version(maven, game));
    Ok(versions
        .map(|version| LoaderVersion {
            version: version.to_owned(),
            stable: promoted.is_some_and(|promoted| promoted == version),
        })
        .collect())
}

async fn neoforge(
    game: &str,
    client: &Client,
    paths: &DataPaths,
) -> Result<Vec<LoaderVersion>, Error> {
    let artifact = neoforge_artifact(game);
    let url = format!("api/maven/versions/releases/net/neoforged/{artifact}");
    let list = CachedJson::new(
        paths
            .meta()
            .join("neoforge")
            .join(format!("{artifact}.json")),
        joined(&client.endpoints().neoforge_maven, &url)?,
    );
    let list: NeoForgeList = list.load(client).await?;
    let versions = list.versions.iter().filter_map(|maven| {
        if game == RENAMED_FORGE {
            // One is listed without the game's version. The server has no installer for it.
            maven.strip_prefix(RENAMED_FORGE)?.strip_prefix('-')
        } else {
            (game_of(maven).as_deref() == Some(game)).then_some(maven.as_str())
        }
    });
    Ok(versions
        .map(|version| {
            let mut version = LoaderVersion {
                version: version.to_owned(),
                stable: false,
            };
            version.stable = !version.is_beta();
            version
        })
        .collect())
}

/// What the Maven repository calls this version of the loader: its artifact, and the artifact's
/// version. The list that is on disk answers first, so an installed version needs no network.
pub(super) async fn artifact(
    maker: Maker,
    version: &str,
    game: &str,
    client: &Client,
    paths: &DataPaths,
) -> Result<Artifact, Error> {
    if let Some(known) = known_artifact(maker, version, game, paths).await? {
        return Ok(known);
    }
    let list = forge_list(client, paths)?;
    let list = list.load_as(client, version_elements, |_, _| None).await;
    let list = list.map_err(|err| unreachable(maker, err))?;
    find(list, version, game).ok_or_else(|| no_installer(maker, version, game))
}

/// [`artifact`] without the network. Forge's old versions have a branch after the number, which only
/// the list tells.
pub(super) async fn known_artifact(
    maker: Maker,
    version: &str,
    game: &str,
    paths: &DataPaths,
) -> Result<Option<Artifact>, Error> {
    if maker == Maker::NeoForge {
        let name = neoforge_artifact(game);
        let maven = if game == RENAMED_FORGE {
            format!("{game}-{version}")
        } else {
            version.to_owned()
        };
        return Ok(Some((name, maven)));
    }
    let file = forge_list_file(paths);
    let saved = blocking(move || read_saved_as(&file, version_elements)).await?;
    Ok(saved.and_then(|saved| find(saved.value, version, game)))
}

/// Its name and its version in the repository.
pub(super) type Artifact = (&'static str, String);

fn find(list: Vec<String>, version: &str, game: &str) -> Option<Artifact> {
    let mut list = list.into_iter();
    let maven = list.find(|maven| forge_version(maven, game) == Some(version));
    maven.map(|maven| ("forge", maven))
}

fn forge_list(client: &Client, paths: &DataPaths) -> Result<CachedJson, Error> {
    let url = "net/minecraftforge/forge/maven-metadata.xml";
    let url = joined(&client.endpoints().forge_maven, url)?;
    Ok(CachedJson::new(forge_list_file(paths), url))
}

fn forge_list_file(paths: &DataPaths) -> PathBuf {
    paths.meta().join("forge").join("maven-metadata.xml")
}

/// The `<version>` elements of a `maven-metadata.xml`, in its order, which is none.
fn version_elements(bytes: &[u8]) -> Result<Vec<String>, Box<dyn std::error::Error + Send + Sync>> {
    let text = std::str::from_utf8(bytes)?;
    let elements = text.split("<version>").skip(1);
    let versions: Vec<String> = elements
        .filter_map(|rest| rest.split_once("</version>"))
        .map(|(version, _)| version.trim().to_owned())
        .collect();
    if versions.is_empty() {
        return Err("the list has no version".into());
    }
    Ok(versions)
}

/// Forge's own number in `<game>-<number>` or `<game>-<number>-<branch>`, if it is for this game.
fn forge_version<'a>(maven: &'a str, game: &str) -> Option<&'a str> {
    let own = maven.strip_prefix(game)?.strip_prefix('-')?;
    own.split('-').next()
}

/// The first two parts of `21.1.268` are Minecraft 1.21.1, and `21.0` is 1.21. Since 2026 the game's
/// number is whole in it: `26.1.2.40` is for 26.1.2 and `26.3.0.119` for 26.3. What was made for a
/// version before the release says so at its end: `26.1.0.0-alpha.15+pre-3` is for 26.1-pre-3.
fn game_of(neoforge: &str) -> Option<String> {
    let (number, before_release) = match neoforge.split_once('+') {
        Some((number, name)) => (number, Some(name)),
        None => (neoforge, None),
    };
    let number = number.split('-').next()?;
    let parts: Vec<&str> = number.split('.').collect();
    let mut game = match parts.as_slice() {
        [major, "0", _] => format!("1.{major}"),
        [major, minor, _] => format!("1.{major}.{minor}"),
        [year, drop, "0", _] => format!("{year}.{drop}"),
        [year, drop, hotfix, _] => format!("{year}.{drop}.{hotfix}"),
        _ => return None,
    };
    if let Some(name) = before_release {
        game = format!("{game}-{name}");
    }
    Some(game)
}

fn neoforge_artifact(game: &str) -> &'static str {
    if game == RENAMED_FORGE {
        "forge"
    } else {
        "neoforge"
    }
}

/// A version's number in the order the versions came out: a beta before the finished one, and
/// `-alpha.10` after `-alpha.9`.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Number {
    parts: Vec<u64>,
    is_finished: bool,
    stage: String,
    build: Option<u64>,
}

impl Number {
    fn of(version: &str) -> Self {
        let (number, rest) = match version.split_once('-') {
            Some((number, rest)) => (number, Some(rest)),
            None => (version, None),
        };
        let mut stage = rest.unwrap_or_default().split(['.', '+']);
        Self {
            parts: number
                .split('.')
                .filter_map(|part| part.parse().ok())
                .collect(),
            is_finished: rest.is_none(),
            stage: stage.next().unwrap_or_default().to_owned(),
            build: stage.next().and_then(|build| build.parse().ok()),
        }
    }
}

fn joined(base: &Url, path: &str) -> Result<Url, Error> {
    base.join(path)
        .map_err(|err| Error::new(ErrorKind::Other, path).with_source(err))
}

/// For a version that the list has and the server doesn't, or that nobody ever listed.
pub(super) fn no_installer(maker: Maker, version: &str, game: &str) -> Error {
    let name = maker.name();
    Error::new(
        ErrorKind::Unsupported,
        format!(
            "{name}'s server doesn't have {name} {version} for Minecraft {game}. Pick another \
             {name} version."
        ),
    )
}

fn unreachable(maker: Maker, err: Error) -> Error {
    if !matches!(err.kind(), ErrorKind::Offline | ErrorKind::ServerDown) {
        return err;
    }
    let name = maker.name();
    Error::new(
        ErrorKind::Unsupported,
        format!("Can't reach {name}'s server to list its versions. Check your connection."),
    )
    .with_source(err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_neoforge_number_holds_the_games() {
        for (neoforge, game) in [
            ("21.1.268", Some("1.21.1")),
            ("20.2.3-beta", Some("1.20.2")),
            ("21.0.167", Some("1.21")),
            ("21.11.4-beta", Some("1.21.11")),
            ("26.3.0.119", Some("26.3")),
            ("26.1.2.40", Some("26.1.2")),
            ("26.4.1.7-beta", Some("26.4.1")),
            ("26.1.0.0-alpha.15+pre-3", Some("26.1-pre-3")),
            ("26.1.0.0-alpha.10+snapshot-6", Some("26.1-snapshot-6")),
            ("26.1", None),
            ("1.2.3.4.5", None),
        ] {
            assert_eq!(game_of(neoforge).as_deref(), game, "{neoforge}");
        }
    }

    #[test]
    fn a_forge_number_is_between_the_game_and_the_branch() {
        for (maven, game, version) in [
            ("1.20.1-47.4.32", "1.20.1", Some("47.4.32")),
            ("1.7.10-10.13.4.1614-1.7.10", "1.7.10", Some("10.13.4.1614")),
            ("1.8.9-11.15.1.2318-1.8.9", "1.8.9", Some("11.15.1.2318")),
            ("1.20.1-47.4.32", "1.20", None),
            ("1.21-51.0.33", "1.21.1", None),
        ] {
            assert_eq!(forge_version(maven, game), version, "{maven} for {game}");
        }
    }
}

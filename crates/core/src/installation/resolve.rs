//! From an installation's components to the version file the game starts from.

use super::{Installation, MINECRAFT};
use crate::error::Error;
use crate::loader;
use crate::meta::merge::merge;
use crate::meta::version::Version;
use crate::net::client::Client;
use crate::paths::DataPaths;

/// The version of the game, with the loader's stored profile merged onto it when there is a loader.
/// [`loader::install`] stored that.
pub async fn resolve_version(
    installation: &Installation,
    client: &Client,
    paths: &DataPaths,
) -> Result<Version, Error> {
    let loader = installation.loader();
    let own = |uid: &str| uid == MINECRAFT || loader.is_some_and(|(kind, _)| kind.uid() == uid);
    let mut parts = installation.components().iter();
    if let Some(part) = parts.find(|part| !own(&part.uid)) {
        return Err(loader::not_yet(&part.uid));
    }
    let game = installation.minecraft();
    let Some((kind, version)) = loader else {
        return Version::load(game, client, paths).await;
    };
    let profile = loader::stored_profile(kind, version, game, paths).await?;
    Ok(merge(profile, Version::load(game, client, paths).await?))
}

#[cfg(test)]
mod tests {
    use super::super::model::Parsed;
    use super::*;
    use crate::build_info::user_agent;
    use crate::endpoints::Endpoints;
    use crate::net::client::ClientOptions;

    #[tokio::test]
    async fn a_component_nobody_can_start_yet_isnt_left_out() {
        let fabric = include_str!("../../tests/fixtures/installations/survival.toml");
        // Nobody answers there: asking for the version would be another error.
        let endpoints = Endpoints::mock("http://127.0.0.1:9").unwrap();
        let client = Client::new(endpoints, &user_agent(None), ClientOptions::default()).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
        for (uid, name) in [
            ("net.minecraftforge", "Forge"),
            ("net.neoforged", "NeoForge"),
            ("com.mumfrey.liteloader", "com.mumfrey.liteloader"),
        ] {
            let other = fabric.replace("net.fabricmc.fabric-loader", uid);
            let beside = format!("{fabric}\n[[components]]\nuid = \"{uid}\"\nversion = \"1\"\n");
            for (text, name) in [(other, name), (beside, uid)] {
                let Ok(Parsed::Installation(one)) =
                    Installation::parse("1a2b3c4d", text.as_bytes())
                else {
                    panic!("{text}");
                };
                let refused = resolve_version(&one, &client, &paths).await.unwrap_err();
                assert_eq!(
                    refused.sentence(),
                    format!(
                        "This version of Prism Rust can't start an installation with {name} yet."
                    )
                );
            }
        }
    }
}

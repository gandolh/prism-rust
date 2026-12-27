//! From an installation's components to the version file the game starts from.

use super::{Installation, MINECRAFT};
use crate::error::{Error, ErrorKind};
use crate::meta::version::Version;
use crate::net::client::Client;
use crate::paths::DataPaths;

/// The version of the game, with every other component merged onto it once there are others.
pub async fn resolve_version(
    installation: &Installation,
    client: &Client,
    paths: &DataPaths,
) -> Result<Version, Error> {
    let mut parts = installation.components().iter();
    // Starting without it would open a modded world without its mods.
    if let Some(part) = parts.find(|part| part.uid != MINECRAFT) {
        return Err(Error::new(
            ErrorKind::Unsupported,
            format!(
                "This version of Prism Rust can't start an installation with {} yet.",
                part.uid
            ),
        ));
    }
    Version::load(installation.minecraft(), client, paths).await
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
        let fabric = include_bytes!("../../tests/fixtures/installations/survival.toml");
        let Ok(Parsed::Installation(fabric)) = Installation::parse("1a2b3c4d", fabric) else {
            panic!("the fixture is damaged");
        };
        // Nobody answers there: asking for the version would be another error.
        let endpoints = Endpoints::mock("http://127.0.0.1:9").unwrap();
        let client = Client::new(endpoints, &user_agent(None), ClientOptions::default()).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
        let refused = resolve_version(&fabric, &client, &paths).await.unwrap_err();
        assert_eq!(
            refused.sentence(),
            "This version of Prism Rust can't start an installation with \
             net.fabricmc.fabric-loader yet."
        );
    }
}

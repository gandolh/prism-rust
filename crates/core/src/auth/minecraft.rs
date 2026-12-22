//! The last three steps: the Minecraft login, whether the account owns the game, and the player's
//! name.

use std::time::{Duration, SystemTime};

use reqwest::header::HeaderMap;
use reqwest::{StatusCode, Url};
use serde::Deserialize;
use serde_json::json;
use uuid::{Builder, Uuid};

use super::chain::Profile;
use super::http::{Services, url};
use super::xbox::XboxToken;
use super::{Error, Kind, LoginApi, Secret, random};

pub(super) struct MinecraftToken {
    pub token: Secret,
    pub expires_at: SystemTime,
}

#[derive(Deserialize)]
struct LoginReply {
    access_token: Secret,
    expires_in: u32,
}

/// Without `items` it isn't an answer: an owner must not hear that they don't own the game.
#[derive(Deserialize)]
struct Entitlements {
    items: Vec<Entitlement>,
}

#[derive(Deserialize)]
struct Entitlement {
    name: String,
}

#[derive(Deserialize)]
struct ProfileReply {
    id: String,
    name: String,
}

impl Services<'_> {
    pub async fn minecraft_token(&self, xsts: &XboxToken) -> Result<MinecraftToken, Error> {
        let identity = format!("XBL3.0 x={};{}", xsts.user_hash, xsts.token.expose());
        let (path, body) = match self.config.login_api {
            LoginApi::Launcher => (
                "launcher/login",
                json!({ "xtoken": identity, "platform": "PC_LAUNCHER" }),
            ),
            LoginApi::Xbox => (
                "authentication/login_with_xbox",
                json!({ "identityToken": identity }),
            ),
        };
        let headers = HeaderMap::new();
        let reply = self
            .post_json("the Minecraft login", self.minecraft(path)?, headers, &body)
            .await?;
        // Players and other launchers report this text; Mojang documents none.
        let not_approved = "Invalid app registration";
        if reply.status == StatusCode::FORBIDDEN && reply.body_contains(not_approved) {
            let detail = format!("{}: 403, {not_approved}", reply.call);
            return Err(Error::new(Kind::AppNotApproved, detail));
        }
        let LoginReply {
            access_token,
            expires_in,
        } = reply.read()?;
        Ok(MinecraftToken {
            token: access_token,
            expires_at: SystemTime::now() + Duration::from_secs(expires_in.into()),
        })
    }

    /// Fails with `NotOwned` unless the account owns the game.
    pub async fn check_ownership(&self, minecraft: &Secret) -> Result<(), Error> {
        let address = match self.config.login_api {
            LoginApi::Launcher => {
                let request = Builder::from_random_bytes(random()?).into_uuid();
                self.minecraft(&format!("entitlements/license?requestId={request}"))?
            }
            LoginApi::Xbox => self.minecraft("entitlements/mcstore")?,
        };
        let reply = self.get("the ownership check", address, minecraft).await?;
        let Entitlements { items } = reply.read()?;
        if items.iter().any(|item| item.name == "product_minecraft") {
            Ok(())
        } else {
            let detail = format!("{}: no product_minecraft", reply.call);
            Err(Error::new(Kind::NotOwned, detail))
        }
    }

    pub async fn profile(&self, minecraft: &Secret) -> Result<Profile, Error> {
        let address = self.minecraft("minecraft/profile")?;
        let reply = self.get("the player's profile", address, minecraft).await?;
        if reply.status == StatusCode::NOT_FOUND {
            let detail = format!("{}: the account has none", reply.call);
            return Err(Error::new(Kind::NoProfileName, detail));
        }
        let ProfileReply { id, name } = reply.read()?;
        let uuid = Uuid::try_parse(&id);
        Ok(Profile {
            uuid: uuid.map_err(|_| reply.protocol("its id isn't a UUID"))?,
            name,
        })
    }

    fn minecraft(&self, path: &str) -> Result<Url, Error> {
        url(&self.config.endpoints.minecraft_services, path)
    }
}

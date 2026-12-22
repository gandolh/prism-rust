//! The order of the steps after Microsoft's, and what a finished sign-in is.

use std::time::SystemTime;

use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::http::Services;
use super::msa::{self, MicrosoftTokens, unless_cancelled};
use super::{ChainConfig, Error, Secret};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub uuid: Uuid,
    pub name: String,
}

/// An account that is signed in, owns the game and has a player name.
#[derive(Debug, Clone)]
pub struct SignedIn {
    pub profile: Profile,
    /// For the game's command line. It stays in memory.
    pub minecraft_token: Secret,
    /// When `minecraft_token` stops working, by this computer's clock: a day from now.
    pub expires_at: SystemTime,
    /// Save it in the keyring at once, over the one before it.
    pub refresh_token: Secret,
    /// The build's client ID. Only it can use `refresh_token`.
    pub client_id: Secret,
}

/// What [`finish`] starts on, for a dialog that shows how far it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The Xbox profile: two calls.
    Xbox,
    /// The Minecraft login and whether the account owns the game.
    Ownership,
    PlayerName,
}

/// Turns Microsoft's tokens into a Minecraft sign-in.
pub async fn finish(
    config: &ChainConfig,
    tokens: MicrosoftTokens,
    on_step: impl Fn(Step),
    cancel: &CancellationToken,
) -> Result<SignedIn, Error> {
    let sign_in = async { steps(&Services::new(config)?, tokens, on_step).await };
    unless_cancelled(cancel, sign_in).await
}

/// What came of a [`refresh`].
#[derive(Debug)]
#[must_use]
pub struct Refreshed {
    /// Microsoft's new refresh token. Save it at once, whatever `result` says: the old one expires
    /// sooner. `None` when Microsoft refused or sent none; the saved one is then still the newest.
    pub refresh_token: Option<Secret>,
    pub result: Result<SignedIn, Error>,
}

/// Signs a saved account in again: Microsoft gives new tokens, and every other step runs again.
/// Dropped before it ends, it may take a new refresh token with it; the old one still works.
pub async fn refresh(config: &ChainConfig, refresh_token: &Secret) -> Refreshed {
    let mut new = None;
    let result = async {
        let services = Services::new(config)?;
        let (access_token, answered) = msa::refresh(&services, refresh_token).await?;
        new.clone_from(&answered);
        let tokens = MicrosoftTokens {
            access_token,
            refresh_token: answered.unwrap_or_else(|| refresh_token.clone()),
        };
        steps(&services, tokens, |_| ()).await
    };
    let result = result.await;
    Refreshed {
        refresh_token: new,
        result,
    }
}

async fn steps(
    services: &Services<'_>,
    tokens: MicrosoftTokens,
    on_step: impl Fn(Step),
) -> Result<SignedIn, Error> {
    on_step(Step::Xbox);
    let xbox = services.xbox_token(&tokens.access_token).await?;
    let xsts = services.xsts_token(&xbox).await?;
    on_step(Step::Ownership);
    let minecraft = services.minecraft_token(&xsts).await?;
    services.check_ownership(&minecraft.token).await?;
    on_step(Step::PlayerName);
    let profile = services.profile(&minecraft.token).await?;
    Ok(SignedIn {
        profile,
        minecraft_token: minecraft.token,
        expires_at: minecraft.expires_at,
        refresh_token: tokens.refresh_token,
        client_id: services.client_id.clone(),
    })
}

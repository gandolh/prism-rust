//! Signing in with a Microsoft account: Microsoft, Xbox Live, XSTS, the Minecraft login, ownership
//! and the player's profile, in that order.
//!
//! A new account starts in [`msa`], through the browser or with a code, and ends in
//! [`chain::finish`]. A saved one needs only [`chain::refresh`]. No token, code or client ID is
//! ever logged or put in an error. [`accounts`] saves what a sign-in gives, and signs a saved
//! account in again before a start.

pub mod accounts;
pub mod chain;
mod error;
#[cfg(feature = "fake-services")]
pub mod fake;
mod http;
mod loopback;
mod minecraft;
pub mod msa;
pub mod secret_store;
mod xbox;

use std::fmt;

use serde::Deserialize;

use crate::endpoints::Endpoints;

pub use error::{Error, Kind, XboxRefusal};

const SCOPE: &str = "XboxLive.signin offline_access";

/// A token, or anything else that mustn't be shown: it prints as `<redacted>`. It can't be
/// serialized either, so no derive writes one into a file.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The value itself, to send it or to put it in the keyring. Never log or print it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// Which of Minecraft's two pairs of login and ownership calls to use. The pairs aren't mixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LoginApi {
    /// `/launcher/login` and `/entitlements/license`, which Prism Launcher uses.
    #[default]
    Launcher,
    /// `/authentication/login_with_xbox` and `/entitlements/mcstore`, which the Minecraft Wiki
    /// documents.
    Xbox,
}

/// What a sign-in needs to know before it starts.
#[derive(Debug, Clone)]
pub struct ChainConfig {
    /// `None` when this build has none: every sign-in is then `NotAvailable`.
    pub client_id: Option<Secret>,
    pub scope: String,
    pub login_api: LoginApi,
    pub endpoints: Endpoints,
}

impl ChainConfig {
    /// `client_id` is [`BuildInfo::msa_client_id`](crate::build_info::BuildInfo).
    pub fn new(client_id: Option<&str>, endpoints: Endpoints) -> Self {
        Self {
            client_id: client_id.map(Secret::new),
            scope: SCOPE.to_owned(),
            login_api: LoginApi::default(),
            endpoints,
        }
    }
}

/// `N` random bytes from the operating system.
fn random<const N: usize>() -> Result<[u8; N], Error> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|err| {
        Error::new(Kind::Protocol, "the system gave no random numbers").with_source(err)
    })?;
    Ok(bytes)
}

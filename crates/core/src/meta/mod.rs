//! What Mojang says about each version: the list, the version files, and the rules inside them.

pub mod cache;
pub mod manifest;
pub mod merge;
pub mod rules;
pub mod version;

#[cfg(test)]
mod tests;

use serde::{Deserialize, Deserializer, de};

use crate::net::Url;
use crate::net::download::Hash;

// For `deserialize_with`.

fn url<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Url, D::Error> {
    let text = String::deserialize(deserializer)?;
    Url::parse(&text).map_err(de::Error::custom)
}

/// Forge writes `""` for a file that its installer makes.
fn url_or_empty<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Url>, D::Error> {
    let text = String::deserialize(deserializer)?;
    if text.is_empty() {
        return Ok(None);
    }
    Url::parse(&text).map(Some).map_err(de::Error::custom)
}

fn sha1<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Hash, D::Error> {
    let text = String::deserialize(deserializer)?;
    match Hash::from_hex(&text) {
        Some(hash @ Hash::Sha1(_)) => Ok(hash),
        _ => Err(de::Error::custom("a SHA-1 has 40 hex digits")),
    }
}

fn some_sha1<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Hash>, D::Error> {
    sha1(deserializer).map(Some)
}

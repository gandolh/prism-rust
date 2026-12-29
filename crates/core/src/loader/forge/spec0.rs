//! `install_profile.json` with `spec: 0`: Forge for 1.13 to 1.16.5, and its last builds for 1.12.2.
//!
//! For a player's game it says the same as `spec: 1`, under the same names. A server's list differs:
//! without `serverJarPath` the game's own jar goes to
//! `{ROOT}/minecraft_server.{MINECRAFT_VERSION}.jar`, and `path` names the jar that starts it, which
//! the installer brings along in `maven/`.

use serde::Deserialize;
use serde_json::Value;

use super::installer::InstallProfile;

pub(super) fn parse(profile: Value) -> serde_json::Result<InstallProfile> {
    InstallProfile::deserialize(profile)
}

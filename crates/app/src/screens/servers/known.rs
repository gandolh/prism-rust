//! What is on disk about each server, as far as the screen needs it.

use prism_rust_core::error::Error;
use prism_rust_core::server::properties::ONLINE_MODE;
use prism_rust_core::server::{Entry, Server, ServerStore, Unusable, is_eula_accepted};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum Listed {
    Ready(Known),
    /// It can be opened or deleted, and nothing else.
    Unusable {
        id: String,
        why: Unusable,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Known {
    pub server: Server,
    pub has_eula: bool,
    /// No player has been able to join it yet.
    pub is_new: bool,
    /// Only players with a Microsoft account get in.
    pub checks_accounts: bool,
    /// Somebody is one, or becomes one when the server is ready.
    pub has_operator: bool,
}

pub async fn read_all(store: &ServerStore) -> Result<Vec<Listed>, Error> {
    let mut listed = Vec::new();
    for entry in store.list().await? {
        listed.push(match entry {
            Entry::Ready(server) => Listed::Ready(look(store, server).await?),
            Entry::Unusable { id, why } => Listed::Unusable { id, why },
        });
    }
    Ok(listed)
}

pub async fn read(store: &ServerStore, id: &str) -> Result<Known, Error> {
    look(store, store.get(id).await?).await
}

async fn look(store: &ServerStore, server: Server) -> Result<Known, Error> {
    let has_eula = is_eula_accepted(store, &server.id).await?;
    let properties = store.properties(&server.id).await?;
    let mode = properties.get(ONLINE_MODE).map(str::trim);
    let folder = store.folder(&server.id);
    let world = folder.join(properties.get("level-name").unwrap_or("world"));
    // `logs/latest.log` is there from the start: writing the settings leaves one.
    let operators = tokio::fs::read(folder.join("ops.json")).await.ok();
    let has_world = tokio::fs::try_exists(world).await.unwrap_or_default();
    // Which the launcher never writes, unlike the other lists.
    let addresses = tokio::fs::try_exists(folder.join("banned-ips.json")).await;
    let listed = |bytes: &Vec<u8>| {
        let operators: Option<Value> = serde_json::from_slice(bytes).ok();
        operators.is_some_and(|all| all.as_array().is_some_and(|all| !all.is_empty()))
    };
    Ok(Known {
        has_eula,
        is_new: !addresses.unwrap_or_default() && !has_world,
        // The server's own default.
        checks_accounts: mode.is_none_or(|mode| !mode.eq_ignore_ascii_case("false")),
        has_operator: server.pending_op.is_some() || operators.as_ref().is_some_and(listed),
        server,
    })
}

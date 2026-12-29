//! Mojang's EULA, which only the player can accept. `eula.txt` says whether they did.

use std::path::Path;

use super::properties::Properties;
use super::store::ServerStore;
use crate::error::Error;
use crate::fs::write_atomic;

pub const EULA_LINK: &str = "https://aka.ms/MinecraftEULA";
/// Why a server doesn't start without it.
pub const EULA_NEEDED: &str = "Accept Mojang's EULA to start this server.";
const FILE: &str = "eula.txt";
const KEY: &str = "eula";

/// Records that the player accepts Mojang's EULA for this server. Call it only for the player's own
/// yes, given with [`EULA_LINK`] before them. Nothing else writes `eula=true`.
pub async fn accept_eula(store: &ServerStore, id: &str) -> Result<(), Error> {
    let accept = |folder: &Path| {
        let mut file = read(folder)?;
        file.set(KEY, "true");
        write_atomic(&folder.join(FILE), &file.to_bytes())
    };
    store.in_folder(id, accept).await
}

/// What the server itself would say.
pub async fn is_eula_accepted(store: &ServerStore, id: &str) -> Result<bool, Error> {
    let is_accepted = |folder: &Path| {
        let file = read(folder)?;
        // Java's own test: any case, and nothing around it.
        Ok(file
            .get(KEY)
            .is_some_and(|value| value.eq_ignore_ascii_case("true")))
    };
    store.in_folder(id, is_accepted).await
}

/// Empty when the server has written none yet.
fn read(folder: &Path) -> Result<Properties, Error> {
    let file = folder.join(FILE);
    match std::fs::read(&file) {
        Ok(bytes) => Ok(Properties::parse(&bytes)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Properties::default()),
        Err(err) => Err(Error::io(file, err)),
    }
}

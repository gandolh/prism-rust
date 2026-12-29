//! The sites mods come from.

mod file_name;
pub mod modrinth;

use crate::installation::Installation;
pub use file_name::{is_device_name, safe_file_name};

/// "Minecraft 1.21.1 with Fabric": what a mod has to be made for.
pub fn made_for(installation: &Installation) -> String {
    let game = installation.minecraft();
    match installation.loader() {
        Some((kind, _)) => format!("Minecraft {game} with {}", kind.name()),
        None => format!("Minecraft {game}"),
    }
}

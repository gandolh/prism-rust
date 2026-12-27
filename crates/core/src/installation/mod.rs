//! The player's installations: each a version of Minecraft with worlds, mods and memory of its own.

pub mod memory;
mod model;
mod resolve;
mod store;

pub use model::{Component, Installation, MINECRAFT};
pub use resolve::resolve_version;
pub use store::{Entry, InstallationStore, Unusable};

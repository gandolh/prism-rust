//! Modrinth: finding mods and modpacks, installing one with what it needs, and updating mods.

mod api;
mod install;
mod mrpack;
mod updates;

pub use api::{
    Dependency, DependencyType, HashAlgo, Hashes, Hit, Kind, Modrinth, PAGE, Project, Search,
    SearchPage, Version, VersionFile, VersionType,
};
pub use install::{
    InstallPlan, Installed, InstalledMod, Kept, ModInstaller, PlannedMod, PresentMod, newest,
};
pub use mrpack::{
    Choices, Pack, PackFile, PackIndex, PackInstaller, PackPlan, delete_listed, delete_unfinished,
    plan, read_index, unfinished,
};
pub(crate) use mrpack::{copy_overrides, is_never_changed, place_in, playable, read_index_for};
pub use updates::{Checked, ModUpdater, NotUpdated, Update, Updated, Updating};

#[cfg(test)]
mod tests;

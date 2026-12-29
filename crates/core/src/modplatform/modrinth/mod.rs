//! Modrinth: finding mods and modpacks, and installing one with what it needs.

mod api;
mod install;
mod mrpack;

pub use api::{
    Dependency, DependencyType, HashAlgo, Hashes, Hit, Kind, Modrinth, PAGE, Project, Search,
    SearchPage, Version, VersionFile, VersionType,
};
pub use install::{
    InstallPlan, Installed, InstalledMod, Kept, ModInstaller, PlannedMod, PresentMod, newest,
};
pub use mrpack::{
    Choices, Pack, PackFile, PackIndex, PackInstaller, PackPlan, delete_unfinished, plan,
    read_index,
};

#[cfg(test)]
mod tests;

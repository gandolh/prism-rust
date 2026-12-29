//! Modrinth: finding mods, and installing one with what it needs.

mod api;
mod install;

pub use api::{
    Dependency, DependencyType, HashAlgo, Hashes, Hit, Kind, Modrinth, PAGE, Project, Search,
    SearchPage, Version, VersionFile, VersionType,
};
pub use install::{
    InstallPlan, Installed, InstalledMod, Kept, ModInstaller, PlannedMod, PresentMod, newest,
};

#[cfg(test)]
mod tests;

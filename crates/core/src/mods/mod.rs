//! The mods of an installation: the jars in its game folder's `mods/`, what each says about itself,
//! and switching, removing and adding them.

mod folder;
mod jar_meta;

use std::path::Path;

use crate::error::Error;
use crate::installation::Installation;
use crate::loader::{LoaderKind, accepted_mod_loaders};
pub use folder::ModStore;
use jar_meta::JarMeta;

/// At the end of a mod's file name when it is off. Loaders read only what ends in `.jar`.
const OFF: &str = ".disabled";
const UNKNOWN_VERSION: &str = "unknown version";

/// A mod's file, as the installation it is for sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModInfo {
    /// As it is on the disk, so with `.disabled` when the mod is off.
    pub file_name: String,
    /// `None` when the jar doesn't say.
    pub mod_id: Option<String>,
    /// The jar's file name when it doesn't say.
    pub name: String,
    /// `None` when the jar doesn't say.
    pub version: Option<String>,
    /// Modrinth's names of the loaders. Empty when the jar doesn't say.
    pub made_for: Vec<&'static str>,
    pub fit: Fit,
    pub enabled: bool,
}

/// Whether the installation's loader loads a mod.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    Yes,
    No,
    /// The jar doesn't say what it is made for.
    CantTell,
}

impl ModInfo {
    /// What a jar says to a loader that takes mods for `accepted`: see [`accepted_loaders`].
    pub fn read(path: &Path, accepted: &[&str]) -> Result<Self, Error> {
        let meta = JarMeta::read(path).map_err(|err| Error::io(path, err))?;
        let file_name = path.file_name().unwrap_or_default().to_string_lossy();
        Ok(Self::new(file_name.into_owned(), &meta, accepted))
    }

    fn new(file_name: String, meta: &JarMeta, accepted: &[&str]) -> Self {
        let made_for = meta.made_for();
        let fit = if made_for.is_empty() {
            Fit::CantTell
        } else if made_for.iter().any(|loader| accepted.contains(loader)) {
            Fit::Yes
        } else {
            Fit::No
        };
        let about = meta.about(accepted);
        let name = about.and_then(|about| about.name.as_ref().or(about.id.as_ref()));
        let name = name.map_or_else(|| jar_name(&file_name), String::as_str);
        Self {
            mod_id: about.and_then(|about| about.id.clone()),
            name: name.to_owned(),
            version: about.and_then(|about| about.version.clone()),
            made_for,
            fit,
            enabled: is_on(&file_name),
            file_name,
        }
    }

    /// Empty for a jar that says nothing at all.
    pub fn version_text(&self) -> &str {
        match &self.version {
            Some(version) => version,
            None if self.made_for.is_empty() => "",
            None => UNKNOWN_VERSION,
        }
    }

    pub fn fit_text(&self) -> String {
        match self.fit {
            Fit::Yes => "Fits".to_owned(),
            Fit::No => format!("Made for {}", loader_names(&self.made_for)),
            Fit::CantTell => "Can't tell".to_owned(),
        }
    }
}

/// Modrinth's names of the loaders whose mods run in this installation. Empty without a loader.
pub fn accepted_loaders(installation: &Installation) -> &'static [&'static str] {
    let loader = installation.loader();
    loader.map_or(&[], |(kind, _)| {
        accepted_mod_loaders(kind, installation.minecraft())
    })
}

/// What the player has said yes to while adding a mod.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Allow {
    /// The files that are in the way go.
    pub replace: bool,
    /// It is made for another loader.
    pub misfit: bool,
}

/// What came of adding a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Added {
    /// Its name in the folder.
    Done(String),
    /// Nothing is written yet: add it again with what the player allows.
    Ask(Question),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Question {
    /// The mod is made for other loaders than the installation has.
    Misfit {
        made_for: Vec<&'static str>,
        loader: Option<LoaderKind>,
    },
    /// These files hold the same mod, or have the same name.
    Replace {
        name: String,
        old: Vec<String>,
        new: String,
    },
}

impl Question {
    /// The one copy of these words, for the app and the dev CLI.
    pub fn sentence(&self) -> String {
        match self {
            Self::Misfit { made_for, loader } => {
                let has = match loader {
                    Some(kind) => format!("uses {}", kind.name()),
                    None => "has no loader".to_owned(),
                };
                format!(
                    "This mod is made for {}, and this installation {has}. It won't load. Add \
                     anyway?",
                    loader_names(made_for)
                )
            }
            Self::Replace { name, old, new } => {
                let them = if old.len() == 1 { "it" } else { "them" };
                let old = listed(old);
                format!("This installation already has {name} ({old}). Replace {them} with {new}?")
            }
        }
    }
}

/// For each mod that more than one switched-on file holds, what to do about it. A loader stops the
/// game over such a pair.
pub fn doubles(mods: &[ModInfo]) -> Vec<String> {
    let mut sentences = Vec::new();
    for (place, first) in mods.iter().enumerate() {
        if mods[..place].iter().any(|other| is_double(first, other)) {
            continue;
        }
        let same = mods.iter().filter(|other| is_double(first, other));
        let files: Vec<&str> = same.map(|other| &*other.file_name).collect();
        let (count, what_to_do) = match files.len() {
            0 | 1 => continue,
            2 => ("Two".to_owned(), "Remove one."),
            more => (more.to_string(), "Keep one and remove the others."),
        };
        let (name, files) = (&first.name, listed(&files));
        sentences.push(format!("{count} files hold {name}: {files}. {what_to_do}"));
    }
    sentences
}

fn is_double(one: &ModInfo, other: &ModInfo) -> bool {
    one.enabled && other.enabled && one.mod_id.is_some() && one.mod_id == other.mod_id
}

/// The name without what switches the mod off.
fn jar_name(file_name: &str) -> &str {
    file_name.trim_end_matches(OFF)
}

fn is_on(file_name: &str) -> bool {
    !file_name.ends_with(OFF)
}

/// "Forge and NeoForge" for Modrinth's `forge` and `neoforge`.
fn loader_names(made_for: &[&'static str]) -> String {
    let names = made_for.iter().map(|loader| {
        let mut kinds = LoaderKind::ALL.into_iter().map(LoaderKind::name);
        kinds
            .find(|name| name.eq_ignore_ascii_case(loader))
            .unwrap_or(loader)
    });
    listed(&names.collect::<Vec<_>>())
}

/// "a", "a and b", "a, b and c".
fn listed(names: &[impl AsRef<str>]) -> String {
    let mut text = String::new();
    for (place, name) in names.iter().enumerate() {
        text += match place {
            0 => "",
            _ if place + 1 == names.len() => " and ",
            _ => ", ",
        };
        text += name.as_ref();
    }
    text
}

#[cfg(test)]
mod tests;

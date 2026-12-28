//! An installation and its file, `installation.toml`.

use serde::{Deserialize, Serialize};

use crate::error::{Error, ErrorKind};
use crate::loader::LoaderKind;
use crate::settings::{FileProblem, take, take_format_version};

/// Prism's uid for the game itself.
pub const MINECRAFT: &str = "net.minecraft";
pub(super) const FILE: &str = "installation.toml";
const FORMAT_VERSION: u32 = 1;

/// A part an installation is made of.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Component {
    /// Prism's.
    pub uid: String,
    pub version: String,
    /// Keys this version doesn't know, written back as they were.
    #[serde(flatten)]
    extra: toml::Table,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Installation {
    /// The name of its folder. The player's title never becomes a path.
    #[serde(skip)]
    pub id: String,
    format_version: u32,
    pub name: String,
    /// `None` is the default from the settings.
    pub memory_mb: Option<u32>,
    /// In their order, with [`MINECRAFT`] among them.
    components: Vec<Component>,
    /// Keys this version doesn't know, written back as they were.
    #[serde(flatten)]
    extra: toml::Table,
}

/// What a copy of the file that parses says.
pub(super) enum Parsed {
    Installation(Installation),
    /// A newer Prism Rust wrote it.
    Newer,
}

impl Installation {
    pub(super) fn new(id: String, name: &str, minecraft: &str, memory_mb: Option<u32>) -> Self {
        Self {
            id,
            format_version: FORMAT_VERSION,
            name: name.to_owned(),
            memory_mb,
            components: vec![Component {
                uid: MINECRAFT.to_owned(),
                version: minecraft.to_owned(),
                extra: toml::Table::new(),
            }],
            extra: toml::Table::new(),
        }
    }

    pub fn components(&self) -> &[Component] {
        &self.components
    }

    /// The version of the game: what `net.minecraft` says.
    pub fn minecraft(&self) -> &str {
        let game = self.components.iter().find(|part| part.uid == MINECRAFT);
        game.map_or("", |part| &part.version)
    }

    pub fn set_minecraft(&mut self, version: &str) {
        let mut parts = self.components.iter_mut();
        if let Some(game) = parts.find(|part| part.uid == MINECRAFT) {
            version.clone_into(&mut game.version);
        }
    }

    /// The mod loader on top of the game, with its version.
    pub fn loader(&self) -> Option<(LoaderKind, &str)> {
        let mut parts = self.components.iter();
        parts.find_map(|part| Some((LoaderKind::from_uid(&part.uid)?, &*part.version)))
    }

    /// There is one at most, right after the game. Every other part stays.
    pub fn set_loader(&mut self, loader: Option<(LoaderKind, &str)>) {
        let mut own = None;
        self.components.retain(|part| {
            let kind = LoaderKind::from_uid(&part.uid);
            if kind.is_some() && kind == loader.map(|(kind, _)| kind) {
                own = Some(part.clone());
            }
            kind.is_none()
        });
        let Some((kind, version)) = loader else {
            return;
        };
        let extra = own.map(|part| part.extra).unwrap_or_default();
        let game = self
            .components
            .iter()
            .position(|part| part.uid == MINECRAFT);
        let part = Component {
            uid: kind.uid().to_owned(),
            version: version.to_owned(),
            extra,
        };
        self.components
            .insert(game.map_or(0, |game| game + 1), part);
    }

    /// Without a name, or without its components, the file is damaged: one cut short looks like that.
    /// A bad `memory_mb` is no more than a missing one.
    pub(super) fn parse(id: &str, bytes: &[u8]) -> Result<Parsed, FileProblem> {
        let mut table: toml::Table = std::str::from_utf8(bytes)?.parse()?;
        let format_version = take_format_version(&mut table)?;
        if format_version > FORMAT_VERSION {
            return Ok(Parsed::Newer);
        }
        let name: String = table.remove("name").ok_or("no name")?.try_into()?;
        if name.trim().is_empty() {
            return Err("an empty name".into());
        }
        let components = table.remove("components").ok_or("no components")?;
        let components: Vec<Component> = components.try_into()?;
        if !components.iter().any(|part| part.uid == MINECRAFT) {
            return Err("no net.minecraft in the components".into());
        }
        Ok(Parsed::Installation(Self {
            id: id.to_owned(),
            format_version,
            name,
            memory_mb: take::<std::num::NonZeroU32>(&mut table, "memory_mb", FILE).map(u32::from),
            components,
            extra: table,
        }))
    }

    pub(super) fn to_toml(&self) -> Result<String, Error> {
        toml::to_string_pretty(self).map_err(|err| {
            Error::new(ErrorKind::Other, "an installation can't be written as TOML")
                .with_source(err)
        })
    }
}

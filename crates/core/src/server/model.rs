//! A server and its file, `server.toml`.

use std::num::{NonZeroU16, NonZeroU32};

use serde::Serialize;

use crate::error::{Error, ErrorKind};
use crate::installation::{Component, MINECRAFT};
use crate::loader::LoaderKind;
use crate::settings::{FileProblem, take, take_format_version};

pub(super) const FILE: &str = "server.toml";
pub const DEFAULT_PORT: u16 = 25565;
pub const DEFAULT_MEMORY_MB: u32 = 2048;
/// The same for a server with a loader, whose mods need more.
pub const LOADER_MEMORY_MB: u32 = 4096;
const FORMAT_VERSION: u32 = 1;

/// What a player says about a new server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewServer {
    pub name: String,
    /// A version id.
    pub minecraft: String,
    /// One at most, with its version.
    pub loader: Option<(LoaderKind, String)>,
    /// `None` is [`DEFAULT_MEMORY_MB`], or [`LOADER_MEMORY_MB`] with a loader.
    pub memory_mb: Option<u32>,
    pub port: u16,
    /// Who becomes an operator at the first start.
    pub operator: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Server {
    /// The name of its folder. The player's title never becomes a path.
    #[serde(skip)]
    pub id: String,
    format_version: u32,
    pub name: String,
    /// `None` is [`DEFAULT_MEMORY_MB`], or [`LOADER_MEMORY_MB`] with a loader.
    pub memory_mb: Option<u32>,
    /// What `server.properties` said last.
    pub port: u16,
    /// Who becomes an operator once the server has started. Gone when the server says it is done.
    pub pending_op: Option<String>,
    /// The player has read how to let friends in from the game.
    #[serde(skip_serializing_if = "is_false")]
    pub join_note_shown: bool,
    /// As an installation's: [`MINECRAFT`], and after it the loader.
    components: Vec<Component>,
    /// Keys this version doesn't know, written back as they were.
    #[serde(flatten)]
    extra: toml::Table,
}

/// What a copy of the file that parses says.
pub(super) enum Parsed {
    Server(Server),
    /// A newer Prism Rust wrote it.
    Newer,
}

impl Server {
    /// Its id comes with its folder, from [`ServerStore::create`](super::ServerStore::create).
    pub fn new(new: NewServer) -> Result<Self, Error> {
        let name = new.name.trim();
        if name.is_empty() {
            return Err(Error::new(ErrorKind::Invalid, "A server needs a name."));
        }
        if let Some(operator) = &new.operator {
            check_player_name(operator)?;
        }
        let mut components = vec![component(MINECRAFT, &new.minecraft)?];
        if let Some((kind, version)) = &new.loader {
            components.push(component(kind.uid(), version)?);
        }
        Ok(Self {
            id: String::new(),
            format_version: FORMAT_VERSION,
            name: name.to_owned(),
            memory_mb: new.memory_mb,
            port: new.port,
            pending_op: new.operator,
            join_note_shown: false,
            components,
            extra: toml::Table::new(),
        })
    }

    pub fn components(&self) -> &[Component] {
        &self.components
    }

    /// The version of the game: what `net.minecraft` says.
    pub fn minecraft(&self) -> &str {
        let game = self.components.iter().find(|part| part.uid == MINECRAFT);
        game.map_or("", |part| &part.version)
    }

    /// The mod loader on top of the game, with its version.
    pub fn loader(&self) -> Option<(LoaderKind, &str)> {
        let mut parts = self.components.iter();
        parts.find_map(|part| Some((LoaderKind::from_uid(&part.uid)?, &*part.version)))
    }

    /// In MiB. A start gives a server whose player chose nothing less when little is free.
    pub fn memory(&self) -> u32 {
        self.memory_mb.unwrap_or(match self.loader() {
            Some(_) => LOADER_MEMORY_MB,
            None => DEFAULT_MEMORY_MB,
        })
    }

    /// Without a name, or without its components, the file is damaged: one cut short looks like that.
    /// Any other bad value is no more than a missing one.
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
        Ok(Parsed::Server(Self {
            id: id.to_owned(),
            format_version,
            name,
            memory_mb: take::<NonZeroU32>(&mut table, "memory_mb", FILE).map(u32::from),
            port: take::<NonZeroU16>(&mut table, "port", FILE).map_or(DEFAULT_PORT, u16::from),
            // It becomes a command, so what isn't a name must not get there.
            pending_op: take::<String>(&mut table, "pending_op", FILE)
                .filter(|name| check_player_name(name).is_ok()),
            join_note_shown: take(&mut table, "join_note_shown", FILE).unwrap_or_default(),
            components,
            extra: table,
        }))
    }

    pub(super) fn to_toml(&self) -> Result<String, Error> {
        toml::to_string_pretty(self).map_err(|err| {
            Error::new(ErrorKind::Other, "a server can't be written as TOML").with_source(err)
        })
    }
}

fn is_false(it: &bool) -> bool {
    !it
}

/// `Component` can only be read, so this reads one.
fn component(uid: &str, version: &str) -> Result<Component, Error> {
    let table: toml::Table = [("uid", uid), ("version", version)]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value.into()))
        .collect();
    table
        .try_into()
        .map_err(|err| Error::new(ErrorKind::Other, "a part of a server").with_source(err))
}

/// Mojang's rule. A server resolves the name itself.
pub fn check_player_name(name: &str) -> Result<(), Error> {
    let is_letter = |letter: char| letter.is_ascii_alphanumeric() || letter == '_';
    if (3..=16).contains(&name.len()) && name.chars().all(is_letter) {
        Ok(())
    } else {
        let words = "Names are 3 to 16 letters, digits or underscores.";
        Err(Error::new(ErrorKind::Invalid, words))
    }
}

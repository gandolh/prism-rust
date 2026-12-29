//! The two forms of the Servers screen: a new server's, and the settings of one there is.

use prism_rust_core::error::Error;
use prism_rust_core::meta::manifest::{VersionManifest, VersionSupport, VersionType};
use prism_rust_core::server::properties::{ONLINE_MODE, Properties};
use prism_rust_core::server::{DEFAULT_PORT, NewServer, check_player_name};

use super::super::Choice;
use super::super::settings::{MemoryPicker, size_of};
use crate::messages::{self, Failure};

const PVP: &str = "pvp";
/// In the order of the numbers that stood for them before 1.14.
const GAME_MODES: [&str; 4] = ["survival", "creative", "adventure", "spectator"];
const DIFFICULTIES: [&str; 4] = ["peaceful", "easy", "normal", "hard"];

/// The versions a server can be made of, newest first, each with whether it is a snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Versions {
    latest: String,
    all: Vec<(String, bool)>,
}

impl From<VersionManifest> for Versions {
    fn from(manifest: VersionManifest) -> Self {
        let playable = manifest.versions.into_iter();
        let playable = playable.filter(|entry| entry.support() == VersionSupport::Playable);
        Self {
            latest: manifest.latest.release,
            all: playable
                .map(|entry| (entry.id, entry.kind != VersionType::Release))
                .collect(),
        }
    }
}

impl Versions {
    fn is_snapshot(&self, id: &str) -> bool {
        self.all
            .iter()
            .any(|(one, snapshot)| one == id && *snapshot)
    }
}

pub enum List {
    Loading,
    Failed(Failure),
    Ready(Versions),
}

pub struct NewForm {
    name: String,
    versions: List,
    /// Empty until there is a list to pick from.
    version: String,
    snapshots: bool,
    memory_mb: Option<u32>,
    accepts_eula: bool,
    makes_operator: bool,
    operator: String,
    name_problem: String,
    operator_problem: String,
}

impl NewForm {
    /// `player` is who plays now.
    pub fn new(player: &str) -> Self {
        Self {
            name: messages::NEW_SERVER.to_owned(),
            versions: List::Loading,
            version: String::new(),
            snapshots: false,
            memory_mb: None,
            accepts_eula: false,
            makes_operator: true,
            operator: player.to_owned(),
            name_problem: String::new(),
            operator_problem: String::new(),
        }
    }

    pub fn rename(&mut self, name: String) {
        self.name = name;
        self.name_problem.clear();
    }

    pub fn name_operator(&mut self, name: String) {
        self.operator = name;
        self.operator_problem.clear();
    }

    pub fn set_makes_operator(&mut self, on: bool) {
        self.makes_operator = on;
        self.operator_problem.clear();
    }

    pub fn set_accepts_eula(&mut self, on: bool) {
        self.accepts_eula = on;
    }

    pub fn pick_version(&mut self, version: String) {
        self.version = version;
    }

    pub fn pick_memory(&mut self, id: &str) {
        self.memory_mb = size_of(id);
    }

    pub fn show_snapshots(&mut self, on: bool) {
        self.snapshots = on;
        self.fit_version();
    }

    pub fn set_versions(&mut self, versions: Result<Versions, Failure>) {
        self.versions = versions.map_or_else(List::Failed, List::Ready);
        self.fit_version();
    }

    /// Whether the list has to be asked for again.
    pub fn retry(&mut self) -> bool {
        let has_failed = matches!(self.versions, List::Failed(_));
        if has_failed {
            self.versions = List::Loading;
        }
        has_failed
    }

    /// Keeps the version to one the picker shows: Mojang's latest release until another is picked.
    fn fit_version(&mut self) {
        let List::Ready(versions) = &self.versions else {
            return;
        };
        if self.version.is_empty() || !self.snapshots && versions.is_snapshot(&self.version) {
            self.version.clone_from(&versions.latest);
        }
    }

    /// What to make, or `None` when a field says why not.
    pub fn read(&mut self) -> Option<Wanted> {
        let name = self.name.trim();
        let operator =
            Some(self.operator.trim()).filter(|name| self.makes_operator && !name.is_empty());
        if name.is_empty() {
            self.name_problem = messages::NO_SERVER_NAME.to_owned();
        }
        if let Some(Err(err)) = operator.map(check_player_name) {
            err.sentence().clone_into(&mut self.operator_problem);
        }
        let is_whole = self.name_problem.is_empty() && self.operator_problem.is_empty();
        is_whole.then(|| Wanted {
            server: NewServer {
                name: name.to_owned(),
                minecraft: self.version.clone(),
                memory_mb: self.memory_mb,
                port: DEFAULT_PORT,
                operator: operator.map(str::to_owned),
            },
            with_snapshots: self.snapshots,
            accepts_eula: self.accepts_eula,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn operator(&self) -> &str {
        &self.operator
    }

    pub fn makes_operator(&self) -> bool {
        self.makes_operator
    }

    pub fn accepts_eula(&self) -> bool {
        self.accepts_eula
    }

    pub fn snapshots(&self) -> bool {
        self.snapshots
    }

    pub fn name_problem(&self) -> &str {
        &self.name_problem
    }

    pub fn operator_problem(&self) -> &str {
        &self.operator_problem
    }

    pub fn versions(&self) -> Vec<Choice> {
        let List::Ready(versions) = &self.versions else {
            return Vec::new();
        };
        let shown = versions.all.iter();
        shown
            .filter(|(_, snapshot)| self.snapshots || !snapshot)
            .map(|(id, snapshot)| {
                Choice::new(&**id, &**id, if *snapshot { "snapshot" } else { "" })
            })
            .collect()
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn version_text(&self) -> &str {
        match (&self.versions, &*self.version) {
            (List::Loading, "") => messages::LOADING_VERSIONS,
            (_, "") => messages::NO_VERSIONS,
            (_, version) => version,
        }
    }

    pub fn can_pick_version(&self) -> bool {
        matches!(self.versions, List::Ready(_))
    }

    /// Why there is no list to pick from, or empty.
    pub fn list_problem(&self) -> String {
        match &self.versions {
            List::Failed(failure) => format!("{}\n{}", messages::LIST_FAILED, failure.words),
            _ => String::new(),
        }
    }

    pub fn memory(&self, total_mb: u32) -> MemoryPicker {
        MemoryPicker::new(messages::USUAL_SERVER_MEMORY, self.memory_mb, total_mb)
    }
}

/// A server to make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub server: NewServer,
    pub with_snapshots: bool,
    /// The player's own yes to Mojang's EULA.
    pub accepts_eula: bool,
}

/// What to save of a server's settings: only what the player changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changes {
    pub properties: Vec<(String, String)>,
    pub pvp: Option<bool>,
    pub memory_mb: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Words(&'static [&'static str]),
    Switch,
}

/// A line of the settings form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: Kind,
    pub value: String,
    saved: String,
    /// Why the value can't be saved, or empty.
    pub problem: String,
}

impl Field {
    fn new(key: &'static str, saved: &str) -> Self {
        let (label, kind) = match key {
            "motd" => ("Message in the server list (motd)", Kind::Text),
            "gamemode" => ("Game mode", Kind::Words(&GAME_MODES)),
            "difficulty" => ("Difficulty", Kind::Words(&DIFFICULTIES)),
            "max-players" => ("Most players (max-players)", Kind::Text),
            "server-port" => ("Port (server-port)", Kind::Text),
            ONLINE_MODE => ("Check players' accounts (online mode)", Kind::Switch),
            "level-seed" => ("World seed, for a world that isn't made yet", Kind::Text),
            "view-distance" => ("View distance", Kind::Text),
            "simulation-distance" => ("Simulation distance", Kind::Text),
            PVP => ("Players can hurt each other (PvP)", Kind::Switch),
            // A setting core learned after this was written.
            other => (other, Kind::Text),
        };
        let shown = match kind {
            // As servers before 1.14 write them.
            Kind::Words(words) => {
                let number = saved.trim().parse().ok();
                let word = number.and_then(|number: usize| words.get(number));
                word.map_or_else(|| saved.trim().to_lowercase(), |word| (*word).to_owned())
            }
            Kind::Switch => saved.trim().eq_ignore_ascii_case("true").to_string(),
            Kind::Text => saved.to_owned(),
        };
        Self {
            key,
            label,
            kind,
            value: shown.clone(),
            saved: shown,
            problem: String::new(),
        }
    }

    pub fn choices(&self) -> Vec<Choice> {
        let Kind::Words(words) = self.kind else {
            return Vec::new();
        };
        let rows = words.iter();
        rows.map(|word| Choice::new(*word, in_words(word), ""))
            .collect()
    }

    /// The value as a person reads it.
    pub fn text(&self) -> String {
        match self.kind {
            Kind::Words(_) => in_words(&self.value),
            _ => self.value.clone(),
        }
    }

    pub fn is_on(&self) -> bool {
        self.value == "true"
    }

    /// Of what this value does.
    pub fn warning(&self) -> &'static str {
        if self.key == ONLINE_MODE && !self.is_on() {
            messages::ONLINE_MODE_OFF
        } else {
            ""
        }
    }

    fn has_changed(&self) -> bool {
        self.value != self.saved
    }
}

/// "survival" as "Survival".
fn in_words(word: &str) -> String {
    let mut letters = word.chars();
    let first = letters.next().map(|letter| letter.to_ascii_uppercase());
    first.into_iter().chain(letters).collect()
}

pub struct SettingsForm {
    pub id: String,
    properties: Properties,
    pub fields: Vec<Field>,
    memory_mb: Option<u32>,
    /// What came of asking the running server about PvP.
    pub told: String,
}

impl SettingsForm {
    pub fn new(id: String, properties: Properties, memory_mb: Option<u32>) -> Self {
        let mut fields: Vec<Field> = properties
            .settings()
            .into_iter()
            .map(|(key, value)| Field::new(key, value))
            .collect();
        fields.extend(properties.get(PVP).map(|value| Field::new(PVP, value)));
        Self {
            id,
            fields,
            properties,
            memory_mb,
            told: String::new(),
        }
    }

    pub fn set(&mut self, key: &str, value: String) {
        if let Some(field) = self.fields.iter_mut().find(|field| field.key == key) {
            field.value = value;
            field.problem.clear();
        }
    }

    pub fn pick_memory(&mut self, id: &str) {
        self.memory_mb = size_of(id);
    }

    /// PvP is a rule of the running game, and not among the settings.
    pub fn has_pvp_rule(&self) -> bool {
        self.properties.get(PVP).is_none()
    }

    /// `None` when a field says why it can't be saved.
    pub fn read(&mut self) -> Option<Changes> {
        let mut trial = self.properties.clone();
        let mut changes = Changes {
            properties: Vec::new(),
            pvp: None,
            memory_mb: self.memory_mb,
        };
        let mut is_whole = true;
        for field in self.fields.iter_mut().filter(|field| field.has_changed()) {
            if field.key == PVP {
                changes.pvp = Some(field.is_on());
                continue;
            }
            let value = match field.kind {
                Kind::Text if field.key != "motd" => field.value.trim(),
                _ => &field.value,
            };
            match trial.change(field.key, value) {
                Ok(()) => changes
                    .properties
                    .push((field.key.to_owned(), value.to_owned())),
                Err(err) => {
                    is_whole = false;
                    field.problem = refusal(&err);
                }
            }
        }
        is_whole.then_some(changes)
    }

    pub fn memory(&self, total_mb: u32) -> MemoryPicker {
        MemoryPicker::new(messages::USUAL_SERVER_MEMORY, self.memory_mb, total_mb)
    }
}

fn refusal(err: &Error) -> String {
    err.sentence().to_owned()
}

//! The two forms of the Servers screen: a new server's, and the settings of one there is.

use prism_rust_core::error::Error;
use prism_rust_core::installation::Installation;
use prism_rust_core::loader::{LoaderKind, LoaderSupport, Side, support};
use prism_rust_core::meta::manifest::{VersionManifest, VersionSupport, VersionType};
use prism_rust_core::modplatform::modrinth::Choices;
use prism_rust_core::server::mods::ServerPack;
use prism_rust_core::server::properties::{ONLINE_MODE, Properties};
use prism_rust_core::server::{DEFAULT_PORT, NewServer, Server, check_player_name, not_yet};

use super::super::Choice;
use super::super::modpacks::Optional;
use super::super::settings::{MemoryPicker, size_of};
use super::Effect;
use super::loader::LoaderPicker;
use crate::messages::{self, Failure};

const PVP: &str = "pvp";
/// In the order of the numbers that stood for them before 1.14.
const GAME_MODES: [&str; 4] = ["survival", "creative", "adventure", "spectator"];
const DIFFICULTIES: [&str; 4] = ["peaceful", "easy", "normal", "hard"];

/// A mod loader and its version, if there is one.
type Loader = Option<(LoaderKind, String)>;

/// The versions a server can be made of, newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Versions {
    latest: String,
    all: Vec<Version>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Version {
    id: String,
    is_snapshot: bool,
    /// Those this build makes a server of it with.
    loaders: Vec<LoaderKind>,
}

impl From<VersionManifest> for Versions {
    fn from(manifest: VersionManifest) -> Self {
        let playable = manifest.versions.into_iter();
        let playable = playable.filter(|entry| entry.support() == VersionSupport::Playable);
        Self {
            latest: manifest.latest.release,
            all: playable
                .map(|entry| {
                    let is_offered = |kind: &LoaderKind| {
                        support(*kind, Side::Server, &entry) == LoaderSupport::Yes
                    };
                    Version {
                        loaders: LoaderKind::ALL.into_iter().filter(is_offered).collect(),
                        is_snapshot: entry.kind != VersionType::Release,
                        id: entry.id,
                    }
                })
                .collect(),
        }
    }
}

impl Versions {
    fn find(&self, id: &str) -> Option<&Version> {
        self.all.iter().find(|version| version.id == id)
    }

    fn is_snapshot(&self, id: &str) -> bool {
        self.find(id).is_some_and(|version| version.is_snapshot)
    }
}

pub enum List {
    Loading,
    Failed(Failure),
    Ready(Versions),
}

/// What the new server is made of, in the order of the tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MadeOf {
    Nothing,
    Installation,
    Pack,
}

impl MadeOf {
    pub const ALL: [Self; 3] = [Self::Nothing, Self::Installation, Self::Pack];

    pub fn text(self) -> &'static str {
        match self {
            Self::Nothing => "New",
            Self::Installation => "From an installation",
            Self::Pack => "From a modpack file",
        }
    }

    /// Under the tabs, for the picked one.
    fn note(self) -> &'static str {
        match self {
            Self::Nothing => "",
            Self::Installation => messages::FROM_INSTALLATION,
            Self::Pack => messages::FROM_PACK,
        }
    }
}

/// A modpack's file, on its way or read.
enum PackFile {
    None,
    /// The file dialog is open.
    Picking,
    Reading,
    /// With the paths of the optional files to have.
    Ready(Box<ServerPack>, Vec<String>),
}

pub struct NewForm {
    name: String,
    /// Until the player types a name it is the installation's or the modpack's.
    has_own_name: bool,
    made_of: MadeOf,
    installation: Option<Installation>,
    pack: PackFile,
    pub loader: LoaderPicker,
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
            has_own_name: false,
            made_of: MadeOf::Nothing,
            installation: None,
            pack: PackFile::None,
            loader: LoaderPicker::default(),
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
        self.has_own_name = true;
        self.name_problem.clear();
    }

    fn fit_name(&mut self) {
        if self.has_own_name {
            return;
        }
        let name = match (self.made_of, &self.installation, &self.pack) {
            (MadeOf::Installation, Some(installation), _) => &*installation.name,
            (MadeOf::Pack, _, PackFile::Ready(pack, _)) => &*pack.plan.name,
            _ => messages::NEW_SERVER,
        };
        name.clone_into(&mut self.name);
        self.name_problem.clear();
    }

    pub fn make_of(&mut self, made_of: MadeOf) {
        self.made_of = made_of;
        self.fit_name();
    }

    pub fn pick_installation(&mut self, installation: Option<Installation>) {
        self.installation = installation;
        self.fit_name();
    }

    /// The file dialog opens, unless a modpack is on its way already.
    pub fn choose_file(&mut self) -> bool {
        let can_choose = self.can_choose_file();
        if can_choose {
            self.pack = PackFile::Picking;
        }
        can_choose
    }

    /// Whether the form waits for the answer of the dialog.
    pub fn take_file(&mut self, is_picked: bool) -> bool {
        let waits = matches!(self.pack, PackFile::Picking);
        if waits {
            self.pack = if is_picked {
                PackFile::Reading
            } else {
                PackFile::None
            };
        }
        waits && is_picked
    }

    /// Why it can't be used, if the form still waits for it.
    pub fn take_pack(&mut self, read: Result<Box<ServerPack>, Failure>) -> Option<Failure> {
        if !matches!(self.pack, PackFile::Reading) {
            return None;
        }
        match read {
            Ok(pack) => {
                self.pack = PackFile::Ready(pack, Vec::new());
                self.fit_name();
                None
            }
            Err(failure) => {
                self.pack = PackFile::None;
                Some(failure)
            }
        }
    }

    pub fn tick(&mut self, path: String, on: bool) {
        if let PackFile::Ready(_, optional) = &mut self.pack {
            optional.retain(|one| *one != path);
            if on {
                optional.push(path);
            }
        }
    }

    /// Keeps the loader to the version of the game, and asks for the versions that takes.
    pub fn fit_loader(&mut self) -> Vec<Effect> {
        let List::Ready(versions) = &self.versions else {
            return Vec::new();
        };
        let version = versions.find(&self.version);
        let offered = version.map_or_else(Vec::new, |version| version.loaders.clone());
        self.loader.play_on(&self.version, offered);
        let kinds = self.loader.fit();
        self.load(kinds)
    }

    pub fn open_loaders(&mut self) -> Vec<Effect> {
        let kinds = self.loader.open();
        self.load(kinds)
    }

    fn load(&self, kinds: Vec<LoaderKind>) -> Vec<Effect> {
        let load = |kind| Effect::LoadLoader(kind, self.version.clone());
        kinds.into_iter().map(load).collect()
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

    /// The version of the game, the loader and where the files come from. `None` while one is missing.
    fn parts(&self) -> Option<(String, Loader, Origin)> {
        match self.made_of {
            MadeOf::Nothing if self.version.is_empty() => None,
            MadeOf::Nothing => {
                let loader = self.loader.picked().ok()?;
                Some((self.version.clone(), loader, Origin::Nothing))
            }
            MadeOf::Installation => {
                let from = self.installation.as_ref()?;
                let loader = from.loader();
                let loader = loader.map(|(kind, version)| (kind, version.to_owned()));
                let origin = Origin::Installation(from.id.clone());
                Some((from.minecraft().to_owned(), loader, origin))
            }
            MadeOf::Pack => {
                let PackFile::Ready(pack, optional) = &self.pack else {
                    return None;
                };
                let choices = Choices {
                    optional: optional.clone(),
                    hosts: Vec::new(),
                };
                let plan = &pack.plan;
                let origin = Origin::Pack(pack.clone(), choices);
                Some((plan.minecraft.clone(), plan.loader.clone(), origin))
            }
        }
    }

    /// Whether there is enough to make a server of.
    pub fn is_ready(&self) -> bool {
        self.installation_problem().is_empty() && self.parts().is_some()
    }

    /// What to make, or `None` when a field says why not.
    pub fn read(&mut self) -> Option<Wanted> {
        if !self.is_ready() {
            return None;
        }
        let (minecraft, loader, origin) = self.parts()?;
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
                minecraft,
                loader,
                memory_mb: self.memory_mb,
                port: DEFAULT_PORT,
                operator: operator.map(str::to_owned),
            },
            origin,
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
            .filter(|version| self.snapshots || !version.is_snapshot)
            .map(
                |Version {
                     id, is_snapshot, ..
                 }| {
                    Choice::new(&**id, &**id, if *is_snapshot { "snapshot" } else { "" })
                },
            )
            .collect()
    }

    pub fn made_of(&self) -> MadeOf {
        self.made_of
    }

    pub fn note(&self) -> &'static str {
        self.made_of.note()
    }

    pub fn installation(&self) -> Option<&Installation> {
        self.installation.as_ref()
    }

    /// Why no server can be made of the picked installation, or empty.
    pub fn installation_problem(&self) -> String {
        let installation = self.installation.as_ref();
        let installation = installation.filter(|_| self.made_of == MadeOf::Installation);
        let (Some(installation), List::Ready(versions)) = (installation, &self.versions) else {
            return String::new();
        };
        let game = installation.minecraft();
        let version = versions.find(game);
        match installation.loader() {
            Some((kind, _)) if version.is_some_and(|version| !version.loaders.contains(&kind)) => {
                not_yet(kind, game).sentence().to_owned()
            }
            _ => String::new(),
        }
    }

    pub fn can_choose_file(&self) -> bool {
        matches!(self.pack, PackFile::None | PackFile::Ready(..))
    }

    /// The modpack that was read, or how far that is.
    pub fn pack_text(&self) -> String {
        match &self.pack {
            PackFile::None | PackFile::Picking => messages::NO_FILE.to_owned(),
            PackFile::Reading => messages::READING_PACK.to_owned(),
            PackFile::Ready(pack, _) => {
                let plan = &pack.plan;
                let loader = plan.loader.as_ref();
                let loader = loader.map(|(kind, version)| (*kind, version.as_str()));
                format!(
                    "{}: {}",
                    plan.name,
                    messages::plays(&plan.minecraft, loader)
                )
            }
        }
    }

    pub fn optional_text(&self) -> String {
        match &self.pack {
            PackFile::Ready(pack, _) if !pack.plan.optional.is_empty() => {
                messages::choose_files(&pack.plan.name)
            }
            _ => String::new(),
        }
    }

    pub fn optional(&self) -> Vec<Optional> {
        let PackFile::Ready(pack, ticked) = &self.pack else {
            return Vec::new();
        };
        let files = pack.plan.optional.iter().map(|file| Optional {
            path: file.path.clone(),
            text: messages::optional_file(&file.path, file.size),
            on: ticked.contains(&file.path),
        });
        files.collect()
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
        let has_loader = match (self.made_of, &self.installation, &self.pack) {
            (MadeOf::Nothing, ..) => !self.loader.kind().is_empty(),
            (MadeOf::Installation, Some(from), _) => from.loader().is_some(),
            (MadeOf::Pack, _, PackFile::Ready(pack, _)) => pack.plan.loader.is_some(),
            _ => false,
        };
        MemoryPicker::new(
            messages::server_memory(has_loader),
            self.memory_mb,
            total_mb,
        )
    }
}

/// Where a new server's files come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    Nothing,
    /// The installation's id.
    Installation(String),
    Pack(Box<ServerPack>, Choices),
}

/// A server to make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub server: NewServer,
    pub origin: Origin,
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
    has_loader: bool,
    /// What came of asking the running server about PvP.
    pub told: String,
}

impl SettingsForm {
    pub fn new(server: &Server, properties: Properties) -> Self {
        let mut fields: Vec<Field> = properties
            .settings()
            .into_iter()
            .map(|(key, value)| Field::new(key, value))
            .collect();
        fields.extend(properties.get(PVP).map(|value| Field::new(PVP, value)));
        Self {
            id: server.id.clone(),
            fields,
            properties,
            memory_mb: server.memory_mb,
            has_loader: server.loader().is_some(),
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
        let usual = messages::server_memory(self.has_loader);
        MemoryPicker::new(usual, self.memory_mb, total_mb)
    }
}

fn refusal(err: &Error) -> String {
    err.sentence().to_owned()
}

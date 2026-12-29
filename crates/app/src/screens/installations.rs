//! The Installations screen: the list, the form that makes or changes one, and the question before
//! one is deleted. [`InstallationsScreen::handle`] takes what happened and says what to do.

use std::collections::HashMap;
use std::collections::hash_map::Entry as Slot;

use prism_rust_core::installation::Entry;
use prism_rust_core::loader::{
    LoaderKind, LoaderSupport, LoaderVersion, Side, default_version, no_version, support,
};
use prism_rust_core::meta::manifest::{VersionManifest, VersionSupport, VersionType};

use super::Choice;
use super::settings::{MemoryPicker, size_of};
use crate::messages::{self, Failure};

/// Its ads fund Forge. Forge asks launchers not to install it for the player, which this one does, so
/// the form leads there.
pub const FORGE_PAGE: &str = "https://files.minecraftforge.net/";

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    // From the list.
    New,
    Edit(String),
    OpenFolder(String),
    AskDelete(String),
    // From the question.
    Delete,
    Keep,
    // From the form.
    Rename(String),
    PickVersion(String),
    ShowSnapshots(bool),
    /// The loaders' picker opens: its rows say which of them have a version for this game.
    OpenLoaders,
    /// A loader's uid, or nothing for none.
    PickLoader(String),
    PickLoaderVersion(String),
    RetryLoader,
    PickMemory(String),
    Retry,
    Save,
    Leave,
    // From the workers.
    Listed(Result<Vec<Entry>, Failure>),
    Versions(Result<Versions, Failure>),
    /// A loader's versions for this version of the game.
    LoaderVersions {
        kind: LoaderKind,
        game: String,
        listed: Result<Vec<LoaderVersion>, Failure>,
    },
    /// All the memory of this computer.
    Memory(u32),
    /// The save or the delete is done. The new list came before this.
    Done,
    Failed(Failure),
}

/// What the caller has to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    LoadVersions,
    /// The versions of each of these, for this version of the game.
    LoadLoaders {
        kinds: Vec<LoaderKind>,
        game: String,
    },
    /// Without an id it is a new one.
    Save {
        id: Option<String>,
        name: String,
        version: String,
        loader: Option<(LoaderKind, String)>,
        memory_mb: Option<u32>,
    },
    Delete(String),
    /// The game's folder, or the installation's own when only that is left to look at.
    OpenFolder {
        id: String,
        game: bool,
    },
}

/// The versions this build plays, newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Versions {
    latest: String,
    all: Vec<Listed>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Listed {
    id: String,
    snapshot: bool,
    /// Those this build puts on it.
    loaders: [Option<LoaderKind>; 4],
}

impl From<VersionManifest> for Versions {
    fn from(manifest: VersionManifest) -> Self {
        let playable = manifest
            .versions
            .into_iter()
            .filter(|entry| entry.support() == VersionSupport::Playable);
        Self {
            latest: manifest.latest.release,
            all: playable
                .map(|entry| Listed {
                    snapshot: entry.kind != VersionType::Release,
                    loaders: LoaderKind::ALL.map(|kind| {
                        let support = support(kind, Side::Client, &entry);
                        (support == LoaderSupport::Yes).then_some(kind)
                    }),
                    id: entry.id,
                })
                .collect(),
        }
    }
}

impl Versions {
    fn place(&self, id: &str) -> Option<usize> {
        self.all.iter().position(|version| version.id == id)
    }

    fn is_snapshot(&self, id: &str) -> bool {
        self.place(id).is_some_and(|place| self.all[place].snapshot)
    }

    /// Mojang's latest release, or the first one listed should that be missing.
    pub fn latest_release(&self) -> Option<&str> {
        let latest = self.all.iter().find(|version| version.id == self.latest);
        let version = latest.or_else(|| self.all.iter().find(|version| !version.snapshot));
        version.map(|version| version.id.as_str())
    }

    /// The finished ones, newest first.
    pub fn releases(&self) -> impl Iterator<Item = &str> {
        let releases = self.all.iter().filter(|version| !version.snapshot);
        releases.map(|version| version.id.as_str())
    }

    fn loaders(&self, id: &str) -> impl Iterator<Item = LoaderKind> {
        let version = self.place(id).map(|place| self.all[place].loaders);
        version.into_iter().flatten().flatten()
    }

    fn is_older(&self, id: &str, than: &str) -> bool {
        matches!((self.place(id), self.place(than)), (Some(id), Some(than)) if id > than)
    }
}

enum List {
    Loading,
    Failed(Failure),
    Ready(Versions),
}

/// What a loader's server says it has for one version of the game.
enum LoaderList {
    Loading,
    Failed(Failure),
    /// Newest first. Empty when it has none for that game.
    Ready(Vec<LoaderVersion>),
}

struct Form {
    /// `None` for a new installation.
    id: Option<String>,
    name: String,
    /// Until the player types a name it is the version's.
    has_own_name: bool,
    /// Empty until there is a list to pick from.
    version: String,
    /// The one it has now. Empty for a new installation.
    saved_version: String,
    loader: Option<LoaderKind>,
    /// Empty until there is a list to take the recommended one from.
    loader_version: String,
    /// The version of the game that `loader_version` is for.
    loader_game: String,
    saved_loader: Option<(LoaderKind, String)>,
    /// What was asked for since the form opened.
    loader_lists: HashMap<(LoaderKind, String), LoaderList>,
    memory_mb: Option<u32>,
    snapshots: bool,
    problem: &'static str,
}

/// A line of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub note: String,
    /// Otherwise it can be opened or deleted only.
    pub usable: bool,
}

pub struct InstallationsScreen {
    /// `None` until they are read.
    entries: Option<Vec<Entry>>,
    versions: List,
    total_mb: u32,
    form: Option<Form>,
    /// The one the question is about.
    asking: Option<String>,
    /// A save or a delete is on its way.
    busy: bool,
    /// The Play screen is starting a game.
    game_starts: bool,
    problem: Option<Failure>,
}

impl InstallationsScreen {
    /// It starts out loading the versions and the installations, so the caller does that first.
    pub fn new() -> Self {
        Self {
            entries: None,
            versions: List::Loading,
            total_mb: 0,
            form: None,
            asking: None,
            busy: false,
            game_starts: false,
            problem: None,
        }
    }

    pub fn handle(&mut self, event: Event) -> Option<Effect> {
        match event {
            Event::New if self.can_change() => return self.open_form(None),
            Event::Edit(id) if self.can_change() => return self.open_form(Some(&id)),
            Event::OpenFolder(id) => {
                self.problem = None;
                let game = self.find(&id).is_some_and(is_ready);
                return Some(Effect::OpenFolder { id, game });
            }
            Event::AskDelete(id) if self.can_change() => {
                self.problem = None;
                self.asking = Some(id);
            }
            Event::Delete if !self.busy && !self.game_starts => {
                let id = self.asking.take()?;
                self.busy = true;
                return Some(Effect::Delete(id));
            }
            Event::Keep => self.asking = None,
            Event::Save if self.can_save() => return self.save(),
            Event::Leave if !self.busy => self.form = None,
            Event::Retry if matches!(self.versions, List::Failed(_)) => {
                self.versions = List::Loading;
                return Some(Effect::LoadVersions);
            }
            Event::Listed(Ok(entries)) => self.entries = Some(entries),
            Event::Listed(Err(failure)) => self.problem = Some(failure),
            Event::Versions(Ok(versions)) => {
                self.versions = List::Ready(versions);
                self.show_saved_version();
                return self.fit();
            }
            Event::Versions(Err(failure)) => self.versions = List::Failed(failure),
            Event::Memory(total_mb) => self.total_mb = total_mb,
            Event::Done if self.busy => {
                self.busy = false;
                self.form = None;
            }
            Event::Failed(failure) => {
                self.busy = false;
                self.problem = Some(failure);
            }
            event => return self.change_form(event),
        }
        None
    }

    fn change_form(&mut self, event: Event) -> Option<Effect> {
        let form = self.form.as_mut()?;
        match event {
            Event::Rename(name) => {
                form.name = name;
                form.has_own_name = true;
                form.problem = "";
            }
            Event::PickVersion(version) => form.version = version,
            Event::ShowSnapshots(on) => form.snapshots = on,
            Event::PickMemory(id) => form.memory_mb = size_of(&id),
            Event::PickLoader(uid) => {
                let kind = LoaderKind::from_uid(&uid);
                if kind.is_some_and(|kind| form.has_none(kind)) {
                    return None;
                }
                if form.loader != kind {
                    form.loader = kind;
                    form.loader_version.clear();
                }
            }
            Event::PickLoaderVersion(version) => form.loader_version = version,
            Event::LoaderVersions { kind, game, listed } => {
                let list = match listed {
                    Ok(versions) => LoaderList::Ready(versions),
                    Err(failure) => LoaderList::Failed(failure),
                };
                form.loader_lists.insert((kind, game), list);
            }
            Event::RetryLoader => {
                let key = (form.loader?, form.version.clone());
                if matches!(form.loader_lists.get(&key), Some(LoaderList::Failed(_))) {
                    form.loader_lists.remove(&key);
                }
            }
            Event::OpenLoaders => {
                let List::Ready(versions) = &self.versions else {
                    return None;
                };
                let failed = |list: &LoaderList| matches!(list, LoaderList::Failed(_));
                form.loader_lists.retain(|_, list| !failed(list));
                let offered: Vec<_> = versions.loaders(&form.version).collect();
                return form.ask_for(offered);
            }
            // Asked for by a control that was on its way out.
            _ => return None,
        }
        self.fit()
    }

    /// Keeps what the form has picked to what there is, and asks for the list that takes.
    fn fit(&mut self) -> Option<Effect> {
        self.fit_version();
        let form = self.form.as_mut()?;
        form.fit_loader();
        let missing = form.loader.filter(|_| !form.version.is_empty());
        form.ask_for(missing)
    }

    fn open_form(&mut self, id: Option<&str>) -> Option<Effect> {
        let mut form = Form {
            id: None,
            name: String::new(),
            has_own_name: false,
            version: String::new(),
            saved_version: String::new(),
            loader: None,
            loader_version: String::new(),
            loader_game: String::new(),
            saved_loader: None,
            loader_lists: HashMap::new(),
            memory_mb: None,
            snapshots: false,
            problem: "",
        };
        if let Some(id) = id {
            let Some(Entry::Ready(installation)) = self.find(id) else {
                return None;
            };
            form.id = Some(id.to_owned());
            form.name.clone_from(&installation.name);
            form.has_own_name = true;
            installation.minecraft().clone_into(&mut form.version);
            form.saved_version.clone_from(&form.version);
            let loader = installation.loader();
            form.loader = loader.map(|(kind, _)| kind);
            form.saved_loader = loader.map(|(kind, version)| (kind, version.to_owned()));
            form.memory_mb = installation.memory_mb;
        }
        self.problem = None;
        self.form = Some(form);
        self.show_saved_version();
        self.fit()
    }

    /// A snapshot the installation has already is among the rows from the start.
    fn show_saved_version(&mut self) {
        if let (Some(form), List::Ready(versions)) = (&mut self.form, &self.versions) {
            form.snapshots |= versions.is_snapshot(&form.saved_version);
        }
    }

    /// Keeps the form's version to one the picker shows, or to the one the installation has.
    fn fit_version(&mut self) {
        let (Some(form), List::Ready(versions)) = (&mut self.form, &self.versions) else {
            return;
        };
        let is_saved = form.version == form.saved_version;
        let is_hidden = !form.snapshots && versions.is_snapshot(&form.version);
        if form.version.is_empty() || is_hidden && !is_saved {
            let latest = versions.latest_release().unwrap_or_default();
            form.version = if form.id.is_some() {
                form.saved_version.clone()
            } else {
                latest.to_owned()
            };
        }
        if !form.has_own_name {
            form.name.clone_from(&form.version);
        }
    }

    fn save(&mut self) -> Option<Effect> {
        let form = self.form.as_mut()?;
        let name = form.name.trim();
        if name.is_empty() {
            form.problem = messages::NO_NAME;
            return None;
        }
        self.busy = true;
        self.problem = None;
        Some(Effect::Save {
            id: form.id.clone(),
            name: name.to_owned(),
            version: form.version.clone(),
            loader: form.loader.map(|kind| (kind, form.loader_version.clone())),
            memory_mb: form.memory_mb,
        })
    }

    /// While a game is being started, nothing may change under it. Whether that is news.
    pub fn set_game_starts(&mut self, starts: bool) -> bool {
        std::mem::replace(&mut self.game_starts, starts) != starts
    }

    fn find(&self, id: &str) -> Option<&Entry> {
        let mut entries = self.entries.iter().flatten();
        entries.find(|entry| id_of(entry) == id)
    }

    pub fn is_busy(&self) -> bool {
        self.busy
    }

    /// Whether the list's buttons work.
    pub fn can_change(&self) -> bool {
        !self.busy && !self.game_starts && self.asking.is_none()
    }

    pub fn rows(&self) -> Vec<Row> {
        let entries = self.entries.iter().flatten();
        entries
            .map(|entry| match entry {
                Entry::Ready(found) => Row {
                    id: found.id.clone(),
                    name: found.name.clone(),
                    note: messages::about_installation(found),
                    usable: true,
                },
                Entry::Unusable { id, why } => {
                    let (name, note) = messages::unusable(*why);
                    Row {
                        id: id.clone(),
                        name: name.to_owned(),
                        note: format!("{note} Folder: {id}"),
                        usable: false,
                    }
                }
            })
            .collect()
    }

    /// Where the rows would be. Empty when there are some.
    pub fn in_their_place(&self) -> &'static str {
        match &self.entries {
            Some(entries) if entries.is_empty() => messages::NO_INSTALLATIONS,
            None if self.problem.is_none() => messages::LOADING,
            _ => "",
        }
    }

    /// Empty when nothing is asked.
    pub fn question(&self) -> String {
        let Some(id) = &self.asking else {
            return String::new();
        };
        messages::delete_question(match self.find(id) {
            Some(Entry::Ready(installation)) => &installation.name,
            _ => id,
        })
    }

    pub fn problem(&self) -> Option<&Failure> {
        self.problem.as_ref()
    }

    pub fn form(&self) -> Option<FormView<'_>> {
        self.form
            .as_ref()
            .map(|form| FormView { screen: self, form })
    }

    fn can_save(&self) -> bool {
        let is_whole = self.form.as_ref().is_some_and(|form| {
            let has_loader = form.loader.is_none() || !form.loader_version.is_empty();
            !form.version.is_empty() && has_loader
        });
        !self.busy && !self.game_starts && is_whole
    }
}

impl Form {
    fn list(&self, kind: LoaderKind) -> Option<&LoaderList> {
        self.loader_lists.get(&(kind, self.version.clone()))
    }

    /// Whether the loader is known to have no version for the picked game.
    fn has_none(&self, kind: LoaderKind) -> bool {
        matches!(self.list(kind), Some(LoaderList::Ready(versions)) if versions.is_empty())
    }

    /// Another version of the game starts over with the loader's version: the recommended one, or on
    /// the version the installation has, the one it has.
    fn fit_loader(&mut self) {
        if self.loader_game != self.version {
            self.loader_game.clone_from(&self.version);
            self.loader_version.clear();
        }
        let Some(kind) = self.loader.filter(|_| self.loader_version.is_empty()) else {
            return;
        };
        let saved = self
            .saved_loader
            .as_ref()
            .filter(|(saved, _)| *saved == kind);
        self.loader_version = match (saved, self.list(kind)) {
            (Some((_, version)), _) if self.version == self.saved_version => version.clone(),
            (_, Some(LoaderList::Ready(versions))) => default_version(versions)
                .map(|version| version.version.clone())
                .unwrap_or_default(),
            _ => return,
        };
    }

    /// Asks for the lists of these that nobody asked for yet. A failed one waits until it is dropped.
    fn ask_for(&mut self, kinds: impl IntoIterator<Item = LoaderKind>) -> Option<Effect> {
        let mut missing = Vec::new();
        for kind in kinds {
            if let Slot::Vacant(place) = self.loader_lists.entry((kind, self.version.clone())) {
                place.insert(LoaderList::Loading);
                missing.push(kind);
            }
        }
        (!missing.is_empty()).then(|| Effect::LoadLoaders {
            kinds: missing,
            game: self.version.clone(),
        })
    }
}

fn id_of(entry: &Entry) -> &str {
    match entry {
        Entry::Ready(installation) => &installation.id,
        Entry::Unusable { id, .. } => id,
    }
}

fn is_ready(entry: &Entry) -> bool {
    matches!(entry, Entry::Ready(_))
}

/// What the open form shows.
pub struct FormView<'a> {
    screen: &'a InstallationsScreen,
    form: &'a Form,
}

impl FormView<'_> {
    pub fn title(&self) -> &'static str {
        if self.form.id.is_some() {
            "Edit installation"
        } else {
            "New installation"
        }
    }

    pub fn name(&self) -> &str {
        &self.form.name
    }

    pub fn versions(&self) -> Vec<Choice> {
        let List::Ready(versions) = &self.screen.versions else {
            return Vec::new();
        };
        let shown = versions.all.iter();
        shown
            .filter(|version| self.form.snapshots || !version.snapshot)
            .map(|version| {
                let note = if version.snapshot { "snapshot" } else { "" };
                Choice::new(&*version.id, &*version.id, note)
            })
            .collect()
    }

    pub fn version(&self) -> &str {
        &self.form.version
    }

    pub fn version_text(&self) -> &str {
        match (&self.screen.versions, &*self.form.version) {
            (List::Loading, "") => messages::LOADING_VERSIONS,
            (_, "") => messages::NO_VERSIONS,
            (_, version) => version,
        }
    }

    pub fn snapshots(&self) -> bool {
        self.form.snapshots
    }

    pub fn can_pick_version(&self) -> bool {
        matches!(self.screen.versions, List::Ready(_))
    }

    /// The version is an older one than now, or empty.
    pub fn version_warning(&self) -> &'static str {
        match &self.screen.versions {
            List::Ready(versions)
                if versions.is_older(&self.form.version, &self.form.saved_version) =>
            {
                messages::OLDER_VERSION
            }
            _ => "",
        }
    }

    /// None, then the loaders this build puts on the picked version.
    pub fn loaders(&self) -> Vec<Choice> {
        let game = &self.form.version;
        let mut rows = vec![Choice::new("", messages::NO_LOADER, "")];
        if let List::Ready(versions) = &self.screen.versions {
            rows.extend(versions.loaders(game).map(|kind| {
                let blocked = self.form.has_none(kind);
                let note = match self.form.list(kind) {
                    _ if blocked => messages::NOT_FOR_THIS_VERSION,
                    Some(LoaderList::Loading) => messages::LOADING,
                    _ => "",
                };
                Choice {
                    blocked,
                    ..Choice::new(kind.uid(), kind.name(), note)
                }
            }));
        }
        rows
    }

    /// The uid of the picked one, or empty.
    pub fn loader(&self) -> &'static str {
        self.form.loader.map_or("", LoaderKind::uid)
    }

    pub fn loader_text(&self) -> &'static str {
        self.form
            .loader
            .map_or(messages::NO_LOADER, LoaderKind::name)
    }

    /// A line about the picked loader and the words of the link beside it, or empty.
    pub fn loader_note(&self) -> (&'static str, &'static str) {
        match self.form.loader {
            Some(LoaderKind::Forge) => (messages::FORGE_IS_FREE, messages::SUPPORT_FORGE),
            _ => ("", ""),
        }
    }

    /// The versions of the picked loader, newest first.
    pub fn loader_versions(&self) -> Vec<Choice> {
        let Some(LoaderList::Ready(versions)) = self.loader_list() else {
            return Vec::new();
        };
        let recommended = default_version(versions);
        versions
            .iter()
            .map(|version| {
                let is_recommended = Some(version) == recommended;
                let note = messages::about_loader_version(version, is_recommended);
                Choice::new(&*version.version, &*version.version, note)
            })
            .collect()
    }

    pub fn loader_version(&self) -> &str {
        &self.form.loader_version
    }

    pub fn loader_version_text(&self) -> &str {
        match (self.loader_list(), &*self.form.loader_version) {
            (Some(LoaderList::Loading), "") => messages::LOADING_VERSIONS,
            (_, "") => messages::NO_VERSIONS,
            (_, version) => version,
        }
    }

    /// Why the picked loader has no version to pick, or empty.
    pub fn loader_problem(&self) -> String {
        match (self.form.loader, self.loader_list()) {
            (_, Some(LoaderList::Failed(failure))) => failure.words.clone(),
            (Some(kind), _) if self.form.has_none(kind) && self.form.loader_version.is_empty() => {
                no_version(kind, &self.form.version).sentence().to_owned()
            }
            _ => String::new(),
        }
    }

    pub fn can_retry_loader(&self) -> bool {
        matches!(self.loader_list(), Some(LoaderList::Failed(_)))
    }

    fn loader_list(&self) -> Option<&LoaderList> {
        self.form.list(self.form.loader?)
    }

    /// Why there is no list to pick from, or empty.
    pub fn list_problem(&self) -> String {
        match &self.screen.versions {
            List::Failed(failure) => format!("{}\n{}", messages::LIST_FAILED, failure.words),
            _ => String::new(),
        }
    }

    pub fn memory(&self) -> MemoryPicker {
        let chosen = self.form.memory_mb;
        MemoryPicker::new(messages::USE_THE_DEFAULT, chosen, self.screen.total_mb)
    }

    pub fn problem(&self) -> &'static str {
        self.form.problem
    }

    pub fn can_save(&self) -> bool {
        self.screen.can_save()
    }
}

#[cfg(test)]
pub mod tests;

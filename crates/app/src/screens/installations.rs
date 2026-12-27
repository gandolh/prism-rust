//! The Installations screen: the list, the form that makes or changes one, and the question before
//! one is deleted. [`InstallationsScreen::handle`] takes what happened and says what to do.

use prism_rust_core::installation::Entry;
use prism_rust_core::meta::manifest::{VersionManifest, VersionSupport, VersionType};

use super::Choice;
use super::settings::{MemoryPicker, size_of};
use crate::messages::{self, Failure};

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
    PickMemory(String),
    Retry,
    Save,
    Leave,
    // From the workers.
    Listed(Result<Vec<Entry>, Failure>),
    Versions(Result<Versions, Failure>),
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
    /// Without an id it is a new one.
    Save {
        id: Option<String>,
        name: String,
        version: String,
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

    fn is_older(&self, id: &str, than: &str) -> bool {
        matches!((self.place(id), self.place(than)), (Some(id), Some(than)) if id > than)
    }
}

enum List {
    Loading,
    Failed(Failure),
    Ready(Versions),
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
            Event::New if self.can_change() => self.open_form(None),
            Event::Edit(id) if self.can_change() => self.open_form(Some(&id)),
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
                self.fit_version();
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
            event => self.change_form(event),
        }
        None
    }

    fn change_form(&mut self, event: Event) {
        let Some(form) = &mut self.form else {
            return;
        };
        match event {
            Event::Rename(name) => {
                form.name = name;
                form.has_own_name = true;
                form.problem = "";
            }
            Event::PickVersion(version) => form.version = version,
            Event::ShowSnapshots(on) => form.snapshots = on,
            Event::PickMemory(id) => form.memory_mb = size_of(&id),
            // Asked for by a control that was on its way out.
            _ => return,
        }
        self.fit_version();
    }

    fn open_form(&mut self, id: Option<&str>) {
        let mut form = Form {
            id: None,
            name: String::new(),
            has_own_name: false,
            version: String::new(),
            saved_version: String::new(),
            memory_mb: None,
            snapshots: false,
            problem: "",
        };
        if let Some(id) = id {
            let Some(Entry::Ready(installation)) = self.find(id) else {
                return;
            };
            form.id = Some(id.to_owned());
            form.name.clone_from(&installation.name);
            form.has_own_name = true;
            installation.minecraft().clone_into(&mut form.version);
            form.saved_version.clone_from(&form.version);
            form.memory_mb = installation.memory_mb;
        }
        self.problem = None;
        self.form = Some(form);
        self.show_saved_version();
        self.fit_version();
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
                    note: messages::about_installation(found.minecraft(), found.memory_mb),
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
        let has_version = self
            .form
            .as_ref()
            .is_some_and(|form| !form.version.is_empty());
        !self.busy && !self.game_starts && has_version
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

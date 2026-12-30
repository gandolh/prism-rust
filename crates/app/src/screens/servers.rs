//! The Servers screen: the list, a server's own page, the forms, and what is asked before a start, a
//! join or a delete. [`ServersScreen::handle`] takes what happened and says what to do.

pub mod form;
pub mod known;
pub mod loader;
pub mod mods;
pub mod players;

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::path::PathBuf;

use prism_rust_core::installation::{Entry, Installation};
use prism_rust_core::loader::{LoaderKind, LoaderVersion};
use prism_rust_core::modplatform::modrinth::PackPlan;
use prism_rust_core::mods::{Allow, Question};
use prism_rust_core::server::lan::typed_address;
use prism_rust_core::server::mods::{Notes, ServerPack};
use prism_rust_core::server::players::Order;
use prism_rust_core::server::properties::Properties;
use prism_rust_core::server::{
    CrashCause, EULA_LINK, EULA_NEEDED, EndReason, LoadCrash, Server, State,
};
use prism_rust_core::task::Progress;

use super::Choice;
use crate::messages::{self, Failure};
use crate::picker::Picked;
use form::{Changes, MadeOf, NewForm, Origin, SettingsForm, Versions, Wanted};
use known::{Known, Listed};
use mods::ModsPanel;
use players::PlayersPanel;

#[derive(Debug, Clone)]
pub enum Event {
    // From the list and a server's page. A server goes by its id.
    /// The page is shown now.
    Opened,
    New,
    Show(String),
    /// To the list.
    Back,
    Start(String),
    Stop(String),
    Join(String),
    OpenFolder(String),
    AskDelete(String),
    ReadEula,
    /// The player accepts Mojang's EULA for the server on the page.
    AcceptEula,
    /// For the console of the server on the page.
    Send(String),
    OpenSettings,
    OpenPlayers,
    Players(players::Event),
    OpenMods,
    Mods(mods::Event),
    // From the question.
    Yes,
    No,
    // From the form for a new one.
    Rename(String),
    MakeOf(MadeOf),
    PickVersion(String),
    ShowSnapshots(bool),
    /// The loaders' picker opens: its rows say which of them have a version for this game.
    OpenLoaders,
    /// A loader's uid, or nothing for none.
    PickLoader(String),
    PickLoaderVersion(String),
    RetryLoader,
    /// By its id.
    PickInstallation(String),
    ChooseFile,
    /// An optional file of the modpack.
    Tick {
        path: String,
        on: bool,
    },
    AcceptWhenMade(bool),
    MakeOperator(bool),
    NameOperator(String),
    Retry,
    Create,
    // From the settings.
    Set {
        key: String,
        value: String,
    },
    TurnPvp(bool),
    Save,
    // From either form.
    PickMemory(String),
    /// From the players too.
    Leave,
    // From the workers.
    Listed(Result<Vec<Listed>, Failure>),
    Addresses(Vec<Ipv4Addr>),
    Versions(Result<Versions, Failure>),
    /// A loader's versions for this version of the game.
    LoaderVersions {
        kind: LoaderKind,
        game: String,
        listed: Result<Vec<LoaderVersion>, Failure>,
    },
    /// The modpack's file.
    Picked(Picked),
    PackRead(Result<Box<ServerPack>, Failure>),
    /// All the memory of this computer.
    Memory(u32),
    /// Of a start, or without an id of the server that is being made.
    Progress(Option<String>, Progress),
    State(String, State),
    NotStarted(String, NotStarted),
    /// What there is to know before a join, and the installation that is picked on Play.
    Looked {
        known: Result<Known, Failure>,
        picked: Option<String>,
    },
    Settings {
        id: String,
        read: Result<Properties, Failure>,
    },
    /// How a change ended. The new list came before this.
    Changed(Change, Result<Done, Failure>),
    /// Whether the console took the command.
    Sent(Result<(), Failure>),
    ToldPvp(Result<(), Failure>),
    FolderNotOpened(Failure),
    /// The installations as they are now.
    Installations {
        entries: Vec<Entry>,
        /// One was just made.
        made: bool,
    },
    InstallationNotMade(Failure),
}

#[derive(Debug, Clone)]
pub enum NotStarted {
    Cancelled,
    /// Another program listens there, and the second one is free.
    PortTaken(u16, u16),
    Failed(Failure),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Done {
    Changed,
    /// The id of a new server, and what became of the files it was to have.
    Made(String, Notes),
    Cancelled,
}

/// What the caller has to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// The servers and what is known of each.
    Read,
    FindAddresses,
    LoadVersions,
    LoadLoader(LoaderKind, String),
    AskForPack,
    ReadPack(PathBuf),
    Start(String),
    Stop(String),
    CancelCreate,
    /// Read this server again, for a join.
    Look(String),
    /// The player is asked for no more: play this installation on that port.
    Join {
        installation: String,
        port: u16,
    },
    MakeInstallation(String),
    ReadSettings(String),
    ReadPlayers(String),
    Order(String, Order),
    /// The answer goes with this number.
    ReadMods(String, u32),
    AskForMod,
    ChangeMods(String, mods::Change),
    Change(Change),
    Send(String, String),
    TurnPvp(String, bool),
    OpenFolder(String),
    OpenLink(&'static str),
}

/// Something to write. A server goes by its id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Create(Wanted),
    AcceptEula(String),
    Delete(String),
    Save(String, Changes),
    /// The port to use from now on, for a server that is to start on it.
    UsePort(String, u16),
    NoteShown(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Stopped,
    Starting,
    Running,
    Stopping,
}

impl Status {
    pub fn text(self) -> &'static str {
        match self {
            Self::Stopped => "Stopped",
            Self::Starting => "Starting",
            Self::Running => "Running",
            Self::Stopping => "Stopping",
        }
    }
}

/// The system, as far as its firewall goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    Windows,
    Linux,
    Other,
}

impl System {
    pub const THIS: Self = if cfg!(windows) {
        Self::Windows
    } else if cfg!(target_os = "linux") {
        Self::Linux
    } else {
        Self::Other
    };
}

enum View {
    List,
    Server(String),
    New(Box<NewForm>),
    Settings(Box<SettingsForm>),
    Players(Box<PlayersPanel>),
    Mods(Box<ModsPanel>),
}

enum Asking {
    /// Whether the hosts in this server's modpack may be asked.
    Hosts(Box<Wanted>),
    /// From the server whose mods are open.
    RemoveMod {
        file: String,
        name: String,
    },
    AddMod {
        source: PathBuf,
        allow: Allow,
        question: Question,
    },
    Delete(String),
    /// A server stopped over this mod: whether to switch it off.
    Crash {
        id: String,
        cause: CrashCause,
    },
    /// What Windows is about to ask, before a server's first start.
    Firewall(String),
    Port {
        id: String,
        taken: u16,
        free: u16,
    },
    /// No installation can join this server.
    Installation {
        id: String,
        version: String,
    },
    /// What the player can't look up once the game hides the window.
    Note {
        installation: String,
        port: u16,
    },
}

/// Who plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Player {
    pub name: String,
    pub is_offline: bool,
}

/// A line of the list, and the head of a server's page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub note: String,
    /// Empty for one that can't be used.
    pub status: &'static str,
    pub can_start: bool,
    pub can_stop: bool,
    pub can_join: bool,
    /// It can have mods.
    pub has_loader: bool,
    /// Otherwise it can be opened or deleted only.
    pub usable: bool,
}

/// What went wrong, and with which server.
struct Problem {
    id: Option<String>,
    failure: Failure,
}

pub struct ServersScreen {
    system: System,
    /// `None` until they are read.
    servers: Option<Vec<Listed>>,
    /// Of those that aren't stopped.
    statuses: HashMap<String, Status>,
    /// What a start is doing, until its server runs.
    progress: HashMap<String, Progress>,
    creating: Option<Progress>,
    /// Of the servers that were made since the launcher started.
    notes: HashMap<String, Notes>,
    /// `None` until a worker has looked.
    addresses: Option<Vec<Ipv4Addr>>,
    view: View,
    asking: Option<Asking>,
    /// A change is on its way.
    busy: bool,
    /// The Play screen is starting a game.
    game_starts: bool,
    total_mb: u32,
    player: Option<Player>,
    installations: Vec<Installation>,
    /// The server to join once its installation is made.
    joins_when_made: Option<String>,
    problem: Option<Problem>,
    /// Why the console didn't take a command.
    refusal: String,
}

impl ServersScreen {
    pub fn new(system: System) -> Self {
        Self {
            system,
            servers: None,
            statuses: HashMap::new(),
            progress: HashMap::new(),
            creating: None,
            notes: HashMap::new(),
            addresses: None,
            view: View::List,
            asking: None,
            busy: false,
            game_starts: false,
            total_mb: 0,
            player: None,
            installations: Vec::new(),
            joins_when_made: None,
            problem: None,
            refusal: String::new(),
        }
    }

    pub fn handle(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::Opened => return vec![Effect::Read, Effect::FindAddresses],
            Event::New if !self.busy => {
                self.problem = None;
                let player = self.player.as_ref().map_or("", |player| &player.name);
                self.view = View::New(Box::new(NewForm::new(player)));
                return vec![Effect::LoadVersions];
            }
            Event::Show(id) if self.known(&id).is_some() => return self.show(id),
            Event::Back => {
                self.problem = None;
                self.view = View::List;
            }
            Event::Start(id) => return self.ask_to_start(id),
            Event::Stop(id) if self.status(&id) != Status::Stopped => {
                self.problem = None;
                self.statuses.insert(id.clone(), Status::Stopping);
                return vec![Effect::Stop(id)];
            }
            Event::Join(id) if self.can_join(&id) => {
                self.problem = None;
                return vec![Effect::Look(id)];
            }
            Event::Looked { known, picked } => return self.join(known, picked),
            Event::OpenFolder(id) => {
                self.problem = None;
                return vec![Effect::OpenFolder(id)];
            }
            Event::AskDelete(id) if !self.busy => {
                if self.status(&id) == Status::Stopped {
                    self.problem = None;
                    self.asking = Some(Asking::Delete(id));
                } else {
                    self.fail(Some(id), Failure::plain(messages::STOP_BEFORE_DELETE));
                }
            }
            Event::ReadEula => return vec![Effect::OpenLink(EULA_LINK)],
            Event::AcceptEula => {
                if let Some(id) = self.page().map(str::to_owned) {
                    return self.change(Change::AcceptEula(id));
                }
            }
            Event::Send(text) if !text.trim().is_empty() => {
                if let Some(id) = self.page() {
                    return vec![Effect::Send(id.to_owned(), text)];
                }
            }
            Event::Sent(sent) => self.refusal = sent.err().map(|why| why.words).unwrap_or_default(),
            Event::OpenSettings => {
                if let Some(id) = self.page().map(str::to_owned) {
                    self.problem = None;
                    return vec![Effect::ReadSettings(id)];
                }
            }
            Event::Settings { id, read } if self.page() == Some(&id) => match read {
                Ok(properties) => {
                    if let Some(known) = self.known(&id) {
                        let form = SettingsForm::new(&known.server, properties);
                        self.view = View::Settings(Box::new(form));
                    }
                }
                Err(failure) => self.fail(Some(id), failure),
            },
            Event::OpenPlayers => {
                if let Some(id) = self.page().map(str::to_owned) {
                    self.problem = None;
                    self.view = View::Players(Box::new(PlayersPanel::new(id.clone())));
                    return vec![Effect::ReadPlayers(id)];
                }
            }
            Event::Players(event) => return self.change_players(event),
            Event::OpenMods => {
                if let Some(id) = self.page().map(str::to_owned) {
                    return self.open_mods(id);
                }
            }
            Event::Mods(event) => return self.change_mods(event),
            Event::Yes => return self.agree(),
            Event::No => self.asking = None,
            Event::Listed(Ok(servers)) => self.set_servers(servers),
            Event::Listed(Err(failure)) => self.fail(None, failure),
            Event::Addresses(addresses) => self.addresses = Some(addresses),
            Event::Memory(total_mb) => self.total_mb = total_mb,
            Event::Progress(None, progress) if self.creating.is_some() => {
                self.creating = Some(progress);
            }
            Event::Progress(Some(id), progress) if self.status(&id) == Status::Starting => {
                self.progress.insert(id, progress);
            }
            Event::State(id, state) => return self.set_state(id, state),
            Event::NotStarted(id, why) => {
                self.forget_run(&id);
                match why {
                    NotStarted::Cancelled => {}
                    NotStarted::PortTaken(taken, free) => {
                        self.asking = Some(Asking::Port { id, taken, free });
                    }
                    NotStarted::Failed(failure) => self.fail(Some(id), failure),
                }
            }
            Event::Changed(change, ended) => return self.end_change(change, ended),
            Event::ToldPvp(told) => match (&mut self.view, told) {
                (View::Settings(form), Ok(())) => form.told = messages::PVP_SENT.to_owned(),
                (_, Err(failure)) => self.fail(None, failure),
                _ => {}
            },
            Event::FolderNotOpened(failure) => self.fail(None, failure),
            Event::Installations { entries, made } => return self.set_installations(entries, made),
            Event::InstallationNotMade(failure) => {
                let id = self.joins_when_made.take();
                self.fail(id, failure);
            }
            event => return self.change_form(event),
        }
        Vec::new()
    }

    fn change_form(&mut self, event: Event) -> Vec<Effect> {
        match (&mut self.view, event) {
            (View::New(_), Event::Leave) if self.creating.is_some() => {
                return vec![Effect::CancelCreate];
            }
            (View::New(_), Event::Leave) => {
                self.problem = None;
                self.view = View::List;
            }
            (View::New(form), Event::Versions(versions)) => {
                form.set_versions(versions);
                return form.fit_loader();
            }
            (View::New(form), Event::Rename(name)) => form.rename(name),
            (View::New(form), Event::MakeOf(made_of)) => {
                self.problem = None;
                form.make_of(made_of);
            }
            (View::New(form), Event::PickVersion(version)) => {
                form.pick_version(version);
                return form.fit_loader();
            }
            (View::New(form), Event::ShowSnapshots(on)) => {
                form.show_snapshots(on);
                return form.fit_loader();
            }
            (View::New(form), Event::OpenLoaders) => return form.open_loaders(),
            (View::New(form), Event::PickLoader(uid)) => {
                form.loader.pick(&uid);
                return form.fit_loader();
            }
            (View::New(form), Event::PickLoaderVersion(version)) => {
                form.loader.pick_version(version);
            }
            (View::New(form), Event::RetryLoader) => {
                form.loader.retry();
                return form.fit_loader();
            }
            (View::New(form), Event::LoaderVersions { kind, game, listed }) => {
                form.loader.set_versions(kind, game, listed);
                return form.fit_loader();
            }
            (View::New(form), Event::PickInstallation(id)) => {
                let mut all = self.installations.iter();
                form.pick_installation(all.find(|one| one.id == id).cloned());
            }
            (View::New(form), Event::ChooseFile) => {
                if form.choose_file() {
                    self.problem = None;
                    return vec![Effect::AskForPack];
                }
            }
            (View::New(form), Event::Picked(picked)) => {
                let waits = form.take_file(matches!(picked, Picked::File(_)));
                match picked {
                    Picked::File(file) if waits => return vec![Effect::ReadPack(file)],
                    Picked::NotOpened => {
                        self.fail(None, Failure::plain(messages::NO_SERVER_PACK_PICKER));
                    }
                    Picked::File(_) | Picked::Nothing => {}
                }
            }
            (View::New(form), Event::PackRead(read)) => {
                if let Some(failure) = form.take_pack(read) {
                    self.fail(None, failure);
                }
            }
            (View::New(form), Event::Tick { path, on }) => form.tick(path, on),
            (View::New(form), Event::AcceptWhenMade(on)) => form.set_accepts_eula(on),
            (View::New(form), Event::MakeOperator(on)) => form.set_makes_operator(on),
            (View::New(form), Event::NameOperator(name)) => form.name_operator(name),
            (View::New(form), Event::PickMemory(id)) => form.pick_memory(&id),
            (View::New(form), Event::Retry) => {
                if form.retry() {
                    return vec![Effect::LoadVersions];
                }
            }
            (View::New(form), Event::Create) if !self.busy => {
                if let Some(wanted) = form.read() {
                    return self.create(wanted);
                }
            }
            (View::Settings(form), Event::Leave) => {
                let id = form.id.clone();
                return self.show(id);
            }
            (View::Players(panel), Event::Leave) => {
                let id = panel.id.clone();
                return self.show(id);
            }
            (View::Mods(panel), Event::Leave) => {
                let id = panel.id.clone();
                return self.show(id);
            }
            (View::Settings(form), Event::Set { key, value }) => form.set(&key, value),
            (View::Settings(form), Event::PickMemory(id)) => form.pick_memory(&id),
            (View::Settings(form), Event::TurnPvp(on)) => {
                form.told.clear();
                self.problem = None;
                return vec![Effect::TurnPvp(form.id.clone(), on)];
            }
            (View::Settings(form), Event::Save) => {
                let id = form.id.clone();
                if self.status(&id) != Status::Stopped {
                    self.fail(Some(id), Failure::plain(messages::STOP_BEFORE_CHANGES));
                } else if let View::Settings(form) = &mut self.view
                    && let Some(changes) = form.read()
                {
                    return self.change(Change::Save(id, changes));
                }
            }
            // Asked for by a control that was on its way out.
            _ => {}
        }
        Vec::new()
    }

    fn change_players(&mut self, event: players::Event) -> Vec<Effect> {
        let View::Players(panel) = &mut self.view else {
            return Vec::new();
        };
        let id = panel.id.clone();
        let status = self.statuses.get(&id).copied();
        match panel.handle(event, status.unwrap_or(Status::Stopped)) {
            Ok(effects) => {
                if !effects.is_empty() {
                    self.problem = None;
                }
                effects
            }
            Err(failure) => {
                self.fail(Some(id), failure);
                Vec::new()
            }
        }
    }

    /// Opens a server's own page.
    fn show(&mut self, id: String) -> Vec<Effect> {
        self.problem
            .take_if(|problem| problem.id.as_ref() != Some(&id));
        self.refusal.clear();
        self.view = View::Server(id);
        vec![Effect::FindAddresses]
    }

    fn change(&mut self, change: Change) -> Vec<Effect> {
        if self.busy {
            return Vec::new();
        }
        self.busy = true;
        self.problem = None;
        vec![Effect::Change(change)]
    }

    /// Makes the server, unless its modpack has hosts to ask about first.
    fn create(&mut self, wanted: Wanted) -> Vec<Effect> {
        if let Origin::Pack(pack, choices) = &wanted.origin
            && choices.hosts.is_empty()
            && !pack.plan.foreign_hosts(&choices.optional).is_empty()
        {
            self.problem = None;
            self.asking = Some(Asking::Hosts(Box::new(wanted)));
            return Vec::new();
        }
        self.creating = Some(Progress::default());
        self.change(Change::Create(wanted))
    }

    fn end_change(&mut self, change: Change, ended: Result<Done, Failure>) -> Vec<Effect> {
        if let Change::NoteShown(_) = change {
            // Nobody waits for it. The log says why it wasn't kept.
            return Vec::new();
        }
        self.busy = false;
        self.creating = None;
        let done = match ended {
            Ok(done) => done,
            Err(failure) => {
                let id = match change {
                    Change::AcceptEula(id) | Change::Delete(id) => Some(id),
                    Change::Save(id, _) | Change::UsePort(id, _) => Some(id),
                    Change::Create(_) | Change::NoteShown(_) => None,
                };
                self.fail(id, failure);
                return Vec::new();
            }
        };
        match (change, done) {
            (_, Done::Made(id, notes)) if notes == Notes::default() => return self.show(id),
            // What isn't on the server is the first thing to know about it.
            (_, Done::Made(id, notes)) => {
                self.notes.insert(id.clone(), notes);
                return self.open_mods(id);
            }
            (Change::Save(id, _), _) if matches!(self.view, View::Settings(_)) => {
                return self.show(id);
            }
            // The start this port was asked for.
            (Change::UsePort(id, _), _) => return self.start(id),
            _ => {}
        }
        Vec::new()
    }

    fn ask_to_start(&mut self, id: String) -> Vec<Effect> {
        let Some(known) = self.known(&id) else {
            return Vec::new();
        };
        let (has_eula, is_new) = (known.has_eula, known.is_new);
        if self.status(&id) != Status::Stopped || self.busy {
            return Vec::new();
        }
        if !has_eula {
            // Its page has the box to tick.
            let effects = self.show(id.clone());
            self.fail(Some(id), Failure::plain(EULA_NEEDED));
            return effects;
        }
        if is_new && self.system == System::Windows {
            self.problem = None;
            self.asking = Some(Asking::Firewall(id));
            return Vec::new();
        }
        self.start(id)
    }

    fn start(&mut self, id: String) -> Vec<Effect> {
        self.problem = None;
        self.refusal.clear();
        self.statuses.insert(id.clone(), Status::Starting);
        vec![Effect::Start(id)]
    }

    fn agree(&mut self) -> Vec<Effect> {
        match self.asking.take() {
            Some(Asking::Delete(id)) => self.change(Change::Delete(id)),
            // The start is not tried again: that is the player's to do.
            Some(Asking::Crash { id, cause }) => {
                self.problem = None;
                let file = cause.file;
                vec![Effect::ChangeMods(
                    id,
                    mods::Change::Switch { file, on: false },
                )]
            }
            Some(Asking::Firewall(id)) => self.start(id),
            Some(Asking::Port { id, free, .. }) => self.change(Change::UsePort(id, free)),
            Some(Asking::Installation { id, version }) => {
                self.joins_when_made = Some(id);
                vec![Effect::MakeInstallation(version)]
            }
            Some(Asking::Hosts(mut wanted)) if !self.busy => {
                if let Origin::Pack(pack, choices) = &mut wanted.origin {
                    choices.hosts = pack.plan.foreign_hosts(&choices.optional);
                }
                self.create(*wanted)
            }
            Some(Asking::RemoveMod { file, .. }) => self.start_change(mods::Change::Remove(file)),
            Some(Asking::AddMod {
                source,
                mut allow,
                question,
            }) => {
                match question {
                    Question::Misfit { .. } => allow.misfit = true,
                    Question::Replace { .. } => allow.replace = true,
                }
                self.start_change(mods::Change::Add { source, allow })
            }
            Some(Asking::Note { installation, port }) if !self.game_starts => {
                vec![Effect::Join { installation, port }]
            }
            Some(Asking::Note { .. } | Asking::Hosts(_)) | None => Vec::new(),
        }
    }

    /// From the start of its work to its end, a server is in `statuses`.
    fn set_state(&mut self, id: String, state: State) -> Vec<Effect> {
        let status = match state {
            State::Starting => Status::Starting,
            State::Running => Status::Running,
            State::Stopping => Status::Stopping,
            State::Stopped(ended) => {
                self.forget_run(&id);
                if ended.reason != EndReason::Stopped {
                    let report = ended.crash_report;
                    let details = report.map(|file| file.display().to_string());
                    let words = match &ended.crash {
                        Some(crash) => crash.sentence(),
                        None => ended.reason.sentence().to_owned(),
                    };
                    let failure = Failure {
                        words,
                        details: details.unwrap_or_default(),
                    };
                    self.fail(Some(id.clone()), failure);
                    // Another question stays: the message above says what happened.
                    if let Some(LoadCrash::Named(cause)) = ended.crash
                        && self.asking.is_none()
                    {
                        self.asking = Some(Asking::Crash {
                            id: id.clone(),
                            cause,
                        });
                    }
                }
                // It may have made its world and its operator.
                let mut effects = vec![Effect::Read];
                effects.extend(self.tell_players(&id));
                return effects;
            }
        };
        // The player pressed Stop while it was starting, and it hasn't heard of that yet.
        if self.status(&id) != Status::Stopping {
            self.statuses.insert(id.clone(), status);
        }
        self.progress.remove(&id);
        let mut effects = self.tell_players(&id);
        if status == Status::Running {
            effects.push(Effect::FindAddresses);
        }
        effects
    }

    fn tell_players(&mut self, id: &str) -> Vec<Effect> {
        let status = self.status(id);
        match &mut self.view {
            View::Players(panel) if panel.id == id => panel.server_is(status),
            _ => Vec::new(),
        }
    }

    fn forget_run(&mut self, id: &str) {
        self.statuses.remove(id);
        self.progress.remove(id);
    }

    fn join(&mut self, known: Result<Known, Failure>, picked: Option<String>) -> Vec<Effect> {
        let known = match known {
            Ok(known) => known,
            Err(failure) => {
                self.fail(None, failure);
                return Vec::new();
            }
        };
        let (id, port) = (known.server.id.clone(), known.server.port);
        if !self.can_join(&id) {
            return Vec::new();
        }
        if known.checks_accounts && self.player.as_ref().is_some_and(|player| player.is_offline) {
            self.fail(Some(id), Failure::plain(messages::SERVER_CHECKS_ACCOUNTS));
            return Vec::new();
        }
        let Some(installation) = self.installation_for(&known.server, picked.as_deref()) else {
            let version = known.server.minecraft().to_owned();
            if let Some((kind, own)) = known.server.loader() {
                let words = messages::join_needs(kind.name(), own, &version);
                self.fail(Some(id), Failure::plain(words));
                return Vec::new();
            }
            self.asking = Some(Asking::Installation { id, version });
            return Vec::new();
        };
        if known.has_operator && !known.server.join_note_shown {
            self.asking = Some(Asking::Note { installation, port });
            return vec![Effect::Change(Change::NoteShown(id))];
        }
        vec![Effect::Join { installation, port }]
    }

    /// Of those that play this version: the one picked on Play, then one without a loader, as the
    /// server is. A server with a loader takes only installations with the very same one.
    fn installation_for(&self, server: &Server, picked: Option<&str>) -> Option<String> {
        let loader = server.loader();
        let fits = || {
            let all = self.installations.iter();
            all.filter(|one| one.minecraft() == server.minecraft())
                .filter(|one| loader.is_none() || one.loader() == loader)
        };
        let found = fits()
            .find(|one| Some(&*one.id) == picked)
            .or_else(|| fits().find(|one| one.loader().is_none()))
            .or_else(|| fits().next());
        found.map(|one| one.id.clone())
    }

    fn set_installations(&mut self, entries: Vec<Entry>, made: bool) -> Vec<Effect> {
        let ready = entries.into_iter().filter_map(|entry| match entry {
            Entry::Ready(installation) => Some(installation),
            Entry::Unusable { .. } => None,
        });
        self.installations = ready.collect();
        if let View::New(form) = &mut self.view
            && let Some(id) = form.installation().map(|one| one.id.clone())
        {
            let mut all = self.installations.iter();
            form.pick_installation(all.find(|one| one.id == id).cloned());
        }
        if !made {
            return Vec::new();
        }
        self.joins_when_made
            .take()
            .map(Effect::Look)
            .into_iter()
            .collect()
    }

    fn set_servers(&mut self, servers: Vec<Listed>) {
        self.servers = Some(servers);
        let is_gone = self.page().is_some_and(|id| self.known(id).is_none());
        if is_gone {
            self.view = View::List;
        }
    }

    fn fail(&mut self, id: Option<String>, failure: Failure) {
        self.problem = Some(Problem { id, failure });
    }

    /// While a game is being started, no other can be.
    pub fn set_game_starts(&mut self, starts: bool) {
        self.game_starts = starts;
    }

    pub fn set_player(&mut self, player: Option<Player>) {
        self.player = player;
    }

    /// Whether an installation is on its way that only this screen asked for.
    pub fn makes_installation(&self) -> bool {
        self.joins_when_made.is_some()
    }

    fn known(&self, id: &str) -> Option<&Known> {
        let mut servers = self.servers.iter().flatten();
        servers.find_map(|listed| match listed {
            Listed::Ready(known) if known.server.id == id => Some(known),
            _ => None,
        })
    }

    fn status(&self, id: &str) -> Status {
        self.statuses.get(id).copied().unwrap_or(Status::Stopped)
    }

    fn can_join(&self, id: &str) -> bool {
        self.status(id) == Status::Running && !self.game_starts && !self.makes_installation()
    }

    fn row(&self, listed: &Listed) -> Row {
        match listed {
            Listed::Ready(known) => {
                let server = &known.server;
                let status = self.status(&server.id);
                Row {
                    id: server.id.clone(),
                    name: server.name.clone(),
                    note: messages::about_server(server),
                    status: status.text(),
                    can_start: status == Status::Stopped && !self.busy,
                    can_stop: matches!(status, Status::Starting | Status::Running),
                    can_join: self.can_join(&server.id),
                    has_loader: server.loader().is_some(),
                    usable: true,
                }
            }
            Listed::Unusable { id, why } => Row {
                id: id.clone(),
                name: why.sentence().to_owned(),
                note: format!("Open its folder or delete it. Folder: {id}"),
                status: "",
                can_start: false,
                can_stop: false,
                can_join: false,
                has_loader: false,
                usable: false,
            },
        }
    }

    pub fn rows(&self) -> Vec<Row> {
        let servers = self.servers.iter().flatten();
        servers.map(|listed| self.row(listed)).collect()
    }

    /// Where the rows would be. Empty when there are some.
    pub fn in_their_place(&self) -> &'static str {
        match &self.servers {
            Some(servers) if servers.is_empty() => messages::NO_SERVERS,
            None if self.problem.is_none() => messages::LOADING,
            _ => "",
        }
    }

    /// Whether the list's own buttons work.
    pub fn can_change(&self) -> bool {
        !self.busy && self.asking.is_none()
    }

    /// The id of the server whose own page is open.
    pub fn page(&self) -> Option<&str> {
        match &self.view {
            View::Server(id) => Some(id),
            _ => None,
        }
    }

    /// The server whose console matters to what is open.
    pub fn listens_to(&self) -> Option<&str> {
        match &self.view {
            View::Server(id) => Some(id),
            View::Players(panel) => Some(&panel.id),
            _ => None,
        }
    }

    pub fn server(&self) -> Option<ServerPage> {
        let known = self.known(self.page()?)?;
        let server = &known.server;
        let port = server.port;
        let addresses = self.addresses.as_deref();
        let is_starting = self.status(&server.id) == Status::Starting;
        let progress = self.progress.get(&server.id).filter(|_| is_starting);
        let has_address = addresses.is_some_and(|all| !all.is_empty());
        Some(ServerPage {
            row: self.row(&Listed::Ready(known.clone())),
            progress: progress.map_or_else(String::new, |now| messages::server_working(*now)),
            needs_eula: !known.has_eula,
            address: match addresses {
                None => String::new(),
                Some([]) => messages::NO_HOME_NETWORK.to_owned(),
                Some(all) => {
                    let all = all.iter().map(|address| typed_address(*address, port));
                    messages::friends_join_with(&all.collect::<Vec<_>>())
                }
            },
            firewall: match self.system {
                System::Linux if has_address => messages::linux_firewall(port),
                _ => String::new(),
            },
        })
    }

    pub fn new_form(&self) -> Option<&NewForm> {
        match &self.view {
            View::New(form) => Some(form),
            _ => None,
        }
    }

    /// What the making of a server is doing. Empty when none is made.
    pub fn creating(&self) -> String {
        self.creating
            .map_or_else(String::new, messages::server_working)
    }

    pub fn can_create(&self) -> bool {
        self.new_form().is_some_and(NewForm::is_ready) && !self.busy
    }

    /// For the form's picker, each with what it plays.
    pub fn installations(&self) -> Vec<Choice> {
        let all = self.installations.iter();
        all.map(|one| Choice::new(&*one.id, &*one.name, messages::what_it_plays(one)))
            .collect()
    }

    /// The mods' panel, with its server.
    pub fn server_of_mods(&self) -> Option<Row> {
        let known = self.known(&self.mods()?.id)?;
        Some(self.row(&Listed::Ready(known.clone())))
    }

    pub fn settings(&self) -> Option<&SettingsForm> {
        match &self.view {
            View::Settings(form) => Some(form),
            _ => None,
        }
    }

    /// Why the settings can't be changed now, or empty.
    pub fn locks_settings(&self) -> &'static str {
        match self.settings() {
            Some(form) if self.status(&form.id) != Status::Stopped => messages::STOP_BEFORE_CHANGES,
            _ => "",
        }
    }

    pub fn can_save(&self) -> bool {
        self.settings().is_some() && !self.busy && self.locks_settings().is_empty()
    }

    /// Whether the server of the settings takes commands.
    pub fn is_settings_server_running(&self) -> bool {
        let form = self.settings();
        form.is_some_and(|form| self.status(&form.id) == Status::Running)
    }

    /// The players' panel, with its server and what that is doing.
    pub fn players(&self) -> Option<(&PlayersPanel, Row, Status)> {
        let View::Players(panel) = &self.view else {
            return None;
        };
        let known = self.known(&panel.id)?;
        let row = self.row(&Listed::Ready(known.clone()));
        Some((panel, row, self.status(&panel.id)))
    }

    pub fn total_mb(&self) -> u32 {
        self.total_mb
    }

    pub fn refusal(&self) -> &str {
        &self.refusal
    }

    pub fn question(&self) -> Option<Asked> {
        let ask = |text: String, yes: &str, no| Asked {
            text,
            yes: yes.to_owned(),
            no,
            deletes: false,
        };
        Some(match self.asking.as_ref()? {
            Asking::Hosts(wanted) => {
                let hosts = match &wanted.origin {
                    Origin::Pack(pack, choices) => pack.plan.foreign_hosts(&choices.optional),
                    Origin::Nothing | Origin::Installation(_) => Vec::new(),
                };
                ask(PackPlan::hosts_question(&hosts), "Download", "Cancel")
            }
            Asking::RemoveMod { file, name } => Asked {
                deletes: true,
                ..ask(messages::remove_mod_question(name, file), "Remove", "Keep")
            },
            Asking::AddMod { question, .. } => {
                let yes = match question {
                    Question::Misfit { .. } => "Add anyway",
                    Question::Replace { .. } => "Replace",
                };
                ask(messages::server_mod_question(question), yes, "Cancel")
            }
            Asking::Delete(id) => {
                let name = self.known(id).map_or(&**id, |known| &known.server.name);
                Asked {
                    deletes: true,
                    ..ask(messages::delete_server_question(name), "Delete", "Keep")
                }
            }
            Asking::Crash { cause, .. } => Asked {
                no: messages::LEAVE_IT,
                ..ask(
                    LoadCrash::Named(cause.clone()).sentence(),
                    messages::SWITCH_IT_OFF,
                    "",
                )
            },
            Asking::Firewall(_) => ask(messages::WINDOWS_FIREWALL.to_owned(), "Start", "Cancel"),
            Asking::Port { taken, free, .. } => ask(
                messages::port_question(*taken, *free),
                &format!("Use {free}"),
                "Cancel",
            ),
            Asking::Installation { version, .. } => ask(
                messages::no_installation_for(version),
                &messages::make_installation(version),
                "Cancel",
            ),
            Asking::Note { .. } => ask(messages::JOIN_NOTE.to_owned(), "Join", "Cancel"),
        })
    }

    /// Anywhere but on the server's own pages it says whose it is.
    pub fn problem(&self) -> Option<Failure> {
        let Problem { id, failure } = self.problem.as_ref()?;
        let own = match &self.view {
            View::Server(own) => Some(own),
            View::Settings(form) => Some(&form.id),
            View::Players(panel) => Some(&panel.id),
            View::Mods(panel) => Some(&panel.id),
            View::List | View::New(_) => None,
        };
        let known = id.as_ref().and_then(|id| self.known(id));
        Some(match known.filter(|_| id.as_ref() != own) {
            Some(known) => Failure {
                words: format!("{}: {}", known.server.name, failure.words),
                details: failure.details.clone(),
            },
            None => failure.clone(),
        })
    }
}

/// What the page of one server shows.
pub struct ServerPage {
    pub row: Row,
    /// What its start is doing, or empty.
    pub progress: String,
    pub needs_eula: bool,
    pub address: String,
    pub firewall: String,
}

/// A question as the page shows it.
pub struct Asked {
    pub text: String,
    pub yes: String,
    pub no: &'static str,
    /// The yes only deletes.
    pub deletes: bool,
}

#[cfg(test)]
pub mod tests;

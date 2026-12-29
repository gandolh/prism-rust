//! The Slint side: the window, and everything that outlives it while the game runs.
//!
//! All that happens, a click or a worker's result, is a [`Message`] in one channel that
//! [`listen`] reads on the event loop's thread. Nothing here asks again and again: an idle window
//! wakes up for nothing.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use prism_rust_core::auth::accounts::{AccountList, LoadedAccounts, OfflinePolicy};
use prism_rust_core::auth::secret_store::{SecretStore, StoreError};
use prism_rust_core::auth::{ChainConfig, Secret};
use prism_rust_core::build_info::{BuildInfo, user_agent};
use prism_rust_core::endpoints::Endpoints;
use prism_rust_core::error::{Error, ErrorKind};
use prism_rust_core::installation::memory::total_memory_mb;
use prism_rust_core::installation::{Entry, Installation, InstallationStore};
use prism_rust_core::launch::{LaunchProfile, PlayRequest, RunningGame, play_with_accounts};
use prism_rust_core::loader::{self, LoaderKind};
use prism_rust_core::meta::manifest::VersionManifest;
use prism_rust_core::modplatform::modrinth::{ModInstaller, Modrinth, delete_listed, unfinished};
use prism_rust_core::mods::ModStore;
use prism_rust_core::net::client::{Client, ClientOptions};
use prism_rust_core::paths::DataPaths;
use prism_rust_core::server::RunningServer;
use prism_rust_core::settings::Settings;
use prism_rust_core::task::JobHandle;
use slint::{
    CloseRequestResponse, ComponentHandle, Image, Model as _, ModelRc, PlatformError,
    RenderingState, Rgb8Pixel, SharedPixelBuffer, SharedString, Timer, VecModel,
};
use tokio::runtime::Handle;
use tokio::sync::OnceCell;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio_util::sync::CancellationToken;

use crate::job::follow;
use crate::messages::{self, Failure};
use crate::outside;
use crate::panics::newest_log;
use crate::picker::ModPicker;
use crate::screens::about::PARAGRAPHS;
use crate::screens::accounts::sign_in::SignInFlow;
use crate::screens::accounts::{self, AccountsScreen, Listed};
use crate::screens::installations::{self, FORGE_PAGE, InstallationsScreen, Row, Versions};
use crate::screens::modpacks::{self, ModpacksScreen};
use crate::screens::mods::{self, ModsScreen, find};
use crate::screens::play::{self, Effect, Event, PlayScreen};
use crate::screens::servers::{self, ServersScreen};
use crate::screens::settings::{self, SettingsScreen};
use crate::screens::{self, PAGES, about};

mod find_page;
mod modpacks_page;
mod mods_page;
mod players_panel;
mod server_mods_panel;
mod servers_page;

/// What Slint makes of `ui/main.slint`. That code holds what our lints refuse.
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::todo)]
mod ui {
    slint::include_modules!();
}
use servers_page::ServerWork;
use ui::{
    AboutView, AccountRow, AccountsView, Choice, FindView, InstallationRow, InstallationsView,
    MainWindow, ModpacksView, ModsView, NoticeWindow, Paint, Paragraph, PlayView, PlayersView,
    ServerModsView, ServersView, SettingsView,
};

const HERO: &[u8] = include_bytes!("../assets/hero.jpg");

#[derive(Debug, Clone)]
pub enum Message {
    Play(Event),
    Installations(installations::Event),
    Mods(mods::Event),
    FindMods(find::Event),
    Modpacks(modpacks::Event),
    Settings(settings::Event),
    Accounts(accounts::Event),
    Servers(servers::Event),
    /// The process of a server runs.
    ServerRuns(RunningServer),
    /// The console on the Servers page has more lines.
    ServerPrints,
    /// Play this installation, asked on another page than Play.
    PlayThis(String),
    /// Make one, asked on another page than Installations.
    AddInstallation,
    /// What is on disk now, with the id of the one just made.
    Stored {
        entries: Result<Vec<Entry>, Failure>,
        made: Option<String>,
    },
    /// How a change of the installations ended.
    Changed(Result<(), Failure>),
    Versions(Result<Versions, Failure>),
    Hero(SharedPixelBuffer<Rgb8Pixel>),
    OpenLink(String),
    /// The data folder.
    OpenDataFolder,
}

pub struct Setup {
    pub paths: DataPaths,
    pub endpoints: Endpoints,
    pub settings: Settings,
    pub autoplay: Option<String>,
    pub policy: OfflinePolicy,
    /// Where the sign-ins are kept.
    pub passwords: Arc<dyn SecretStore>,
    pub sign_in: ChainConfig,
    pub flow: Box<dyn SignInFlow>,
    pub picker: Box<dyn ModPicker>,
}

/// Core takes a store of its own, and a second try to read the accounts needs one more.
struct Passwords(Arc<dyn SecretStore>);

impl SecretStore for Passwords {
    fn get(&self, key: &str) -> Result<Option<Secret>, StoreError> {
        self.0.get(key)
    }

    fn set(&self, key: &str, secret: &Secret) -> Result<(), StoreError> {
        self.0.set(key, secret)
    }

    fn delete(&self, key: &str) -> Result<bool, StoreError> {
        self.0.delete(key)
    }
}

/// Everything that outlives the window.
pub struct App {
    paths: DataPaths,
    endpoints: Endpoints,
    store: Arc<InstallationStore>,
    mod_store: Arc<ModStore>,
    /// Made with the client, which it uses, as the installer is made with it.
    modrinth: Arc<OnceCell<Arc<Modrinth>>>,
    installer: Arc<OnceCell<Arc<ModInstaller>>>,
    install_job: RefCell<Option<CancellationToken>>,
    update_job: RefCell<Option<CancellationToken>>,
    pack_job: RefCell<Option<CancellationToken>>,
    /// Runs out when the player stops typing.
    typing: Timer,
    picker: Box<dyn ModPicker>,
    screen: RefCell<PlayScreen>,
    installations: RefCell<InstallationsScreen>,
    modpacks: RefCell<ModpacksScreen>,
    mods: RefCell<ModsScreen>,
    settings: RefCell<SettingsScreen>,
    settings_file: Arc<SettingsFile>,
    accounts: RefCell<AccountsScreen>,
    /// Read once, by a worker, and kept: the Minecraft tokens live in it.
    account_list: Arc<OnceCell<LoadedAccounts>>,
    policy: OfflinePolicy,
    passwords: Arc<dyn SecretStore>,
    sign_in: ChainConfig,
    flow: Box<dyn SignInFlow>,
    servers: RefCell<ServersScreen>,
    server_work: ServerWork,
    runtime: Handle,
    messages: UnboundedSender<Message>,
    /// Made by the first worker that needs it: setting up TLS takes a while.
    client: Arc<OnceCell<Client>>,
    job: RefCell<Option<CancellationToken>>,
    window: RefCell<Option<MainWindow>>,
    windows_opened: Cell<u32>,
    broken: RefCell<Option<PlatformError>>,
}

/// Writes the settings one save at a time, and always the newest: two quick changes can't end with
/// the older one on disk.
struct SettingsFile {
    newest: Mutex<Settings>,
    turn: Mutex<()>,
}

impl SettingsFile {
    fn put(&self, settings: Settings) {
        *self.newest.lock().unwrap_or_else(PoisonError::into_inner) = settings;
    }

    /// Blocks.
    fn save(&self, paths: &DataPaths) -> Result<(), Error> {
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        let newest = self.newest.lock().unwrap_or_else(PoisonError::into_inner);
        let settings = newest.clone();
        drop(newest);
        settings.save(paths)
    }
}

/// What a worker does to the installations before it reads them again.
enum Change {
    Nothing,
    Create {
        name: String,
        version: String,
        loader: Option<(LoaderKind, String)>,
        memory_mb: Option<u32>,
    },
    Update {
        id: String,
        name: String,
        version: String,
        loader: Option<(LoaderKind, String)>,
        memory_mb: Option<u32>,
    },
    Delete(String),
}

impl Change {
    /// The id of an installation it made.
    async fn apply(self, store: &InstallationStore) -> Result<Option<String>, Error> {
        match self {
            Self::Nothing => {}
            Self::Create {
                name,
                version,
                loader,
                memory_mb,
            } => {
                let loader = named(loader.as_ref());
                let made = store.create_with_loader(&name, &version, loader, memory_mb);
                return Ok(Some(made.await?.id));
            }
            Self::Update {
                id,
                name,
                version,
                loader,
                memory_mb,
            } => {
                let change = move |installation: &mut Installation| {
                    installation.name = name;
                    installation.set_minecraft(&version);
                    installation.set_loader(named(loader.as_ref()));
                    installation.memory_mb = memory_mb;
                };
                store.update(&id, change).await?;
            }
            Self::Delete(id) => store.delete(&id).await?,
        }
        Ok(None)
    }
}

fn named(loader: Option<&(LoaderKind, String)>) -> Option<(LoaderKind, &str)> {
    loader.map(|(kind, version)| (*kind, &**version))
}

/// Hands every message to the app, for as long as the event loop runs.
pub async fn listen(app: Rc<App>, mut messages: UnboundedReceiver<Message>) {
    while let Some(message) = messages.recv().await {
        app.receive(message);
    }
}

impl App {
    /// `messages` is the sending end of the channel that [`listen`] reads.
    pub fn new(setup: Setup, runtime: Handle, messages: UnboundedSender<Message>) -> Rc<Self> {
        let settings = setup.settings;
        let screen = PlayScreen::new(settings.selected_installation.clone(), setup.autoplay);
        let store = Arc::new(InstallationStore::new(&setup.paths));
        Rc::new(Self {
            servers: RefCell::new(ServersScreen::new(servers::System::THIS)),
            server_work: ServerWork::new(&setup.paths),
            mod_store: Arc::new(ModStore::new(Arc::clone(&store))),
            modrinth: Arc::default(),
            installer: Arc::default(),
            install_job: RefCell::default(),
            update_job: RefCell::default(),
            pack_job: RefCell::default(),
            typing: Timer::default(),
            store,
            picker: setup.picker,
            paths: setup.paths,
            endpoints: setup.endpoints,
            screen: RefCell::new(screen),
            installations: RefCell::new(InstallationsScreen::new()),
            modpacks: RefCell::default(),
            mods: RefCell::default(),
            settings_file: Arc::new(SettingsFile {
                newest: Mutex::new(settings.clone()),
                turn: Mutex::default(),
            }),
            settings: RefCell::new(SettingsScreen::new(settings)),
            accounts: RefCell::default(),
            account_list: Arc::default(),
            policy: setup.policy,
            passwords: setup.passwords,
            sign_in: setup.sign_in,
            flow: setup.flow,
            runtime,
            messages,
            client: Arc::default(),
            job: RefCell::default(),
            window: RefCell::default(),
            windows_opened: Cell::default(),
            broken: RefCell::default(),
        })
    }

    /// Opens the first window and starts loading what it shows.
    pub fn start(self: &Rc<Self>) -> Result<(), PlatformError> {
        let left = unfinished(&self.paths);
        self.runtime.spawn_blocking(move || delete_listed(&left));
        self.open_window()?;
        self.load();
        let messages = self.messages.clone();
        self.runtime.spawn_blocking(move || {
            let total_mb = total_memory_mb();
            let _ = messages.send(Message::Installations(installations::Event::Memory(
                total_mb,
            )));
            let _ = messages.send(Message::Settings(settings::Event::Memory(total_mb)));
        });
        Ok(())
    }

    fn load(&self) {
        self.load_versions();
        self.change_store(Change::Nothing);
        self.load_accounts();
    }

    /// Why the last window couldn't be opened, if that is what ended the event loop.
    pub fn take_broken(&self) -> Option<PlatformError> {
        self.broken.take()
    }

    pub fn waiting_autoplay(&self) -> Option<String> {
        self.screen.borrow().waiting_autoplay().map(str::to_owned)
    }

    pub fn receive(self: &Rc<Self>, message: Message) {
        match message {
            Message::Play(event) => {
                // Signing in again may have changed the account.
                let has_signed_in =
                    matches!(event, Event::Started | Event::Stopped | Event::Failed(_));
                self.play_screen(event);
                if has_signed_in {
                    self.list_accounts();
                }
            }
            Message::Accounts(event) => self.accounts_screen(event),
            Message::Installations(event) => self.installations_screen(event),
            Message::Mods(event) => self.mods_screen(event),
            Message::FindMods(event) => self.find_screen(event),
            Message::Modpacks(event) => self.modpacks_screen(event),
            Message::Servers(event) => self.servers_screen(event),
            Message::ServerRuns(server) => self.server_runs(server),
            Message::ServerPrints => self.print_console(),
            Message::Settings(event) => {
                if let settings::Event::Memory(total_mb) = event {
                    self.servers_screen(servers::Event::Memory(total_mb));
                }
                if self.settings.borrow_mut().handle(event) {
                    self.save_settings();
                }
                self.with_window(|window| self.show_settings(window));
            }
            Message::PlayThis(id) => {
                self.with_window(|window| window.set_page(screens::PLAY));
                self.play_screen(Event::Choose(id));
                self.play_screen(Event::Play);
            }
            Message::AddInstallation => {
                self.with_window(|window| window.set_page(screens::INSTALLATIONS));
                self.installations_screen(installations::Event::New);
            }
            Message::Stored { entries, made } => {
                if let Ok(entries) = entries.clone() {
                    let made = made.is_some();
                    self.servers_screen(servers::Event::Installations { entries, made });
                }
                self.installations_screen(installations::Event::Listed(entries.clone()));
                self.play_screen(Event::Listed(entries));
                if let Some(id) = made {
                    self.play_screen(Event::Choose(id));
                }
            }
            Message::Changed(Ok(())) => self.installations_screen(installations::Event::Done),
            Message::Changed(Err(failure)) if self.servers.borrow().makes_installation() => {
                self.servers_screen(servers::Event::InstallationNotMade(failure));
            }
            Message::Changed(Err(failure)) => {
                // Only a first start changes them from the Play screen, which still loads then.
                if self.screen.borrow().is_loading() {
                    self.play_screen(Event::Failed(failure));
                } else {
                    self.installations_screen(installations::Event::Failed(failure));
                }
            }
            Message::Versions(versions) => {
                let latest = versions
                    .as_ref()
                    .map_err(Failure::clone)
                    .and_then(|versions| {
                        let latest = versions.latest_release().map(str::to_owned);
                        latest.ok_or_else(|| Failure::plain(messages::NO_VERSIONS))
                    });
                if let Ok(versions) = &versions {
                    let games = versions.releases().map(str::to_owned).collect();
                    self.modpacks_screen(modpacks::Event::Games(games));
                }
                self.installations_screen(installations::Event::Versions(versions));
                self.play_screen(Event::Latest(latest));
            }
            Message::Hero(picture) => self.with_window(|window| {
                let view = window.global::<PlayView>();
                view.set_hero(Image::from_rgb8(picture));
            }),
            Message::OpenLink(address) => {
                self.runtime.spawn_blocking(move || {
                    if let Err(err) = outside::open(&address) {
                        tracing::warn!("{address} couldn't be opened: {err}");
                    }
                });
            }
            Message::OpenDataFolder => {
                let failed = |failure| Message::Settings(settings::Event::Failed(failure));
                self.open_folder(self.paths.root.clone(), failed);
            }
        }
    }

    fn with_window(&self, show: impl FnOnce(&MainWindow)) {
        if let Some(window) = &*self.window.borrow() {
            show(window);
        }
    }

    fn play_screen(self: &Rc<Self>, event: Event) {
        // One that is being deleted can't be started, nor one whose mods are being changed, nor by an
        // account on its way out.
        if event == Event::Play && self.is_changing() {
            return;
        }
        let effects = self.screen.borrow_mut().handle(event);
        for effect in effects {
            self.carry_out(effect);
        }
        self.with_window(|window| self.show_play(window));
        let starts = self.screen.borrow().is_working();
        let is_news = self.installations.borrow_mut().set_game_starts(starts);
        if is_news {
            self.with_window(|window| self.show_installations(window));
            let effect = self.accounts.borrow_mut().set_game_starts(starts);
            if let Some(effect) = effect {
                self.carry_out_accounts(effect);
            }
            self.with_window(|window| self.show_accounts(window));
            self.servers.borrow_mut().set_game_starts(starts);
            self.with_window(|window| self.show_servers(window));
            self.modpacks.borrow_mut().set_game_starts(starts);
            self.with_window(|window| self.show_modpacks(window));
        }
        self.mods_follow_play();
    }

    fn is_changing(&self) -> bool {
        self.installations.borrow().is_busy()
            || self.mods.borrow().is_busy()
            || self.modpacks.borrow().is_busy()
            || self.accounts.borrow().is_busy()
    }

    fn accounts_screen(self: &Rc<Self>, event: accounts::Event) {
        use accounts::Event;

        if let Event::Loaded(Err(failure)) = &event {
            self.play_screen(play::Event::NoAccounts(failure.clone()));
        }
        let has_changed = matches!(event, Event::Changed(Ok(_)));
        let is_news = matches!(event, Event::Loaded(Ok(_)) | Event::Changed(_));
        // Only then is the name in the field not what the player types.
        let sets_name = !matches!(event, Event::Rename(_));
        let effect = self.accounts.borrow_mut().handle(event);
        if let Some(effect) = effect {
            self.carry_out_accounts(effect);
        }
        if has_changed {
            self.play_screen(play::Event::AccountsChanged);
        }
        if is_news {
            self.list_accounts();
        }
        self.with_window(|window| {
            if sets_name {
                self.show_offline_name(window);
            }
            self.show_accounts(window);
            self.show_play(window);
        });
    }

    /// Shows the accounts as they are now, and plays as the active one.
    fn list_accounts(self: &Rc<Self>) {
        let Some(LoadedAccounts { accounts, .. }) = self.account_list.get() else {
            return;
        };
        self.accounts
            .borrow_mut()
            .set_listed(Listed::from(accounts));
        self.with_window(|window| self.show_accounts(window));
        let active = accounts.active().map(Into::into);
        self.servers.borrow_mut().set_player(active);
        let player = accounts.active_profile();
        let player = player.map_err(|err| Failure::plain(err.sentence()));
        self.play_screen(Event::Player(player));
    }

    fn carry_out_accounts(&self, effect: accounts::Effect) {
        use accounts::Effect;

        match effect {
            Effect::Load => self.load_accounts(),
            Effect::SignIn(way, attempt) => {
                let messages = self.messages.clone();
                let tell = move |news| {
                    let _ =
                        messages.send(Message::Accounts(accounts::Event::SignIn(attempt, news)));
                };
                self.flow.start(way, Arc::new(tell));
            }
            Effect::CancelSignIn => self.flow.cancel(),
            Effect::OpenLink(address) => {
                let _ = self.messages.send(Message::OpenLink(address));
            }
            Effect::Change(change) => self.change_accounts(change),
        }
    }

    fn load_accounts(&self) {
        let list = Arc::clone(&self.account_list);
        let (paths, policy) = (self.paths.clone(), self.policy);
        let (config, passwords) = (self.sign_in.clone(), Arc::clone(&self.passwords));
        let offline_name = self.settings.borrow().settings().offline_name.clone();
        let messages = self.messages.clone();
        self.runtime.spawn(async move {
            let load = || {
                let passwords = Passwords(passwords);
                accounts::load(&paths, config, policy, passwords, &offline_name)
            };
            let loaded = list.get_or_try_init(load).await;
            let warnings = loaded.map(|loaded| loaded.warnings.clone()).map_err(|err| {
                tracing::warn!(error = &err as &dyn std::error::Error, "no accounts");
                Failure::new(&err, &newest_log(&paths.logs()))
            });
            let _ = messages.send(Message::Accounts(accounts::Event::Loaded(warnings)));
        });
    }

    fn change_accounts(&self, change: accounts::Change) {
        let Some(accounts) = self.known_accounts() else {
            return;
        };
        let (logs, messages) = (self.paths.logs(), self.messages.clone());
        self.runtime.spawn(async move {
            let changed = change.apply(&accounts).await.map_err(|err| {
                tracing::warn!(error = &err as &dyn std::error::Error, "the accounts");
                Failure::refused(&err, &newest_log(&logs))
            });
            let _ = messages.send(Message::Accounts(accounts::Event::Changed(changed)));
        });
    }

    /// `None` until they are read. Before that nobody can be chosen, changed or played as.
    fn known_accounts(&self) -> Option<AccountList> {
        let loaded = self.account_list.get()?;
        Some(loaded.accounts.clone())
    }

    fn installations_screen(self: &Rc<Self>, event: installations::Event) {
        // Only then is the name in the field not what the player types.
        let sets_name = !matches!(event, installations::Event::Rename(_));
        let effect = self.installations.borrow_mut().handle(event);
        if let Some(effect) = effect {
            self.carry_out_installations(effect);
        }
        self.with_window(|window| {
            if sets_name && let Some(form) = self.installations.borrow().form() {
                window
                    .global::<InstallationsView>()
                    .set_name(form.name().into());
            }
            self.show_installations(window);
            self.show_play(window);
        });
    }

    fn carry_out(self: &Rc<Self>, effect: Effect) {
        match effect {
            Effect::Load => self.load(),
            Effect::MakeFirst(version) => {
                self.change_store(Change::Create {
                    name: format!("Minecraft {version}"),
                    version,
                    loader: None,
                    memory_mb: None,
                });
            }
            Effect::Remember(id) => self.remember(|settings| {
                settings.selected_installation = Some(id);
            }),
            Effect::Start {
                installation,
                profile,
            } => self.start_game(installation, profile),
            Effect::OpenFile(file) => {
                let messages = self.messages.clone();
                self.runtime.spawn_blocking(move || {
                    // A file that is gone would be the opened program's to complain about.
                    let there = std::fs::metadata(&file);
                    if let Err(err) = there.and_then(|_| outside::open(&file)) {
                        tracing::warn!("{} couldn't be opened: {err}", file.display());
                        let _ = messages.send(Message::Play(Event::NotOpened(file)));
                    }
                });
            }
            Effect::CancelJob => {
                if let Some(job) = &*self.job.borrow() {
                    job.cancel();
                }
            }
            Effect::CloseWindow => self.close_window(),
            Effect::OpenWindow => {
                if let Err(err) = self.open_window() {
                    self.broken.replace(Some(err));
                    quit();
                }
            }
            Effect::Quit => quit(),
        }
    }

    fn carry_out_installations(&self, effect: installations::Effect) {
        match effect {
            installations::Effect::LoadVersions => self.load_versions(),
            installations::Effect::LoadLoaders { kinds, game } => {
                for kind in kinds {
                    self.load_loader(kind, game.clone());
                }
            }
            installations::Effect::Save {
                id,
                name,
                version,
                loader,
                memory_mb,
            } => self.change_store(match id {
                None => Change::Create {
                    name,
                    version,
                    loader,
                    memory_mb,
                },
                Some(id) => Change::Update {
                    id,
                    name,
                    version,
                    loader,
                    memory_mb,
                },
            }),
            installations::Effect::Delete(id) => self.change_store(Change::Delete(id)),
            installations::Effect::OpenFolder { id, game } => {
                let folder = if game {
                    self.store.game_folder(&id)
                } else {
                    self.store.folder(&id)
                };
                let failed =
                    |failure| Message::Installations(installations::Event::Failed(failure));
                self.open_folder(folder, failed);
            }
        }
    }

    /// Changes the installations on a worker, then sends what is on disk.
    fn change_store(&self, change: Change) {
        let store = Arc::clone(&self.store);
        let logs = self.paths.logs();
        let messages = self.messages.clone();
        self.runtime.spawn(async move {
            let failure = |err: Error| {
                tracing::warn!(error = &err as &dyn std::error::Error, "the installations");
                Failure::new(&err, &newest_log(&logs))
            };
            let is_a_change = !matches!(change, Change::Nothing);
            let changed = change.apply(&store).await.map_err(failure);
            let entries = store.list().await.map_err(failure);
            let (made, changed) = match changed {
                Ok(made) => (made, Ok(())),
                Err(failure) => (None, Err(failure)),
            };
            let stored = Message::Stored { entries, made };
            // The Play screen still loads when a first start fails. The form closes on the new list.
            let news = match (is_a_change, changed) {
                (false, _) => vec![stored],
                (true, Ok(())) => vec![stored, Message::Changed(Ok(()))],
                (true, failed) => vec![Message::Changed(failed), stored],
            };
            for message in news {
                let _ = messages.send(message);
            }
        });
    }

    /// Makes the folder should it be missing, and shows it in the system's file manager.
    fn open_folder(&self, folder: PathBuf, failed: fn(Failure) -> Message) {
        let messages = self.messages.clone();
        self.runtime.spawn_blocking(move || {
            let made = std::fs::create_dir_all(&folder);
            if let Err(err) = made.and_then(|()| outside::open(&folder)) {
                tracing::warn!("{} couldn't be opened: {err}", folder.display());
                let _ = messages.send(failed(messages::folder_not_opened(&folder)));
            }
        });
    }

    fn load_versions(&self) {
        let client = self.client();
        let paths = self.paths.clone();
        let messages = self.messages.clone();
        self.runtime.spawn(async move {
            let load = async { VersionManifest::load(&client.await?, &paths).await };
            let listed = load.await.map(Into::into).map_err(|err| {
                tracing::warn!(error = &err as &dyn std::error::Error, "no version list");
                Failure::new(&err, &newest_log(&paths.logs()))
            });
            let _ = messages.send(Message::Versions(listed));
        });
    }

    fn load_loader(&self, kind: LoaderKind, game: String) {
        let client = self.client();
        let paths = self.paths.clone();
        let messages = self.messages.clone();
        self.runtime.spawn(async move {
            let load = async { loader::versions(kind, &game, &client.await?, &paths).await };
            let listed = load.await.map_err(|err| {
                let error = &err as &dyn std::error::Error;
                tracing::warn!(error, "no versions of {}", kind.name());
                Failure::new(&err, &newest_log(&paths.logs()))
            });
            let event = installations::Event::LoaderVersions { kind, game, listed };
            let _ = messages.send(Message::Installations(event));
        });
    }

    /// The one client. Whoever asks first makes it.
    fn client(&self) -> impl Future<Output = Result<Client, Error>> + Send + 'static {
        let client = Arc::clone(&self.client);
        let endpoints = self.endpoints.clone();
        async move {
            let make = || async {
                let agent = user_agent(BuildInfo::current().ua_contact);
                Client::new(endpoints, &agent, ClientOptions::default())
            };
            client.get_or_try_init(make).await.cloned()
        }
    }

    /// The one that every page asks: it remembers the last searches. Boxed, since a future holds the
    /// ones it waits for more than once, and those of a few layers would fill the stack.
    fn modrinth(&self) -> Pin<Box<dyn Future<Output = Result<Arc<Modrinth>, Error>> + Send>> {
        let modrinth = Arc::clone(&self.modrinth);
        let (client, paths) = (self.client(), self.paths.clone());
        Box::pin(async move {
            let make = || async { Ok(Arc::new(Modrinth::new(client.await?, &paths))) };
            modrinth.get_or_try_init(make).await.cloned()
        })
    }

    fn installer(&self) -> impl Future<Output = Result<Arc<ModInstaller>, Error>> + Send + 'static {
        let (installer, modrinth) = (Arc::clone(&self.installer), self.modrinth());
        let mods = Arc::clone(&self.mod_store);
        async move {
            let make = || async { Ok(Arc::new(ModInstaller::new(modrinth.await?, mods))) };
            installer.get_or_try_init(make).await.cloned()
        }
    }

    fn start_game(&self, installation: Installation, profile: LaunchProfile) {
        let Some(accounts) = self.known_accounts() else {
            return;
        };
        let settings = self.settings.borrow().settings().clone();
        let mut request =
            PlayRequest::from_installation(installation, &self.store, &settings, profile);
        request.join = self.server_work.take_join();
        let stop = CancellationToken::new();
        self.job.replace(Some(stop.clone()));
        let (client, paths) = (self.client(), self.paths.clone());
        let messages = self.messages.clone();
        self.runtime.spawn(async move {
            let client = match client.await {
                Ok(client) => client,
                Err(err) => {
                    let failure = failed(&err, &paths.logs());
                    let _ = messages.send(Message::Play(Event::Failed(failure)));
                    return;
                }
            };
            let job = play_with_accounts(request, &accounts, &paths, &client, &Handle::current());
            // Cancel may have been pressed before there was a job to cancel.
            let cancel = job.cancel.clone();
            let passes_it_on = tokio::spawn(async move {
                stop.cancelled().await;
                cancel.cancel();
            });
            watch_game(job, paths.logs(), messages).await;
            passes_it_on.abort();
        });
    }

    fn remember(&self, change: impl FnOnce(&mut Settings)) {
        if self.settings.borrow_mut().change(change) {
            self.save_settings();
        }
    }

    fn save_settings(&self) {
        let file = Arc::clone(&self.settings_file);
        file.put(self.settings.borrow().settings().clone());
        let (paths, messages) = (self.paths.clone(), self.messages.clone());
        self.runtime.spawn_blocking(move || {
            let saved = file.save(&paths).map_err(|err| {
                let cause: &dyn std::error::Error = &err;
                tracing::warn!(error = cause, "the settings weren't saved");
                match err.kind() {
                    // Its sentence is all there is to know.
                    ErrorKind::Unsupported => Failure::plain(err.sentence()),
                    _ => Failure::new(&err, &newest_log(&paths.logs())),
                }
            });
            let _ = messages.send(Message::Settings(settings::Event::Saved(saved)));
        });
    }

    fn open_window(self: &Rc<Self>) -> Result<(), PlatformError> {
        let window = MainWindow::new()?;
        self.connect(&window);
        fill(&window);
        self.show_play(&window);
        self.show_name(&window);
        self.show_installations(&window);
        self.show_modpacks(&window);
        self.show_mods(&window);
        self.show_settings(&window);
        self.show_offline_name(&window);
        self.show_accounts(&window);
        self.show_server_names(&window);
        self.show_servers(&window);
        self.windows_opened.set(self.windows_opened.get() + 1);
        self.log_first_frame(&window);
        window.show()?;
        self.window.replace(Some(window));
        self.follow_console();

        let messages = self.messages.clone();
        self.runtime.spawn_blocking(move || match hero() {
            Ok(picture) => {
                let _ = messages.send(Message::Hero(picture));
            }
            Err(err) => tracing::warn!("no picture on the Play screen: {err}"),
        });
        Ok(())
    }

    /// Hidden is not enough: a window and its renderer live until the component is dropped.
    fn close_window(&self) {
        if let Some(window) = self.window.take() {
            let _ = window.hide();
            drop(window);
            tracing::info!("window {} is gone", self.windows_opened.get());
        }
        self.follow_console();
    }

    fn connect(&self, window: &MainWindow) {
        let sender = || {
            let messages = self.messages.clone();
            move |event: Event| {
                // Refused only when the app is ending.
                let _ = messages.send(Message::Play(event));
            }
        };
        let view = window.global::<PlayView>();
        let to = sender();
        view.on_play(move || to(Event::Play));
        let to = sender();
        view.on_cancel(move || to(Event::Cancel));
        let to = sender();
        view.on_retry(move || to(Event::Retry));
        let to = sender();
        view.on_choose(move |id| to(Event::Choose(id.into())));
        let to = sender();
        view.on_open_crash_report(move || to(Event::OpenCrashReport));
        let to = sender();
        view.on_open_output(move || to(Event::OpenOutput));
        let to = sender();
        view.on_dismiss(move || to(Event::Dismiss));
        let to = sender();
        window.window().on_close_requested(move || {
            to(Event::Close);
            CloseRequestResponse::HideWindow
        });
        let sender = || {
            let messages = self.messages.clone();
            move |message: Message| {
                let _ = messages.send(message);
            }
        };
        let to = sender();
        view.on_add(move || to(Message::AddInstallation));
        let to = sender();
        let about = window.global::<AboutView>();
        about.on_open_link(move |address| to(Message::OpenLink(address.into())));
        let view = window.global::<SettingsView>();
        let to = sender();
        view.on_open_data_folder(move || to(Message::OpenDataFolder));
        let to = sender();
        view.on_pick_memory(move |id| {
            to(Message::Settings(settings::Event::PickMemory(id.into())));
        });
        let to = sender();
        view.on_pick_downloads(move |id| {
            to(Message::Settings(settings::Event::PickDownloads(id.into())));
        });
        let to = sender();
        let view = window.global::<InstallationsView>();
        view.on_play(move |id| to(Message::PlayThis(id.into())));
        let to = sender();
        view.on_open_forge_page(move || to(Message::OpenLink(FORGE_PAGE.to_owned())));
        self.connect_installations(&view);
        self.connect_modpacks(&window.global::<ModpacksView>());
        self.connect_accounts(&window.global::<AccountsView>());
        self.connect_mods(&window.global::<ModsView>());
        self.connect_find(&window.global::<FindView>());
        self.connect_servers(&window.global::<ServersView>());
        self.connect_players(&window.global::<PlayersView>());
        self.connect_server_mods(&window.global::<ServerModsView>());
    }

    fn connect_installations(&self, view: &InstallationsView<'_>) {
        use installations::Event;

        let sender = || {
            let messages = self.messages.clone();
            move |event: Event| {
                let _ = messages.send(Message::Installations(event));
            }
        };
        let to = sender();
        view.on_add(move || to(Event::New));
        let to = sender();
        view.on_edit(move |id| to(Event::Edit(id.into())));
        let to = sender();
        view.on_open_folder(move |id| to(Event::OpenFolder(id.into())));
        let to = sender();
        view.on_ask_delete(move |id| to(Event::AskDelete(id.into())));
        let to = sender();
        view.on_delete(move || to(Event::Delete));
        let to = sender();
        view.on_keep(move || to(Event::Keep));
        let to = sender();
        view.on_rename(move |name| to(Event::Rename(name.into())));
        let to = sender();
        view.on_pick_version(move |version| to(Event::PickVersion(version.into())));
        let to = sender();
        view.on_show_snapshots(move |on| to(Event::ShowSnapshots(on)));
        let to = sender();
        view.on_open_loaders(move || to(Event::OpenLoaders));
        let to = sender();
        view.on_pick_loader(move |uid| to(Event::PickLoader(uid.into())));
        let to = sender();
        view.on_pick_loader_version(move |version| to(Event::PickLoaderVersion(version.into())));
        let to = sender();
        view.on_retry_loader(move || to(Event::RetryLoader));
        let to = sender();
        view.on_pick_memory(move |id| to(Event::PickMemory(id.into())));
        let to = sender();
        view.on_retry(move || to(Event::Retry));
        let to = sender();
        view.on_save(move || to(Event::Save));
        let to = sender();
        view.on_leave(move || to(Event::Leave));
    }

    fn connect_accounts(&self, view: &AccountsView<'_>) {
        use accounts::Event;

        let sender = || {
            let messages = self.messages.clone();
            move |event: Event| {
                let _ = messages.send(Message::Accounts(event));
            }
        };
        let to = sender();
        view.on_add_microsoft(move || to(Event::AddMicrosoft));
        let to = sender();
        view.on_add_offline(move || to(Event::AddOffline));
        let to = sender();
        view.on_use(move |id| to(Event::Use(id.into())));
        let to = sender();
        view.on_ask_remove(move |id| to(Event::AskRemove(id.into())));
        let to = sender();
        view.on_retry(move || to(Event::Retry));
        let to = sender();
        view.on_remove(move || to(Event::Remove));
        let to = sender();
        view.on_keep(move || to(Event::Keep));
        let to = sender();
        view.on_rename(move |name| to(Event::Rename(name.into())));
        let to = sender();
        view.on_save(move || to(Event::Save));
        let to = sender();
        view.on_leave(move || to(Event::Leave));
        let to = sender();
        view.on_use_code(move || to(Event::UseCode));
        let to = sender();
        view.on_open_page(move || to(Event::OpenPage));
        let to = sender();
        view.on_cancel(move || to(Event::Cancel));
    }

    /// Slint draws again only what changed.
    fn show_play(&self, window: &MainWindow) {
        let screen = self.screen.borrow();
        let view = window.global::<PlayView>();
        let rows = screen.rows().into_iter().map(Choice::from);
        if let Some(rows) = changed(&view.get_installations(), rows) {
            view.set_installations(rows);
        }
        view.set_chosen(place(screen.chosen_row()));
        view.set_version(screen.version().into());
        view.set_picker_text(screen.picker_text().into());
        view.set_can_choose(screen.can_choose());
        view.set_can_play(screen.can_play() && !self.is_changing());
        view.set_can_retry(screen.can_retry());
        view.set_asks_for_first(screen.asks_for_first());
        view.set_working(screen.is_working());
        view.set_can_cancel(screen.can_cancel());
        view.set_progress(screen.progress());
        view.set_status(screen.status().into());
        let warnings = screen.warnings().iter().map(SharedString::from);
        if let Some(warnings) = changed(&view.get_warnings(), warnings) {
            view.set_warnings(warnings);
        }
        let (words, details) = parts(screen.problem().as_ref());
        view.set_problem(words);
        view.set_details(details);
        let crash = screen.crash();
        let not_opened = crash.as_ref().and_then(|crash| crash.not_opened);
        let (words, file) = parts(not_opened);
        view.set_not_opened(words);
        view.set_not_opened_file(file);
        view.set_has_crash_report(crash.as_ref().is_some_and(|crash| crash.has_report));
        view.set_crash_advice(crash.as_ref().map_or("", |crash| crash.advice).into());
        let heading = crash.map(|crash| crash.heading);
        view.set_crash_heading(heading.unwrap_or_default().into());
    }

    /// The form's name, on its own: while the player types, the field knows better.
    fn show_name(&self, window: &MainWindow) {
        if let Some(form) = self.installations.borrow().form() {
            window
                .global::<InstallationsView>()
                .set_name(form.name().into());
        }
    }

    fn show_installations(&self, window: &MainWindow) {
        let screen = self.installations.borrow();
        let view = window.global::<InstallationsView>();
        let rows = screen.rows().into_iter().map(InstallationRow::from);
        if let Some(rows) = changed(&view.get_rows(), rows) {
            view.set_rows(rows);
        }
        view.set_in_their_place(screen.in_their_place().into());
        view.set_can_change(screen.can_change());
        view.set_question(screen.question().into());
        let (words, details) = parts(screen.problem());
        view.set_problem(words);
        view.set_details(details);

        let form = screen.form();
        view.set_form_open(form.is_some());
        let Some(form) = form else {
            return;
        };
        view.set_form_title(form.title().into());
        view.set_name_problem(form.problem().into());
        view.set_version_text(form.version_text().into());
        let versions = form.versions();
        let chosen = versions.iter().position(|row| row.id == form.version());
        if let Some(rows) = changed(&view.get_versions(), versions.into_iter().map(Choice::from)) {
            view.set_versions(rows);
        }
        view.set_version_chosen(place(chosen));
        view.set_can_pick_version(form.can_pick_version());
        view.set_snapshots(form.snapshots());
        view.set_version_warning(form.version_warning().into());
        view.set_list_problem(form.list_problem().into());
        let loaders = form.loaders();
        let chosen = loaders.iter().position(|row| row.id == form.loader());
        if let Some(rows) = changed(&view.get_loaders(), loaders.into_iter().map(Choice::from)) {
            view.set_loaders(rows);
        }
        view.set_loader_chosen(place(chosen));
        view.set_loader_text(form.loader_text().into());
        view.set_has_loader(!form.loader().is_empty());
        let (note, link) = form.loader_note();
        view.set_loader_note(note.into());
        view.set_loader_link(link.into());
        let versions = form.loader_versions();
        let chosen = versions
            .iter()
            .position(|row| row.id == form.loader_version());
        view.set_can_pick_loader_version(!versions.is_empty());
        let versions = versions.into_iter().map(Choice::from);
        if let Some(rows) = changed(&view.get_loader_versions(), versions) {
            view.set_loader_versions(rows);
        }
        view.set_loader_version_chosen(place(chosen));
        view.set_loader_version_text(form.loader_version_text().into());
        view.set_loader_problem(form.loader_problem().into());
        view.set_can_retry_loader(form.can_retry_loader());
        let memory = form.memory();
        view.set_memory_text(memory.choices[memory.chosen].text.clone().into());
        view.set_memory_chosen(place(Some(memory.chosen)));
        view.set_memory_warning(memory.warning.into());
        let rows = memory.choices.into_iter().map(Choice::from);
        if let Some(rows) = changed(&view.get_memories(), rows) {
            view.set_memories(rows);
        }
        view.set_can_save(form.can_save());
    }

    /// On its own, as the installation's name is.
    fn show_offline_name(&self, window: &MainWindow) {
        if let Some(form) = self.accounts.borrow().form() {
            window.global::<AccountsView>().set_name(form.name.into());
        }
    }

    fn show_accounts(&self, window: &MainWindow) {
        let screen = self.accounts.borrow();
        let view = window.global::<AccountsView>();
        let (name, kind) = screen.chip();
        view.set_chip_name(name.into());
        view.set_chip_kind(kind.into());
        let rows = screen.rows().iter().map(AccountRow::from);
        if let Some(rows) = changed(&view.get_rows(), rows) {
            view.set_rows(rows);
        }
        view.set_in_their_place(screen.in_their_place().into());
        let notices = screen.notices().map(SharedString::from);
        if let Some(notices) = changed(&view.get_notices(), notices) {
            view.set_notices(notices);
        }
        view.set_status(screen.status().into());
        view.set_can_change(screen.can_change());
        view.set_can_add_offline(screen.can_add_offline());
        view.set_can_retry(screen.can_retry());
        let (words, details) = parts(screen.problem());
        view.set_problem(words);
        view.set_details(details);
        view.set_question(screen.question().into());

        let dialog = screen.sign_in_dialog();
        view.set_signing_in(dialog.is_some());
        if let Some(dialog) = dialog {
            view.set_sign_in_text(dialog.text.into());
            view.set_code(dialog.code.into());
            view.set_can_use_code(dialog.can_use_code);
            view.set_can_cancel(dialog.can_cancel);
        }

        let form = screen.form();
        view.set_form_open(form.is_some());
        if let Some(form) = form {
            let (words, details) = parts(form.problem);
            view.set_form_problem(words);
            view.set_form_details(details);
            view.set_can_save(form.can_save);
        }
    }

    fn show_settings(&self, window: &MainWindow) {
        let screen = self.settings.borrow();
        let view = window.global::<SettingsView>();
        let memory = screen.memory();
        view.set_memory_text(memory.choices[memory.chosen].text.clone().into());
        view.set_memory_chosen(place(Some(memory.chosen)));
        view.set_memory_warning(memory.warning.into());
        let rows = memory.choices.into_iter().map(Choice::from);
        if let Some(rows) = changed(&view.get_memories(), rows) {
            view.set_memories(rows);
        }
        let downloads = screen.settings().concurrent_downloads;
        view.set_downloads_text(downloads.to_string().into());
        view.set_downloads_chosen(i32::from(downloads) - 1);
        let rows = screen.downloads().into_iter().map(Choice::from);
        if let Some(rows) = changed(&view.get_downloads(), rows) {
            view.set_downloads(rows);
        }
        let (words, details) = parts(screen.problem());
        view.set_problem(words);
        view.set_details(details);
    }

    /// The GPU renderer says when it drew. The CPU one has no such notice, so there the window's
    /// background tells that a frame is being drawn, and the next turn of the event loop that it was.
    fn log_first_frame(&self, window: &MainWindow) {
        let number = self.windows_opened.get();
        let drawn = Cell::new(false);
        let notice = window.window().set_rendering_notifier(move |state, _api| {
            if matches!(state, RenderingState::AfterRendering) && !drawn.replace(true) {
                tracing::info!("window {number} drew its first frame, on the GPU");
            }
        });
        let on_the_gpu = notice.is_ok();
        let drawn = Cell::new(false);
        window.global::<Paint>().on_back(move |color| {
            if !on_the_gpu && !drawn.replace(true) {
                Timer::single_shot(Duration::ZERO, move || {
                    tracing::info!("window {number} drew its first frame, on the CPU");
                });
            }
            color
        });
    }
}

impl From<screens::Choice> for Choice {
    fn from(choice: screens::Choice) -> Self {
        Self {
            id: choice.id.into(),
            text: choice.text.into(),
            note: choice.note.into(),
            blocked: choice.blocked,
        }
    }
}

impl From<Row> for InstallationRow {
    fn from(row: Row) -> Self {
        Self {
            id: row.id.into(),
            name: row.name.into(),
            note: row.note.into(),
            usable: row.usable,
        }
    }
}

impl From<&accounts::Row> for AccountRow {
    fn from(row: &accounts::Row) -> Self {
        Self {
            id: (&row.id).into(),
            name: (&row.name).into(),
            kind: row.kind.into(),
            state: row.state.into(),
            needs_care: row.needs_care,
            active: row.is_active,
        }
    }
}

/// `None` when the list is as it was: a new model makes every row again and takes the keyboard away
/// from the one that has it.
fn changed<T: Clone + PartialEq + 'static>(
    old: &ModelRc<T>,
    new: impl Iterator<Item = T>,
) -> Option<ModelRc<T>> {
    let new: Vec<T> = new.collect();
    let is_same = old.row_count() == new.len() && old.iter().eq(new.iter().cloned());
    (!is_same).then(|| ModelRc::new(VecModel::from(new)))
}

/// A row's place as Slint has it, -1 for none.
fn place(row: Option<usize>) -> i32 {
    row.and_then(|row| i32::try_from(row).ok()).unwrap_or(-1)
}

fn parts(failure: Option<&Failure>) -> (SharedString, SharedString) {
    failure.map_or_else(Default::default, |failure| {
        ((&failure.words).into(), (&failure.details).into())
    })
}

/// Follows the job, then the game it started, to the game's end.
async fn watch_game(
    job: JobHandle<RunningGame>,
    logs: PathBuf,
    messages: UnboundedSender<Message>,
) {
    let send = |event| {
        let _ = messages.send(Message::Play(event));
    };
    let show = |progress| send(Event::Progress(progress));
    let warn = |text| send(Event::Warning(text));
    let game = match follow(job, show, warn).await {
        Ok(game) => game,
        Err(err) if err.kind() == ErrorKind::Cancelled => return send(Event::Stopped),
        Err(err) => return send(Event::Failed(failed(&err, &logs))),
    };
    tracing::info!("the game runs as process {}", game.pid);
    send(Event::Started);
    let verdict = game.wait().await;
    tracing::info!("why the game ended: {:?}", verdict.reason);
    send(Event::Exited(verdict));
}

fn failed(err: &Error, logs: &Path) -> Failure {
    tracing::warn!(
        error = err as &dyn std::error::Error,
        "the game wasn't started"
    );
    Failure::new(err, &newest_log(logs))
}

/// What never changes while the window is open.
fn fill(window: &MainWindow) {
    window.set_name(messages::NAME.into());
    window.set_pages(texts(PAGES));
    let about = window.global::<AboutView>();
    about.set_title(messages::version_line().into());
    let paragraphs = PARAGRAPHS.map(|about::Paragraph { text, link }| {
        let (link, address) = link.unwrap_or_default();
        Paragraph {
            text: text.into(),
            link: link.into(),
            address: address.into(),
        }
    });
    about.set_paragraphs(ModelRc::new(VecModel::from(paragraphs.to_vec())));
}

fn texts<const N: usize>(texts: [&str; N]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(texts.map(SharedString::from).to_vec()))
}

/// The picture behind the Play screen. It takes tens of milliseconds, so a worker does it.
fn hero() -> Result<SharedPixelBuffer<Rgb8Pixel>, image::ImageError> {
    let picture = image::load_from_memory_with_format(HERO, image::ImageFormat::Jpeg)?;
    let picture = picture.into_rgb8();
    let (width, height) = picture.dimensions();
    Ok(SharedPixelBuffer::clone_from_slice(
        picture.as_raw(),
        width,
        height,
    ))
}

fn quit() {
    // It fails only when no event loop runs.
    let _ = slint::quit_event_loop();
}

/// A small window with a few sentences, for a start that can't go on. Returns when it is closed.
pub fn show_notice(text: &str, details: &str) -> Result<(), PlatformError> {
    let window = notice(text, details)?;
    window.run()
}

fn notice(text: &str, details: &str) -> Result<NoticeWindow, PlatformError> {
    let window = NoticeWindow::new()?;
    window.set_name(messages::NAME.into());
    window.set_text(text.into());
    window.set_details(details.into());
    window.on_read(quit);
    Ok(window)
}

#[cfg(test)]
mod tests;

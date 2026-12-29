//! The Servers page and the workers behind it. The servers outlive the window, and end with the app.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::pin::pin;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use prism_rust_core::auth::accounts::{Account, AccountKind};
use prism_rust_core::error::{Error, ErrorKind};
use prism_rust_core::installation::InstallationStore;
use prism_rust_core::launch::args::JoinTarget;
use prism_rust_core::loader;
use prism_rust_core::meta::manifest::VersionManifest;
use prism_rust_core::modplatform::modrinth::Modrinth;
use prism_rust_core::net::client::Client;
use prism_rust_core::paths::DataPaths;
use prism_rust_core::server::console::CONSOLE_LINES;
use prism_rust_core::server::mods::{Notes, ServerPack, Source, read_pack};
use prism_rust_core::server::profiles::Profiles;
use prism_rust_core::server::properties::PORT;
use prism_rust_core::server::{
    self, Made, RunningServer, Server, ServerStore, StartMode, State, lan, next_free_port,
};
use prism_rust_core::task::{JobHandle, Progress};
use slint::{ComponentHandle, Model as _, ModelRc, SharedString, VecModel};
use tokio::runtime::Handle;
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::{AbortHandle, JoinHandle};
use tokio_util::sync::CancellationToken;

use super::mods_page::updated;
use super::players_panel::{empty_fields, show_players};
use super::server_mods_panel::show_server_mods;
use super::ui::{Choice, MainWindow, OptionalFile, ServerRow, ServersView, SettingRow};
use super::{App, Change as StoreChange, Message, changed, parts, place};
use crate::job::follow;
use crate::messages::{self, Failure};
use crate::panics::newest_log;
use crate::picker::Wanted;
use crate::screens::modpacks::Optional;
use crate::screens::servers::form::{Field, Kind, MadeOf, NewForm, Origin, Wanted as Asked};
use crate::screens::servers::known::{read, read_all};
use crate::screens::servers::loader::LoaderPicker;
use crate::screens::servers::{
    Change, Done, Effect, Event, NotStarted, Player, Row, ServersScreen,
};
use crate::screens::settings::MemoryPicker;

/// The window hears of new lines at most 15 times a second.
const LOOK: Duration = Duration::from_millis(67);
const THIS_COMPUTER: &str = "localhost";

/// What outlives the page.
pub(super) struct ServerWork {
    pub(super) store: ServerStore,
    pub(super) profiles: Profiles,
    /// The last run of each server, so that its console can be read when it has ended.
    runs: RefCell<HashMap<String, Run>>,
    /// Cancelled when the app ends.
    leaving: CancellationToken,
    creating: RefCell<CancellationToken>,
    /// Everything that may start a server or looks after one.
    tasks: RefCell<Vec<JoinHandle<()>>>,
    shown: RefCell<Shown>,
    lines: Rc<VecModel<SharedString>>,
    /// For the game that is about to start.
    join: RefCell<Option<JoinTarget>>,
}

struct Run {
    stop: CancellationToken,
    /// `None` until its process runs.
    server: Option<RunningServer>,
}

/// The console of the server whose page, or players, are open.
#[derive(Default)]
struct Shown {
    server: Option<RunningServer>,
    seen: u64,
    watcher: Option<AbortHandle>,
}

impl ServerWork {
    pub(super) fn new(paths: &DataPaths) -> Self {
        Self {
            store: ServerStore::new(paths),
            profiles: Profiles::new(paths),
            runs: RefCell::default(),
            leaving: CancellationToken::new(),
            creating: RefCell::default(),
            tasks: RefCell::default(),
            shown: RefCell::default(),
            lines: Rc::default(),
            join: RefCell::default(),
        }
    }

    pub(super) fn take_join(&self) -> Option<JoinTarget> {
        self.join.take()
    }

    fn keep(&self, task: JoinHandle<()>) {
        let mut tasks = self.tasks.borrow_mut();
        tasks.retain(|task| !task.is_finished());
        tasks.push(task);
    }
}

impl From<Account> for Player {
    fn from(account: Account) -> Self {
        Self {
            is_offline: account.kind == AccountKind::Offline,
            name: account.name,
        }
    }
}

impl App {
    pub(super) fn servers_screen(self: &Rc<Self>, event: Event) {
        // Each of these can give the new server its name.
        let names_it = matches!(
            event,
            Event::New | Event::MakeOf(_) | Event::PickInstallation(_) | Event::PackRead(_)
        );
        let empties_fields = match &event {
            Event::OpenPlayers => true,
            Event::Players(event) => event.uses_up_what_is_typed(),
            _ => false,
        };
        let effects = self.servers.borrow_mut().handle(event);
        for effect in effects {
            self.carry_out_servers(effect);
        }
        self.follow_console();
        self.with_window(|window| {
            if names_it {
                self.show_server_names(window);
            }
            if empties_fields {
                empty_fields(window);
            }
            self.show_servers(window);
        });
    }

    fn carry_out_servers(self: &Rc<Self>, effect: Effect) {
        let work = &self.server_work;
        match effect {
            Effect::Read => {
                let (store, logs) = (work.store.clone(), self.paths.logs());
                self.answer(async move { listed(&store, &logs).await });
            }
            Effect::FindAddresses => {
                self.answer(async {
                    let found = tokio::task::spawn_blocking(|| {
                        lan::addresses().unwrap_or_else(|err| {
                            let error = &err as &dyn std::error::Error;
                            tracing::warn!(error, "no address for friends");
                            Vec::new()
                        })
                    });
                    Event::Addresses(found.await.unwrap_or_default())
                });
            }
            Effect::LoadVersions => {
                let (client, paths) = (self.client(), self.paths.clone());
                self.answer(async move {
                    let load = async { VersionManifest::load(&client.await?, &paths).await };
                    let versions = load.await.map(Into::into);
                    Event::Versions(versions.map_err(|err| failed(&err, &paths.logs())))
                });
            }
            Effect::LoadLoader(kind, game) => {
                let (client, paths) = (self.client(), self.paths.clone());
                self.answer(async move {
                    let load =
                        async { loader::versions(kind, &game, &client.await?, &paths).await };
                    let listed = load.await.map_err(|err| failed(&err, &paths.logs()));
                    Event::LoaderVersions { kind, game, listed }
                });
            }
            Effect::AskForPack => self.with_window(|window| {
                let answer = self.picker.ask(Wanted::Modpack, window.window());
                self.answer(async move { Event::Picked(answer.await) });
            }),
            Effect::ReadPack(file) => {
                let (client, paths) = (self.client(), self.paths.clone());
                self.answer(async move {
                    let read = async { read_pack(file, &client.await?, &paths).await };
                    let read = read.await.map(Box::new);
                    Event::PackRead(read.map_err(|err| failed(&err, &paths.logs())))
                });
            }
            Effect::Start(id) => self.start_server(id),
            Effect::Stop(id) => {
                if let Some(run) = work.runs.borrow().get(&id) {
                    run.stop.cancel();
                    if let Some(server) = &run.server {
                        server.stop();
                    }
                }
            }
            Effect::CancelCreate => work.creating.borrow().cancel(),
            Effect::Look(id) => {
                let picked = self.screen.borrow().chosen().map(|one| one.id.clone());
                let (store, logs) = (work.store.clone(), self.paths.logs());
                self.answer(async move {
                    let known = read(&store, &id).await;
                    let known = known.map_err(|err| failed(&err, &logs));
                    Event::Looked { known, picked }
                });
            }
            Effect::Join { installation, port } => {
                work.join.replace(Some(JoinTarget {
                    host: THIS_COMPUTER.to_owned(),
                    port,
                }));
                self.receive(Message::PlayThis(installation));
                // Play may have had a reason not to start, and the next game joins nothing.
                work.join.take();
            }
            Effect::MakeInstallation(version) => self.change_store(StoreChange::Create {
                name: format!("Minecraft {version}"),
                version,
                loader: None,
                memory_mb: None,
            }),
            Effect::ReadSettings(id) => {
                let (store, logs) = (work.store.clone(), self.paths.logs());
                self.answer(async move {
                    let read = store.properties(&id).await;
                    let read = read.map_err(|err| failed(&err, &logs));
                    Event::Settings { id, read }
                });
            }
            Effect::ReadPlayers(id) => self.read_players(id),
            Effect::Order(id, order) => self.order_players(id, order),
            Effect::ReadMods(id, round) => self.read_server_mods(id, round),
            Effect::AskForMod => self.ask_for_server_mod(),
            Effect::ChangeMods(id, change) => self.change_server_mods(id, change),
            Effect::Change(change) => self.change_servers(change),
            Effect::Send(id, text) => self.send_command(&id, &text),
            Effect::TurnPvp(id, on) => {
                let (store, paths) = (work.store.clone(), self.paths.clone());
                let client = self.client();
                self.answer(async move {
                    let told =
                        async { server::set_pvp(&id, on, &store, &paths, &client.await?).await };
                    Event::ToldPvp(told.await.map_err(|err| failed(&err, &paths.logs())))
                });
            }
            Effect::OpenFolder(id) => {
                let failed = |failure| Message::Servers(Event::FolderNotOpened(failure));
                self.open_folder(work.store.folder(&id), failed);
            }
            Effect::OpenLink(address) => {
                let _ = self.messages.send(Message::OpenLink(address.to_owned()));
            }
        }
    }

    /// Works beside the window, and sends what comes of it.
    pub(super) fn answer(&self, work: impl Future<Output = Event> + Send + 'static) {
        let messages = self.messages.clone();
        self.runtime.spawn(async move {
            let _ = messages.send(Message::Servers(work.await));
        });
    }

    fn start_server(&self, id: String) {
        let work = &self.server_work;
        let stop = work.leaving.child_token();
        let run = Run {
            stop: stop.clone(),
            server: None,
        };
        work.runs.borrow_mut().insert(id.clone(), run);
        let (client, messages) = (self.client(), self.messages.clone());
        let (store, paths) = (work.store.clone(), self.paths.clone());
        let task = self.runtime.spawn(async move {
            let show = |progress| {
                let event = Event::Progress(Some(id.clone()), progress);
                let _ = messages.send(Message::Servers(event));
            };
            let started = async {
                let (client, handle) = (client.await?, Handle::current());
                let job = server::start(&id, StartMode::Play, &store, &paths, &client, &handle);
                follow_until(job, &stop, show).await
            };
            match started.await {
                Ok(server) => look_after(server, &stop, &messages).await,
                Err(err) => {
                    let why = why_not(&err, &id, &store, &paths.logs()).await;
                    let _ = messages.send(Message::Servers(Event::NotStarted(id, why)));
                }
            }
        });
        work.keep(task);
    }

    /// A server's process runs, and its console can be read.
    pub(super) fn server_runs(self: &Rc<Self>, server: RunningServer) {
        if let Some(run) = self.server_work.runs.borrow_mut().get_mut(server.id()) {
            // Stop may have been pressed before there was a process to tell.
            if run.stop.is_cancelled() {
                server.stop();
            }
            run.server = Some(server);
        }
        self.follow_console();
    }

    fn send_command(&self, id: &str, text: &str) {
        let runs = self.server_work.runs.borrow();
        let server = runs.get(id).and_then(|run| run.server.as_ref());
        let sent = match server {
            Some(server) => server.send(text).map_err(|err| err.sentence().to_owned()),
            None => Err(messages::NO_COMMANDS_NOW.to_owned()),
        };
        if sent.is_ok() {
            self.with_window(|window| window.global::<ServersView>().set_command("".into()));
        }
        let mut screen = self.servers.borrow_mut();
        screen.handle(Event::Sent(sent.map_err(Failure::plain)));
    }

    /// Changes the servers, then sends what is on disk.
    fn change_servers(&self, change: Change) {
        let work = &self.server_work;
        let stop = work.leaving.child_token();
        if matches!(change, Change::Create(_)) {
            work.creating.replace(stop.clone());
        }
        let desk = Desk {
            store: work.store.clone(),
            paths: self.paths.clone(),
            messages: self.messages.clone(),
            stop,
            installations: Arc::clone(&self.store),
        };
        let (client, modrinth) = (self.client(), self.modrinth());
        let task = self.runtime.spawn(async move {
            let logs = desk.paths.logs();
            let ended = match desk.apply(&change, client, modrinth).await {
                Err(err) if err.kind() == ErrorKind::Cancelled => Ok(Done::Cancelled),
                ended => ended.map_err(|err| failed(&err, &logs)),
            };
            let listed = listed(&desk.store, &logs).await;
            for event in [listed, Event::Changed(change, ended)] {
                let _ = desk.messages.send(Message::Servers(event));
            }
        });
        work.keep(task);
    }

    /// Follows the console of the server whose page or players are open, and of no other. Without a
    /// window nobody is told of new lines.
    pub(super) fn follow_console(&self) {
        let work = &self.server_work;
        let has_window = self.window.borrow().is_some();
        let screen = self.servers.borrow();
        let runs = work.runs.borrow();
        let wanted = screen.listens_to().filter(|_| has_window);
        let wanted = wanted.and_then(|id| runs.get(id)?.server.as_ref());
        let mut shown = work.shown.borrow_mut();
        let key = |server: &RunningServer| (server.id().to_owned(), server.pid());
        if shown.server.as_ref().map(key) == wanted.map(key) {
            return;
        }
        if let Some(watcher) = shown.watcher.take() {
            watcher.abort();
        }
        work.lines.set_vec(Vec::new());
        *shown = Shown::default();
        if let Some(server) = wanted {
            let watch = tell_of_lines(server.clone(), self.messages.clone());
            shown.watcher = Some(self.runtime.spawn(watch).abort_handle());
            shown.server = Some(server.clone());
        }
        drop(shown);
        self.print_console();
    }

    /// Adds the new lines, and forgets the oldest as core does.
    pub(super) fn print_console(&self) {
        let ServerWork { shown, lines, .. } = &self.server_work;
        let mut shown = shown.borrow_mut();
        let Some(server) = &shown.server else {
            return;
        };
        let (new, count) = server.console().since(shown.seen);
        self.tell_players(server.id(), &new);
        shown.seen = count;
        let too_many = (lines.row_count() + new.len()).saturating_sub(CONSOLE_LINES);
        for _ in 0..too_many.min(lines.row_count()) {
            lines.remove(0);
        }
        lines.extend(new.into_iter().map(SharedString::from));
        self.with_window(|window| {
            let view = window.global::<ServersView>();
            view.set_printed(view.get_printed().wrapping_add(1));
        });
    }

    /// Ends every server, also one that is just being started or made. For the end of the app.
    pub async fn stop_servers(&self) {
        self.server_work.leaving.cancel();
        server::stop_all().await;
        // One that started in this very moment is stopped by its own task.
        for task in self.server_work.tasks.take() {
            let _ = task.await;
        }
    }

    pub(super) fn connect_servers(&self, view: &ServersView<'_>) {
        view.set_console(ModelRc::from(self.server_work.lines.clone()));
        let sender = || {
            let messages = self.messages.clone();
            move |event: Event| {
                let _ = messages.send(Message::Servers(event));
            }
        };
        let to = sender();
        view.on_opened(move || to(Event::Opened));
        let to = sender();
        view.on_add(move || to(Event::New));
        let to = sender();
        view.on_show(move |id| to(Event::Show(id.into())));
        let to = sender();
        view.on_back(move || to(Event::Back));
        let to = sender();
        view.on_start(move |id| to(Event::Start(id.into())));
        let to = sender();
        view.on_stop(move |id| to(Event::Stop(id.into())));
        let to = sender();
        view.on_join(move |id| to(Event::Join(id.into())));
        let to = sender();
        view.on_open_folder(move |id| to(Event::OpenFolder(id.into())));
        let to = sender();
        view.on_ask_delete(move |id| to(Event::AskDelete(id.into())));
        let to = sender();
        view.on_answer(move |yes| to(if yes { Event::Yes } else { Event::No }));
        let to = sender();
        view.on_read_eula(move || to(Event::ReadEula));
        let to = sender();
        view.on_accept_eula(move || to(Event::AcceptEula));
        let to = sender();
        view.on_send(move |text| to(Event::Send(text.into())));
        let to = sender();
        view.on_open_settings(move || to(Event::OpenSettings));
        let to = sender();
        view.on_open_players(move || to(Event::OpenPlayers));
        let to = sender();
        view.on_open_mods(move || to(Event::OpenMods));
        let to = sender();
        view.on_make_of(move |place| {
            let place = usize::try_from(place).ok();
            if let Some(made_of) = place.and_then(|place| MadeOf::ALL.get(place)) {
                to(Event::MakeOf(*made_of));
            }
        });
        let to = sender();
        view.on_open_loaders(move || to(Event::OpenLoaders));
        let to = sender();
        view.on_pick_loader(move |uid| to(Event::PickLoader(uid.into())));
        let to = sender();
        view.on_pick_loader_version(move |version| to(Event::PickLoaderVersion(version.into())));
        let to = sender();
        view.on_retry_loader(move || to(Event::RetryLoader));
        let to = sender();
        view.on_pick_installation(move |id| to(Event::PickInstallation(id.into())));
        let to = sender();
        view.on_choose_file(move || to(Event::ChooseFile));
        let to = sender();
        view.on_tick(move |path, on| {
            let path = path.into();
            to(Event::Tick { path, on });
        });
        let to = sender();
        view.on_rename(move |name| to(Event::Rename(name.into())));
        let to = sender();
        view.on_pick_version(move |version| to(Event::PickVersion(version.into())));
        let to = sender();
        view.on_show_snapshots(move |on| to(Event::ShowSnapshots(on)));
        let to = sender();
        view.on_accept_when_made(move |on| to(Event::AcceptWhenMade(on)));
        let to = sender();
        view.on_make_operator(move |on| to(Event::MakeOperator(on)));
        let to = sender();
        view.on_name_operator(move |name| to(Event::NameOperator(name.into())));
        let to = sender();
        view.on_retry(move || to(Event::Retry));
        let to = sender();
        view.on_create(move || to(Event::Create));
        let to = sender();
        view.on_set(move |key, value| {
            let (key, value) = (key.into(), value.into());
            to(Event::Set { key, value });
        });
        let to = sender();
        view.on_turn_pvp(move |on| to(Event::TurnPvp(on)));
        let to = sender();
        view.on_save(move || to(Event::Save));
        let to = sender();
        view.on_pick_memory(move |id| to(Event::PickMemory(id.into())));
        let to = sender();
        view.on_leave(move || to(Event::Leave));
    }

    /// On their own: while the player types, the fields know better.
    pub(super) fn show_server_names(&self, window: &MainWindow) {
        if let Some(form) = self.servers.borrow().new_form() {
            let view = window.global::<ServersView>();
            view.set_name(form.name().into());
            view.set_operator(form.operator().into());
        }
    }

    pub(super) fn show_servers(&self, window: &MainWindow) {
        let screen = self.servers.borrow();
        show_players(&screen, window);
        show_server_mods(&screen, window);
        let view = window.global::<ServersView>();
        let rows = screen.rows().into_iter().map(ServerRow::from);
        if let Some(rows) = updated(&view.get_rows(), rows.collect()) {
            view.set_rows(rows);
        }
        view.set_in_their_place(screen.in_their_place().into());
        view.set_can_change(screen.can_change());
        let (words, details) = parts(screen.problem().as_ref());
        view.set_problem(words);
        view.set_details(details);
        // The words stay while the question goes, so it doesn't close empty.
        let asked = screen.question();
        view.set_asks(asked.is_some());
        if let Some(asked) = asked {
            view.set_question(asked.text.into());
            view.set_yes(asked.yes.into());
            view.set_no(asked.no.into());
            view.set_deletes(asked.deletes);
        }

        let page = screen.server();
        view.set_page_open(page.is_some());
        if let Some(page) = page {
            view.set_server(page.row.into());
            view.set_progress(page.progress.into());
            view.set_needs_eula(page.needs_eula);
            view.set_address(page.address.into());
            view.set_firewall(page.firewall.into());
            view.set_refusal(screen.refusal().into());
        }

        let form = screen.new_form();
        view.set_form_open(form.is_some());
        if let Some(form) = form {
            let tabs = MadeOf::ALL.map(|tab| tab.text().into());
            if let Some(tabs) = updated(&view.get_tabs(), tabs.into()) {
                view.set_tabs(tabs);
            }
            let tab = MadeOf::ALL.iter().position(|tab| *tab == form.made_of());
            view.set_tab(place(tab));
            view.set_tab_note(form.note().into());
            show_loader(&view, &form.loader);
            show_installations(&view, &screen, form);
            view.set_can_choose_file(form.can_choose_file());
            view.set_pack_text(form.pack_text().into());
            view.set_optional_text(form.optional_text().into());
            let optional = form.optional().into_iter().map(OptionalFile::from);
            if let Some(rows) = updated(&view.get_optional(), optional.collect()) {
                view.set_optional(rows);
            }
            view.set_name_problem(form.name_problem().into());
            view.set_version_text(form.version_text().into());
            let versions = form.versions();
            let chosen = versions.iter().position(|row| row.id == form.version());
            let versions = versions.into_iter().map(Choice::from);
            if let Some(rows) = changed(&view.get_versions(), versions) {
                view.set_versions(rows);
            }
            view.set_version_chosen(place(chosen));
            view.set_can_pick_version(form.can_pick_version());
            view.set_snapshots(form.snapshots());
            view.set_list_problem(form.list_problem().into());
            view.set_accepts_eula(form.accepts_eula());
            view.set_makes_operator(form.makes_operator());
            view.set_operator_problem(form.operator_problem().into());
            view.set_creating(screen.creating().into());
            view.set_can_create(screen.can_create());
            show_memory(&view, form.memory(screen.total_mb()));
        }

        let settings = screen.settings();
        view.set_settings_open(settings.is_some());
        if let Some(form) = settings {
            let rows = form.fields.iter().map(SettingRow::from).collect();
            if let Some(rows) = updated(&view.get_settings(), rows) {
                view.set_settings(rows);
            }
            view.set_can_save(screen.can_save());
            view.set_cant_save(screen.locks_settings().into());
            view.set_pvp_rule(form.has_pvp_rule());
            view.set_can_turn_pvp(screen.is_settings_server_running());
            view.set_told((&form.told).into());
            show_memory(&view, form.memory(screen.total_mb()));
        }
    }
}

fn show_loader(view: &ServersView<'_>, loader: &LoaderPicker) {
    let kinds = loader.kinds();
    let chosen = kinds.iter().position(|row| row.id == loader.kind());
    view.set_loader_text(loader.kind_text().into());
    view.set_loader_chosen(place(chosen));
    if let Some(rows) = changed(&view.get_loaders(), kinds.into_iter().map(Choice::from)) {
        view.set_loaders(rows);
    }
    view.set_has_loader(!loader.kind().is_empty());
    let versions = loader.versions();
    let chosen = versions.iter().position(|row| row.id == loader.version());
    view.set_can_pick_loader_version(!versions.is_empty());
    view.set_loader_version_text(loader.version_text().into());
    view.set_loader_version_chosen(place(chosen));
    let versions = versions.into_iter().map(Choice::from);
    if let Some(rows) = changed(&view.get_loader_versions(), versions) {
        view.set_loader_versions(rows);
    }
    view.set_loader_problem(loader.problem().into());
    view.set_can_retry_loader(loader.can_retry());
}

fn show_installations(view: &ServersView<'_>, screen: &ServersScreen, form: &NewForm) {
    let installations = screen.installations();
    let picked = form.installation();
    let id = picked.map(|one| &one.id);
    let chosen = installations.iter().position(|row| Some(&row.id) == id);
    let text = match picked {
        Some(one) => &one.name,
        None if installations.is_empty() => messages::NO_INSTALLATIONS,
        None => messages::PICK_AN_INSTALLATION,
    };
    view.set_can_pick_installation(!installations.is_empty());
    view.set_installation_text(text.into());
    view.set_installation_chosen(place(chosen));
    let rows = installations.into_iter().map(Choice::from);
    if let Some(rows) = changed(&view.get_installations(), rows) {
        view.set_installations(rows);
    }
    view.set_installation_problem(form.installation_problem().into());
}

fn show_memory(view: &ServersView<'_>, memory: MemoryPicker) {
    view.set_memory_text(memory.choices[memory.chosen].text.clone().into());
    view.set_memory_chosen(place(Some(memory.chosen)));
    view.set_memory_warning(memory.warning.into());
    let rows = memory.choices.into_iter().map(Choice::from);
    if let Some(rows) = changed(&view.get_memories(), rows) {
        view.set_memories(rows);
    }
}

impl From<Optional> for OptionalFile {
    fn from(file: Optional) -> Self {
        Self {
            path: file.path.into(),
            text: file.text.into(),
            on: file.on,
        }
    }
}

impl From<Row> for ServerRow {
    fn from(row: Row) -> Self {
        Self {
            id: row.id.into(),
            name: row.name.into(),
            note: row.note.into(),
            status: row.status.into(),
            can_start: row.can_start,
            can_stop: row.can_stop,
            can_join: row.can_join,
            has_loader: row.has_loader,
            usable: row.usable,
        }
    }
}

impl From<&Field> for SettingRow {
    fn from(field: &Field) -> Self {
        let choices = field.choices();
        let chosen = choices.iter().position(|choice| choice.id == field.value);
        let choices: Vec<Choice> = choices.into_iter().map(Choice::from).collect();
        let kind = match field.kind {
            Kind::Text => "text",
            Kind::Words(_) => "words",
            Kind::Switch => "switch",
        };
        let warning = match &*field.problem {
            "" => field.warning(),
            problem => problem,
        };
        Self {
            key: field.key.into(),
            label: field.label.into(),
            kind: kind.into(),
            value: field.text().into(),
            on: field.is_on(),
            choices: ModelRc::new(VecModel::from(choices)),
            chosen: place(chosen),
            warning: warning.into(),
        }
    }
}

/// What a change needs.
struct Desk {
    store: ServerStore,
    paths: DataPaths,
    messages: UnboundedSender<Message>,
    stop: CancellationToken,
    installations: Arc<InstallationStore>,
}

impl Desk {
    async fn apply(
        &self,
        change: &Change,
        client: impl Future<Output = Result<Client, Error>>,
        modrinth: impl Future<Output = Result<Arc<Modrinth>, Error>>,
    ) -> Result<Done, Error> {
        let Self { store, paths, .. } = self;
        match change {
            Change::Create(wanted) => {
                let show = |progress| {
                    let event = Event::Progress(None, progress);
                    let _ = self.messages.send(Message::Servers(event));
                };
                let (new, handle) = (wanted.server.clone(), Handle::current());
                let source = match &wanted.origin {
                    Origin::Nothing => {
                        let snapshots = wanted.with_snapshots;
                        let job =
                            server::create(new, snapshots, store, paths, &client.await?, &handle);
                        let made = follow_until(job, &self.stop, show).await?;
                        return self.finish(wanted, made, Notes::default()).await;
                    }
                    Origin::Installation(id) => {
                        // One that was deleted in the meantime would have no mods to copy.
                        let from = self.installations.get(id).await?;
                        Source::Installation {
                            game_folder: self.installations.game_folder(&from.id),
                            modrinth: modrinth.await?,
                        }
                    }
                    Origin::Pack(pack, choices) => {
                        Source::Pack(ServerPack::clone(pack), choices.clone())
                    }
                };
                let job = server::create_from(new, source, store, paths, &client.await?, &handle);
                let Made { server, notes } = follow_until(job, &self.stop, show).await?;
                return self.finish(wanted, server, notes).await;
            }
            Change::AcceptEula(id) => server::accept_eula(store, id).await?,
            Change::Delete(id) => store.delete(id).await?,
            Change::Save(id, changes) => {
                if !changes.properties.is_empty() {
                    let properties = changes.properties.clone();
                    store.change_properties(id, properties).await?;
                }
                if let Some(on) = changes.pvp {
                    server::set_pvp(id, on, store, paths, &client.await?).await?;
                }
                let memory_mb = changes.memory_mb;
                let change = move |server: &mut Server| server.memory_mb = memory_mb;
                store.update(id, change).await?;
            }
            Change::UsePort(id, port) => {
                let port = vec![(PORT.to_owned(), port.to_string())];
                store.change_properties(id, port).await?;
            }
            Change::NoteShown(id) => {
                let change = |server: &mut Server| server.join_note_shown = true;
                store.update(id, change).await?;
            }
        }
        Ok(Done::Changed)
    }

    async fn finish(&self, wanted: &Asked, made: Server, notes: Notes) -> Result<Done, Error> {
        if wanted.accepts_eula {
            server::accept_eula(&self.store, &made.id).await?;
        }
        Ok(Done::Made(made.id, notes))
    }
}

async fn listed(store: &ServerStore, logs: &Path) -> Event {
    Event::Listed(read_all(store).await.map_err(|err| failed(&err, logs)))
}

pub(super) fn failed(err: &Error, logs: &Path) -> Failure {
    tracing::warn!(error = err as &dyn std::error::Error, "the servers");
    Failure::refused(err, &newest_log(logs))
}

/// Reads the job to its end, and cancels it when `stop` says so. Its warnings go to the log.
async fn follow_until<T>(
    job: JobHandle<T>,
    stop: &CancellationToken,
    show: impl FnMut(Progress),
) -> Result<T, Error> {
    let cancel = job.cancel.clone();
    let mut followed = pin!(follow(job, show, |_| {}));
    tokio::select! {
        ended = &mut followed => ended,
        () = stop.cancelled() => {
            cancel.cancel();
            followed.await
        }
    }
}

/// Tells the window about a server until it has ended.
async fn look_after(
    server: RunningServer,
    stop: &CancellationToken,
    messages: &UnboundedSender<Message>,
) {
    if stop.is_cancelled() {
        server.stop();
    }
    let _ = messages.send(Message::ServerRuns(server.clone()));
    let mut state = server.state();
    loop {
        let now = state.borrow_and_update().clone();
        let has_ended = matches!(now, State::Stopped(_));
        let event = Event::State(server.id().to_owned(), now);
        let _ = messages.send(Message::Servers(event));
        if has_ended || state.changed().await.is_err() {
            return;
        }
    }
}

async fn tell_of_lines(server: RunningServer, messages: UnboundedSender<Message>) {
    let mut seen = 0;
    loop {
        server.console().more_than(seen).await;
        seen = server.console().since(u64::MAX).1;
        if messages.send(Message::ServerPrints).is_err() {
            return;
        }
        tokio::time::sleep(LOOK).await;
    }
}

/// Core says that a port is taken in one sentence, which ends in the dev CLI's words.
async fn why_not(err: &Error, id: &str, store: &ServerStore, logs: &Path) -> NotStarted {
    if err.kind() == ErrorKind::Cancelled {
        return NotStarted::Cancelled;
    }
    if let Ok(Server { port, .. }) = store.get(id).await
        && err
            .sentence()
            .starts_with(&format!("Port {port} is already in use."))
    {
        let free = tokio::task::spawn_blocking(move || next_free_port(port)).await;
        if let Ok(Some(free)) = free {
            return NotStarted::PortTaken(port, free);
        }
    }
    NotStarted::Failed(failed(err, logs))
}

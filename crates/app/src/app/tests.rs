//! The window without a screen: Slint's CPU renderer draws into memory, and the versions come from a
//! server on this computer.
//!
//! `PRISM_RUST_SHOTS=<folder> cargo test -p prism-rust` also saves each picture there, to look at.

use std::fs::File;
use std::io::BufWriter;
use std::thread::sleep;
use std::time::Instant;

use i_slint_backend_testing::{AccessibleRole, ElementHandle, ElementQuery};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Key, Platform, WindowAdapter, WindowEvent, update_timers_and_animations};
use slint::{LogicalPosition, PhysicalSize, PlatformError, Rgb8Pixel};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::mpsc::unbounded_channel;
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::picker::{Answer, Picked};
use crate::screens::installations::tests::write as write_installations;

mod mods_page;

const DEV: bool = cfg!(feature = "dev-offline");
const VERSIONS: &str = include_str!("../../../core/tests/fixtures/version_manifest_v2.json");
/// Enough for a worker on a busy computer. No test waits it out.
const LONG: Duration = Duration::from_secs(60);

/// A screen in memory. Its clock moves only when a test moves it.
#[derive(Clone, Default)]
struct Memory {
    windows: Rc<RefCell<Vec<Rc<MinimalSoftwareWindow>>>>,
    size: Rc<Cell<PhysicalSize>>,
    clock: Rc<Cell<Duration>>,
}

impl Platform for Memory {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        window.set_size(self.size.get());
        self.windows.borrow_mut().push(window.clone());
        Ok(window)
    }

    fn duration_since_start(&self) -> Duration {
        self.clock.get()
    }
}

impl Memory {
    fn new(width: u32, height: u32) -> Self {
        let screen = Self::default();
        screen.size.set(PhysicalSize::new(width, height));
        slint::platform::set_platform(Box::new(screen.clone())).unwrap();
        screen
    }

    fn picture(&self, name: &str) -> Picture {
        self.clock.set(self.clock.get() + Duration::from_secs(1));
        update_timers_and_animations();
        let window = self.windows.borrow().last().cloned().unwrap();
        let size = window.size();
        let mut picture = Picture {
            width: size.width,
            height: size.height,
            pixels: vec![Rgb8Pixel::default(); (size.width * size.height) as usize],
        };
        window.request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut picture.pixels, size.width as usize);
        });
        update_timers_and_animations();
        if let Some(folder) = std::env::var_os("PRISM_RUST_SHOTS") {
            let build = if DEV { "dev" } else { "release" };
            picture.save(&PathBuf::from(folder).join(format!("{build}-{name}.png")));
        }
        picture
    }
}

struct Picture {
    width: u32,
    height: u32,
    pixels: Vec<Rgb8Pixel>,
}

impl Picture {
    fn at(&self, x: u32, y: u32) -> [u8; 3] {
        let pixel = self.pixels[(y * self.width + x) as usize];
        [pixel.r, pixel.g, pixel.b]
    }

    fn save(&self, file: &Path) {
        let file = BufWriter::new(File::create(file).unwrap());
        let mut encoder = png::Encoder::new(file, self.width, self.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let bytes: Vec<u8> = self.pixels.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&bytes).unwrap();
    }
}

struct Stub(Rc<RefCell<Picked>>);

impl ModPicker for Stub {
    fn ask(&self, _window: &slint::Window) -> Answer {
        Box::pin(std::future::ready(self.0.borrow().clone()))
    }
}

/// The app with a data folder of its own and a server that knows only the version list.
struct Desk {
    app: Rc<App>,
    screen: Memory,
    messages: UnboundedReceiver<Message>,
    server: MockServer,
    runtime: Runtime,
    /// What the file dialog answers. No dialog opens.
    answer: Rc<RefCell<Picked>>,
    /// Deleted with the test.
    _folder: tempfile::TempDir,
}

impl Desk {
    fn new() -> Self {
        Self::sized(1280, 720)
    }

    /// Opened, with two installations, the versions and the picture on it.
    fn ready() -> Self {
        Self::ready_with(1280, 720, &TWO)
    }

    fn ready_with(width: u32, height: u32, installations: &[(&str, &str, &str)]) -> Self {
        let mut desk = Self::sized(width, height);
        desk.serve_versions();
        write_installations(&desk.app.paths, installations);
        desk.open();
        desk
    }

    fn sized(width: u32, height: u32) -> Self {
        Self::on(Memory::new(width, height))
    }

    fn on(screen: Memory) -> Self {
        let runtime = Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let server = runtime.block_on(MockServer::start());
        let folder = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
        paths.ensure().unwrap();
        let settings = Settings::load(&paths).unwrap().settings;
        let (sender, messages) = unbounded_channel();
        let answer = Rc::new(RefCell::new(Picked::Nothing));
        let setup = Setup {
            endpoints: Endpoints::mock(&server.uri()).unwrap(),
            paths,
            settings,
            autoplay: None,
            picker: Box::new(Stub(answer.clone())),
        };
        Self {
            app: App::new(setup, runtime.handle().clone(), sender),
            screen,
            messages,
            server,
            runtime,
            answer,
            _folder: folder,
        }
    }

    fn serve_versions(&self) {
        let list = Mock::given(path(
            "/piston-meta.mojang.com/mc/game/version_manifest_v2.json",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_string(VERSIONS));
        self.runtime.block_on(list.mount(&self.server));
    }

    /// Opens the window and waits for what a start loads. Then the computer has 8 GB of memory.
    fn open(&mut self) {
        self.app.start().unwrap();
        let loads = [
            "hero",
            "versions",
            "installations",
            "memory",
            "memory for the settings",
        ];
        for _ in loads {
            self.receive();
        }
        let memory = installations::Event::Memory(8192);
        self.app.receive(Message::Installations(memory));
        let memory = settings::Event::Memory(8192);
        self.app.receive(Message::Settings(memory));
    }

    /// Gives the app what comes until it shows this.
    fn wait_until(&mut self, is_there: impl Fn(&App) -> bool) {
        while !is_there(&self.app) {
            self.receive();
        }
    }

    /// Gives the app what came so far: the clicks.
    fn catch_up(&mut self) {
        while let Ok(message) = self.messages.try_recv() {
            self.app.receive(message);
        }
    }

    /// Clicks and gives the app what that sent.
    fn do_click(&mut self, label: &str) {
        self.click(label);
        self.catch_up();
    }

    fn form<T>(&self, read: impl FnOnce(InstallationsView<'_>) -> T) -> T {
        let window = self.app.window.borrow();
        read(window.as_ref().unwrap().global::<InstallationsView>())
    }

    fn settings<T>(&self, read: impl FnOnce(SettingsView<'_>) -> T) -> T {
        let window = self.app.window.borrow();
        read(window.as_ref().unwrap().global::<SettingsView>())
    }

    fn saved_settings(&self) -> Settings {
        Settings::load(&self.app.paths).unwrap().settings
    }

    /// Waits for the next message, as the event loop does, and gives the app a copy of it.
    fn receive(&mut self) -> Message {
        let start = Instant::now();
        let message = loop {
            match self.messages.try_recv() {
                Ok(message) => break message,
                Err(_) => assert!(start.elapsed() < LONG, "no message came"),
            }
            sleep(Duration::from_millis(2));
        };
        self.app.receive(message.clone());
        message
    }

    fn receive_event(&mut self) -> Event {
        match self.receive() {
            Message::Play(event) => event,
            other => panic!("not from the Play screen: {other:?}"),
        }
    }

    fn receive_until(&mut self, is_last: impl Fn(&Event) -> bool) {
        while !matches!(self.receive(), Message::Play(event) if is_last(&event)) {}
    }

    fn view<T>(&self, read: impl FnOnce(PlayView<'_>) -> T) -> T {
        let window = self.app.window.borrow();
        read(window.as_ref().unwrap().global::<PlayView>())
    }

    /// The control a person would find by this name.
    fn control(&self, label: &str) -> ElementHandle {
        let window = self.app.window.borrow();
        let window = window.as_ref().unwrap();
        let mut found = ElementHandle::find_by_accessible_label(window, label);
        let control = found.next();
        control.unwrap_or_else(|| panic!("nothing is called {label:?}"))
    }

    /// Of controls with the same name, the one drawn last: a question's, over the page.
    fn last_control(&self, label: &str) -> ElementHandle {
        let window = self.app.window.borrow();
        let found = ElementHandle::find_by_accessible_label(window.as_ref().unwrap(), label);
        found.last().unwrap()
    }

    fn control_of(&self, label: &str, role: AccessibleRole) -> ElementHandle {
        let window = self.app.window.borrow();
        let mut found = ElementHandle::find_by_accessible_label(window.as_ref().unwrap(), label);
        found
            .find(|control| control.accessible_role() == Some(role))
            .unwrap()
    }

    /// The rows the open picker has made, each with whether it is the chosen one.
    fn rows(&self) -> Vec<(SharedString, bool)> {
        let window = self.app.window.borrow();
        let rows = ElementQuery::from_root(window.as_ref().unwrap())
            .match_descendants()
            .match_accessible_role(AccessibleRole::ListItem)
            .find_all();
        let mut made: Vec<(SharedString, bool)> = Vec::new();
        for row in rows {
            // The search goes through an open list once for each element around it.
            let name = row.accessible_label().unwrap();
            if !made.iter().any(|(seen, _)| *seen == name) {
                made.push((name, row.accessible_item_selected() == Some(true)));
            }
        }
        made
    }

    fn click_play(&self) {
        self.click_on(&self.control_of("Play", AccessibleRole::Button));
    }

    fn click(&self, label: &str) {
        self.click_on(&self.control(label));
    }

    fn click_on(&self, control: &ElementHandle) {
        let corner = control.absolute_position();
        let size = control.size();
        let position = LogicalPosition::new(
            corner.x + size.width.min(40.0) / 2.0,
            corner.y + size.height / 2.0,
        );
        let button = slint::platform::PointerEventButton::Left;
        let window = self.screen.windows.borrow().last().cloned().unwrap();
        for event in [
            WindowEvent::PointerMoved { position },
            WindowEvent::PointerPressed { position, button },
            WindowEvent::PointerReleased { position, button },
        ] {
            window.dispatch_event(event);
        }
    }

    fn press(&self, key: impl Into<SharedString>) {
        let text = key.into();
        let window = self.screen.windows.borrow().last().cloned().unwrap();
        window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        window.dispatch_event(WindowEvent::KeyReleased { text });
    }
}

const GREEN: [u8; 3] = [0x23, 0x79, 0x4a];
const RED: [u8; 3] = [0xb2, 0x3b, 0x3b];
/// By name, as they are listed.
const TWO: [(&str, &str, &str); 2] = [
    ("00000001", "Old world", "1.20.1"),
    ("00000002", "Survival", "26.4.1"),
];

#[test]
fn the_sidebar_and_play_are_there() {
    let desk = Desk::ready();
    for page in [
        "Play",
        "Installations",
        "Mods",
        "Servers",
        "Accounts",
        "Settings",
    ] {
        assert!(desk.control(page).is_valid());
    }
    let window = desk.app.window.borrow();
    let plays = ElementHandle::find_by_accessible_label(window.as_ref().unwrap(), "Play");
    let roles: Vec<_> = plays.map(|play| play.accessible_role().unwrap()).collect();
    assert_eq!(roles, [AccessibleRole::Tab, AccessibleRole::Button]);
}

#[test]
fn a_first_start_makes_an_installation_of_the_latest_release() {
    let mut desk = Desk::new();
    desk.serve_versions();
    desk.app.start().unwrap();
    assert_eq!(desk.view(|view| view.get_picker_text()), "Loading...");
    desk.screen.picture("loading");
    desk.wait_until(|app| app.screen.borrow().can_play());
    assert_eq!(desk.view(|view| view.get_picker_text()), "Minecraft 26.4.1");
    assert_eq!(desk.view(|view| view.get_chosen()), 0);
    assert!(desk.view(|view| view.get_can_play()));

    let is_saved = Message::Settings(settings::Event::Saved(Ok(())));
    while format!("{:?}", desk.receive()) != format!("{is_saved:?}") {}
    let selected = desk.saved_settings().selected_installation.unwrap();
    let store = InstallationStore::new(&desk.app.paths);
    let made = desk.runtime.block_on(store.get(&selected)).unwrap();
    assert_eq!(
        (&*made.name, made.minecraft()),
        ("Minecraft 26.4.1", "26.4.1")
    );
    assert_eq!(made.memory_mb, None);
}

/// With an event loop of its own: a worker's message wakes it, and closing the window ends it.
#[test]
fn the_event_loop_reads_the_workers_and_ends_when_the_window_closes() {
    i_slint_backend_testing::init_integration_test_with_system_time();
    let desk = Desk::on(Memory::default());
    desk.serve_versions();
    desk.app.start().unwrap();
    let Desk { app, messages, .. } = desk;
    let (reader, watched) = (app.clone(), app.clone());
    slint::spawn_local(listen(reader, messages)).unwrap();
    let look = Timer::default();
    look.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(5),
        move || {
            if watched.screen.borrow().can_play() {
                let window = watched.window.borrow();
                let window = window.as_ref().unwrap().window();
                window.dispatch_event(WindowEvent::CloseRequested);
            }
        },
    );
    Timer::single_shot(LONG, || panic!("the event loop never ended"));
    slint::run_event_loop_until_quit().unwrap();
    assert_eq!(app.screen.borrow().version(), "26.4.1");
}

#[test]
fn the_play_screen_is_drawn() {
    let desk = Desk::ready();
    let picture = desk.screen.picture("play");
    assert_eq!(picture.at(4, 300), [0x1b, 0x1f, 0x26], "the sidebar");
    assert_eq!(picture.at(200, 90), GREEN, "the chosen page");
    assert_eq!(picture.at(1030, 660), GREEN, "the Play button");
    let sky = picture.at(700, 20);
    assert!(sky[2] > sky[0] && sky[2] > 0x30, "the evening sky: {sky:?}");
}

/// Mojang's real list has hundreds of versions. The list that opens makes a screenful.
#[test]
fn the_picker_makes_only_the_rows_on_screen() {
    let mut desk = Desk::ready();
    desk.click("Installations");
    desk.do_click("New installation");
    desk.do_click("Show snapshots");
    assert!(desk.form(|form| form.get_versions().row_count()) > 500);
    let pick = installations::Event::PickVersion("1.16.5".to_owned());
    desk.app.receive(Message::Installations(pick));

    let without_list = desk.rows();
    desk.click("Version");
    let picture = desk.screen.picture("picker");
    let rows = desk.rows();
    assert!(
        (8..=12).contains(&rows.len()),
        "{rows:?} beside {without_list:?}"
    );
    let chosen = rows.iter().position(|(_, chosen)| *chosen);
    assert_eq!(rows[chosen.unwrap()].0, "1.16.5");
    // The chosen row is the fourth of eight, in the list under the picker.
    let list_top = desk.control("Version").absolute_position().y as u32 + 38 + 6;
    assert_eq!(picture.at(256, list_top + 4 + 3 * 34 + 5), GREEN);
}

#[test]
fn the_picker_works_from_the_keyboard() {
    let names: Vec<String> = (1..=12)
        .map(|number| format!("World {number:02}"))
        .collect();
    let many: Vec<_> = names
        .iter()
        .map(|name| (&**name, &**name, "26.4.1"))
        .collect();
    let mut desk = Desk::ready_with(1280, 720, &many);

    // Six pages, then the picker.
    for _ in 0..7 {
        desk.press(Key::Tab);
    }
    desk.screen.picture("focus");
    desk.press(Key::DownArrow);
    desk.press(Key::DownArrow);
    desk.press(Key::DownArrow);
    desk.press(Key::Return);
    assert_eq!(desk.receive_event(), Event::Choose("World 03".to_owned()));
    assert_eq!(desk.view(|view| view.get_picker_text()), "World 03");
    // The pick is on its way to the disk.
    assert!(matches!(
        desk.receive(),
        Message::Settings(settings::Event::Saved(Ok(())))
    ));
    let selected = desk.saved_settings().selected_installation;
    assert_eq!(selected.as_deref(), Some("World 03"));

    desk.press(" ");
    desk.press(Key::End);
    desk.screen.picture("picker-end");
    assert_eq!(desk.rows().last().unwrap().0, "World 12");
    desk.press(Key::Escape);
    assert_eq!(desk.rows(), []);
    assert!(desk.messages.is_empty());
}

#[test]
fn every_page_to_come_says_so() {
    let desk = Desk::ready();
    for (page, note) in PAGES.iter().filter(|(_, note)| !note.is_empty()) {
        desk.click(page);
        let picture = desk.screen.picture(&page.to_lowercase());
        assert_eq!(picture.at(1030, 660), [0x14, 0x17, 0x1c], "{page}: no Play");
        assert!(desk.control(note).is_valid());
    }
}

#[test]
fn a_first_start_without_the_versions_is_tried_again_by_retry() {
    let mut desk = Desk::new();
    desk.open();
    let words = desk.view(|view| view.get_problem());
    let start = "No installations yet.\nCouldn't load the list of versions.\n";
    assert!(words.starts_with(start), "{words}");
    assert_eq!(desk.view(|view| view.get_picker_text()), "No installations");
    desk.screen.picture("no-list");
    desk.click("Details");
    desk.screen.picture("no-list-details");
    let details = desk.view(|view| view.get_details());
    assert!(details.contains("404"), "{details}");
    assert!(details.contains("\nLog: "), "{details}");

    // By hand, on the other page, there is nothing to pick from either.
    desk.do_click("New installation");
    assert!(desk.form(|form| form.get_form_open() && !form.get_can_save()));
    desk.screen.picture("form-no-list");
    desk.do_click("Cancel");
    desk.click("Play");

    desk.serve_versions();
    desk.click("Retry");
    desk.wait_until(|app| app.screen.borrow().can_play());
    assert_eq!(desk.view(|view| view.get_problem()), "");
    assert_eq!(desk.view(|view| view.get_picker_text()), "Minecraft 26.4.1");
}

/// From the page's button to the file, and the new one is picked on Play.
#[test]
fn an_installation_is_made_with_clicks_and_keys() {
    let mut desk = Desk::ready();
    desk.click("Installations");
    let picture = desk.screen.picture("installations");
    assert_eq!(picture.at(4, 300), [0x1b, 0x1f, 0x26]);
    desk.do_click("New installation");
    assert_eq!(desk.form(|form| form.get_name()), "26.4.1");
    desk.click("Name");
    desk.press(Key::End);
    for letter in ["w", "o", "r", "l", "d"] {
        desk.press(letter);
    }
    desk.catch_up();
    assert_eq!(desk.form(|form| form.get_name()), "26.4.1world");

    desk.click("Memory");
    for _ in 0..7 {
        desk.press(Key::DownArrow);
    }
    desk.screen.picture("form-memory");
    desk.press(Key::Return);
    desk.catch_up();
    assert_eq!(desk.form(|form| form.get_memory_text()), "7 GB");
    assert_eq!(
        desk.form(|form| form.get_memory_warning()),
        messages::LITTLE_LEFT
    );
    desk.screen.picture("form-new");

    desk.click("Save");
    desk.wait_until(|app| app.installations.borrow().rows().len() == 3);
    desk.wait_until(|app| app.installations.borrow().form().is_none());
    let store = InstallationStore::new(&desk.app.paths);
    let entries = desk.runtime.block_on(store.list()).unwrap();
    let Entry::Ready(made) = &entries[0] else {
        panic!("{entries:?}");
    };
    assert_eq!((&*made.name, made.minecraft()), ("26.4.1world", "26.4.1"));
    assert_eq!(made.memory_mb, Some(7168));
    assert_eq!(desk.view(|view| view.get_picker_text()), "26.4.1world");
}

#[test]
fn an_installation_is_edited_with_a_warning_for_an_older_version() {
    let mut desk = Desk::ready();
    desk.click("Installations");
    desk.do_click("Edit");
    assert_eq!(desk.form(|form| form.get_name()), "Old world");
    assert_eq!(desk.form(|form| form.get_memory_text()), "3 GB");
    let pick = installations::Event::PickVersion("1.16.5".to_owned());
    desk.app.receive(Message::Installations(pick));
    desk.click("Name");
    desk.press(Key::End);
    for _ in 0.."Old world".len() {
        desk.press(Key::Backspace);
    }
    desk.catch_up();
    desk.do_click("Save");
    desk.screen.picture("form-edit");
    assert_eq!(desk.form(|form| form.get_name_problem()), messages::NO_NAME);
    assert_eq!(
        desk.form(|form| form.get_version_warning()),
        messages::OLDER_VERSION
    );

    desk.press("X");
    desk.catch_up();
    desk.click("Save");
    desk.wait_until(|app| app.installations.borrow().form().is_none());
    let store = InstallationStore::new(&desk.app.paths);
    let saved = desk.runtime.block_on(store.get("00000001")).unwrap();
    assert_eq!((&*saved.name, saved.minecraft()), ("X", "1.16.5"));
    assert_eq!(saved.memory_mb, Some(3072));
}

#[test]
fn a_delete_is_asked_and_keep_has_the_keyboard() {
    let mut desk = Desk::ready();
    let world = desk.app.store.game_folder("00000001").join("saves");
    std::fs::create_dir_all(&world).unwrap();
    desk.click("Installations");
    for key in [Key::Return, Key::Escape] {
        desk.do_click("Delete");
        let picture = desk.screen.picture("question");
        let delete = desk.last_control("Delete").absolute_position();
        assert_eq!(picture.at(delete.x as u32 + 8, delete.y as u32 + 8), RED);
        desk.press(key);
        desk.catch_up();
        assert_eq!(desk.form(|form| form.get_question()), "");
        assert!(world.exists());
    }

    desk.do_click("Delete");
    let delete = desk.last_control("Delete");
    desk.click_on(&delete);
    desk.catch_up();
    desk.wait_until(|app| app.installations.borrow().can_change());
    assert!(!desk.app.store.folder("00000001").exists());
    assert_eq!(desk.form(|form| form.get_rows().row_count()), 1);
    assert_eq!(desk.view(|view| view.get_picker_text()), "Survival");
}

#[test]
fn what_cant_be_played_can_be_opened_or_deleted() {
    let desk = Desk::ready_with(960, 600, &[TWO[0], ("0000000d", "", "")]);
    let newer = desk.app.store.folder("0000000e").join("installation.toml");
    std::fs::create_dir(newer.parent().unwrap()).unwrap();
    std::fs::write(newer, "format_version = 2").unwrap();
    let mut desk = desk;
    desk.app.load();
    desk.wait_until(|app| app.installations.borrow().rows().len() == 3);
    desk.click("Installations");
    desk.screen.picture("installations-small");
    let labels = |label| {
        let window = desk.app.window.borrow();
        let found = ElementHandle::find_by_accessible_label(window.as_ref().unwrap(), label);
        found
            .filter(|one| one.accessible_role() == Some(AccessibleRole::Button))
            .count()
    };
    assert_eq!(
        ["Play", "Edit", "Open folder", "Delete"].map(labels),
        [1, 1, 3, 3]
    );
}

#[test]
fn the_last_installation_gone_leaves_the_way_to_a_new_one() {
    let mut desk = Desk::ready_with(1280, 720, &TWO[..1]);
    desk.click("Installations");
    desk.do_click("Delete");
    let delete = desk.last_control("Delete");
    desk.click_on(&delete);
    desk.catch_up();
    desk.wait_until(|app| app.installations.borrow().can_change());
    desk.screen.picture("installations-none");
    let place = desk.form(|form| form.get_in_their_place());
    assert_eq!(place, "No installations yet.");

    desk.click("Play");
    desk.screen.picture("play-none");
    assert_eq!(
        desk.view(|view| view.get_problem()),
        "No installations yet."
    );
    assert!(!desk.view(|view| view.get_can_play()));
    desk.do_click("New installation");
    assert_eq!(desk.form(|form| form.get_form_title()), "New installation");
    assert!(desk.control("Memory").is_valid(), "on the other page");
}

#[test]
fn a_setting_is_saved_as_soon_as_it_is_picked() {
    let mut desk = Desk::ready();
    desk.click("Settings");
    desk.screen.picture("settings");
    desk.click("Default memory");
    desk.screen.picture("settings-memory");
    for _ in 0..7 {
        desk.press(Key::DownArrow);
    }
    desk.press(Key::Return);
    desk.click("Downloads at the same time");
    desk.press(Key::End);
    desk.press(Key::Return);
    let mut saves = 0;
    while saves < 2 {
        let message = desk.receive();
        saves += usize::from(matches!(
            message,
            Message::Settings(settings::Event::Saved(Ok(())))
        ));
    }
    let picture = desk.screen.picture("settings-warning");
    assert_eq!(picture.at(200, 90 + 5 * 44), GREEN, "the chosen page");
    let saved = desk.saved_settings();
    assert_eq!(
        (saved.default_memory_mb, saved.concurrent_downloads),
        (Some(7168), 16)
    );
    assert_eq!(
        desk.settings(|view| view.get_memory_warning()),
        messages::LITTLE_LEFT
    );
    assert_eq!(desk.settings(|view| view.get_downloads_text()), "16");

    // Read here, not by the app, which would open the browser and the file manager.
    desk.click("Prism Launcher's website");
    let address = "https://prismlauncher.org".to_owned();
    let asked = desk.messages.try_recv().unwrap();
    assert!(matches!(asked, Message::OpenLink(link) if link == address));
    assert!(desk.control(&messages::version_line()).is_valid());
    desk.click("Open the data folder");
    assert!(matches!(
        desk.messages.try_recv().unwrap(),
        Message::OpenDataFolder
    ));
}

#[test]
fn settings_of_a_newer_version_say_that_they_arent_saved() {
    let mut desk = Desk::new();
    desk.serve_versions();
    std::fs::write(desk.app.paths.settings_file(), "format_version = 2").unwrap();
    write_installations(&desk.app.paths, &TWO);
    let newer = Settings::load(&desk.app.paths).unwrap().settings;
    desk.app.settings.replace(SettingsScreen::new(newer));
    desk.open();
    desk.click("Settings");
    let pick = settings::Event::PickDownloads("3".to_owned());
    desk.app.receive(Message::Settings(pick));
    desk.wait_until(|app| app.settings.borrow().problem().is_some());
    desk.screen.picture("settings-newer");
    assert_eq!(
        desk.settings(|view| view.get_problem()),
        "settings.toml was saved by a newer Prism Rust; changes won't be saved."
    );
}

const FABRIC_LIST: &str =
    include_str!("../../../core/tests/fixtures/loader/fabric/versions-26.4.1.json");
const QUILT_LIST: &str =
    include_str!("../../../core/tests/fixtures/loader/quilt/versions-26.4.1.json");

impl Desk {
    /// What the two loaders' servers say about a version of the game.
    fn serve_loaders(&self, game: &str, fabric: (u16, &str), quilt: (u16, &str)) {
        for (server, (status, body)) in [
            ("meta.fabricmc.net/v2", fabric),
            ("meta.quiltmc.org/v3", quilt),
        ] {
            let list = Mock::given(path(format!("/{server}/versions/loader/{game}")))
                .respond_with(ResponseTemplate::new(status).set_body_string(body));
            self.runtime.block_on(list.mount(&self.server));
        }
    }

    fn wait_for_loaders(&mut self) {
        let is_loading = |app: &App| {
            let screen = app.installations.borrow();
            let form = screen.form().unwrap();
            let loads = form
                .loaders()
                .iter()
                .any(|row| row.note == messages::LOADING);
            loads || form.loader_version_text() == messages::LOADING_VERSIONS
        };
        self.wait_until(|app| !is_loading(app));
    }
}

#[test]
fn an_installation_is_made_with_a_loader() {
    let mut desk = Desk::ready();
    desk.serve_loaders("26.4.1", (200, FABRIC_LIST), (200, QUILT_LIST));
    desk.click("Installations");
    desk.do_click("New installation");
    desk.do_click("Loader");
    desk.screen.picture("form-loaders-loading");
    let rows = [
        ("None".into(), true),
        ("Fabric".into(), false),
        ("Quilt".into(), false),
    ];
    assert_eq!(desk.rows(), rows);
    desk.wait_for_loaders();
    desk.screen.picture("form-loaders");
    // The answer came into the open list, and the keyboard is still in it.
    desk.press(Key::DownArrow);
    desk.press(Key::Return);
    desk.catch_up();
    assert_eq!(desk.form(|form| form.get_loader_text()), "Fabric");
    assert_eq!(desk.form(|form| form.get_loader_version_text()), "0.20.1");
    desk.screen.picture("form-fabric");

    desk.do_click("Loader version");
    desk.screen.picture("form-fabric-versions");
    let rows = desk.rows();
    assert_eq!(rows[0], ("0.20.1".into(), true));
    assert_eq!(rows[1], ("0.20.0".into(), false));
    desk.press(Key::DownArrow);
    desk.press(Key::Return);
    desk.catch_up();
    assert_eq!(desk.form(|form| form.get_loader_version_text()), "0.20.0");

    desk.click("Save");
    desk.wait_until(|app| app.installations.borrow().rows().len() == 3);
    desk.wait_until(|app| app.installations.borrow().form().is_none());
    desk.screen.picture("installations-fabric");
    let store = InstallationStore::new(&desk.app.paths);
    let entries = desk.runtime.block_on(store.list()).unwrap();
    let Entry::Ready(made) = &entries[0] else {
        panic!("{entries:?}");
    };
    assert_eq!(
        (made.minecraft(), made.loader()),
        ("26.4.1", Some((LoaderKind::Fabric, "0.20.0")))
    );
    desk.click("Play");
    assert_eq!(
        desk.view(|view| view.get_version()),
        "26.4.1, Fabric 0.20.0"
    );
    desk.click("Installation");
    desk.screen.picture("play-fabric");
}

#[test]
fn a_loader_without_a_version_for_the_game_cant_be_picked() {
    let mut desk = Desk::ready();
    let quilt = r#"{"code": "not_found"}"#;
    desk.serve_loaders("1.12.2", (400, "[]"), (404, quilt));
    desk.click("Installations");
    desk.do_click("New installation");
    let old = installations::Event::PickVersion("1.12.2".to_owned());
    desk.app.receive(Message::Installations(old));
    desk.do_click("Loader");
    desk.wait_for_loaders();
    desk.screen.picture("form-no-loaders");
    desk.press(Key::DownArrow);
    desk.press(Key::Return);
    let row = desk.control_of("Quilt", AccessibleRole::ListItem);
    row.invoke_accessible_default_action();
    desk.catch_up();
    assert_eq!(desk.form(|form| form.get_loader_text()), "None");
    assert_eq!(row.accessible_enabled(), Some(false));
    assert_eq!(
        row.accessible_description().unwrap(),
        "not for this version"
    );
}

#[test]
fn a_loaders_server_out_of_reach_is_told_in_the_form() {
    let fabric = [("00000001", "Mods", "26.4.1 with Fabric 0.16.10")];
    let mut desk = Desk::ready_with(1280, 720, &fabric);
    desk.click("Installations");
    desk.screen.picture("installations-with-loader");
    desk.do_click("Edit");
    let is_there = |app: &App| {
        let screen = app.installations.borrow();
        screen.form().unwrap().can_retry_loader()
    };
    desk.wait_until(is_there);
    desk.screen.picture("form-loader-unreachable");
    let problem = desk.form(|form| form.get_loader_problem());
    assert!(
        problem.starts_with("Can't reach Fabric's server"),
        "{problem}"
    );
    assert_eq!(desk.form(|form| form.get_loader_version_text()), "0.16.10");
    assert!(desk.form(|form| form.get_can_save()));

    desk.serve_loaders("26.4.1", (200, FABRIC_LIST), (200, QUILT_LIST));
    desk.do_click("Retry");
    desk.wait_until(|app| {
        !app.installations
            .borrow()
            .form()
            .unwrap()
            .loader_versions()
            .is_empty()
    });
    assert_eq!(desk.form(|form| form.get_loader_problem()), "");
    assert_eq!(desk.form(|form| form.get_loader_version_text()), "0.16.10");
}

#[test]
fn the_form_with_a_loader_fits_the_smallest_window() {
    let fabric = [("00000001", "Mods", "26.4.1 with Fabric 0.16.10")];
    let mut desk = Desk::ready_with(960, 600, &fabric);
    desk.serve_loaders("1.12.2", (400, "[]"), (400, "[]"));
    desk.serve_loaders("26.4.1", (200, FABRIC_LIST), (200, QUILT_LIST));
    desk.click("Installations");
    desk.do_click("Edit");
    desk.wait_until(|app| {
        !app.installations
            .borrow()
            .form()
            .unwrap()
            .loader_versions()
            .is_empty()
    });
    desk.do_click("Loader version");
    desk.screen.picture("form-small-loader-versions");
    desk.press(Key::Escape);
    for event in [
        installations::Event::PickVersion("1.12.2".to_owned()),
        installations::Event::PickMemory("7168".to_owned()),
    ] {
        desk.app.receive(Message::Installations(event));
    }
    let has_none = |app: &App| {
        let screen = app.installations.borrow();
        !screen.form().unwrap().loader_problem().is_empty()
    };
    desk.wait_until(has_none);
    desk.screen.picture("form-small-no-loader");
    let save = desk.control("Save");
    assert!(save.absolute_position().y + save.size().height <= 600.0);
}

/// Every warning at once: Save is under the window's edge, and the wheel brings it back.
#[test]
fn a_form_taller_than_the_window_scrolls() {
    let fabric = [("00000001", "Mods", "26.4.1 with Fabric 0.16.10")];
    let mut desk = Desk::ready_with(960, 600, &fabric);
    desk.click("Installations");
    desk.do_click("Edit");
    for event in [
        installations::Event::PickVersion("1.16.5".to_owned()),
        installations::Event::PickMemory("7168".to_owned()),
    ] {
        desk.app.receive(Message::Installations(event));
    }
    let is_there = |app: &App| {
        let screen = app.installations.borrow();
        screen.form().unwrap().can_retry_loader()
    };
    desk.wait_until(is_there);
    desk.screen.picture("form-small-tall");
    // A control that is scrolled out of sight isn't found.
    let has_save = |desk: &Desk| {
        let window = desk.app.window.borrow();
        let window = window.as_ref().unwrap();
        ElementHandle::find_by_accessible_label(window, "Save").count() > 0
    };
    assert!(!has_save(&desk));
    let window = desk.screen.windows.borrow().last().cloned().unwrap();
    window.dispatch_event(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(700.0, 300.0),
        delta_x: 0.0,
        delta_y: -400.0,
    });
    desk.screen.picture("form-small-scrolled");
    let save = desk.control("Save");
    assert!(save.absolute_position().y + save.size().height <= 600.0);
}

#[test]
fn the_form_fits_the_smallest_window() {
    let mut desk = Desk::ready_with(960, 600, &TWO);
    desk.click("Installations");
    desk.do_click("Edit");
    for event in [
        installations::Event::PickVersion("1.16.5".to_owned()),
        installations::Event::PickMemory("7168".to_owned()),
    ] {
        desk.app.receive(Message::Installations(event));
    }
    desk.screen.picture("form-small");
    let save = desk.control("Save");
    assert!(save.absolute_position().y + save.size().height <= 600.0);
}

#[test]
fn the_smallest_window_holds_everything() {
    let desk = Desk::ready_with(960, 600, &TWO);
    desk.screen.picture("small");
    let play = desk.control_of("Play", AccessibleRole::Button);
    let right = play.absolute_position().x + play.size().width;
    assert_eq!((right, play.size().width), (960.0 - 24.0, 240.0));
    let mut left_of_play = vec![desk.control("Installation")];
    if DEV {
        left_of_play.push(desk.control("Player name"));
    }
    let mut end = 220.0 + 24.0;
    for control in left_of_play {
        assert!(control.absolute_position().x >= end);
        end = control.absolute_position().x + control.size().width + 20.0;
    }
    assert!(end <= play.absolute_position().x);
}

#[test]
fn a_second_copy_gets_a_small_window() {
    let screen = Memory::new(480, 220);
    let text = format!(
        "{}\n\n{}",
        ErrorKind::AlreadyRunning.sentence(),
        messages::SECOND_COPY
    );
    let window = notice(&text, "").unwrap();
    window.show().unwrap();
    let picture = screen.picture("second-copy");
    let ok = ElementHandle::find_by_accessible_label(&window, "OK").next();
    let ok = ok.unwrap();
    let corner = ok.absolute_position();
    let (x, y) = (corner.x as u32 + 8, corner.y as u32 + 8);
    assert_eq!(picture.at(x, y), GREEN);
    assert!(corner.y + ok.size().height <= 220.0);
}

#[cfg(not(feature = "dev-offline"))]
#[test]
fn without_an_account_play_says_to_sign_in() {
    let mut desk = Desk::ready();
    desk.click_play();
    desk.receive_until(|event| *event == Event::Play);
    desk.screen.picture("sign-in");
    assert_eq!(desk.view(|view| view.get_problem()), messages::SIGN_IN);
    assert_eq!(desk.view(|view| view.get_details()), "");
    assert_eq!(desk.view(|view| view.get_account()), "Not signed in");
    assert!(!desk.view(|view| view.get_working()));
}

#[cfg(feature = "dev-offline")]
mod dev_offline {
    use prism_rust_core::launch::GameExit;
    use prism_rust_core::launch::crash::{Reason, Verdict};
    use prism_rust_core::task::{Progress, Stage, spawn_job};

    use super::*;

    /// The server knows no version's own file, so a start ends in an error.
    #[test]
    fn play_remembers_the_choice_and_shows_why_it_failed() {
        let mut desk = Desk::ready();
        desk.app
            .receive(Message::Play(Event::Choose("00000002".to_owned())));
        desk.app
            .receive(Message::Play(Event::Rename("Alex_01".to_owned())));
        desk.click_play();
        desk.receive_until(|event| *event == Event::Play);
        assert!(desk.view(|view| view.get_working() && !view.get_can_play()));
        desk.receive_until(|event| matches!(event, Event::Failed(_)));
        assert!(!desk.view(|view| view.get_working()));
        assert_ne!(desk.view(|view| view.get_problem()), "");
        let details = desk.view(|view| view.get_details());
        assert!(details.contains("404"), "{details}");
        desk.screen.picture("failed");

        let paths = desk.app.paths.clone();
        // This waits for the workers.
        drop(desk.runtime);
        let settings = Settings::load(&paths).unwrap().settings;
        let selected = settings.selected_installation;
        assert_eq!(selected.as_deref(), Some("00000002"));
        assert_eq!(settings.offline_name, "Alex_01");
    }

    #[test]
    fn a_running_job_is_drawn() {
        let desk = Desk::ready();
        desk.app.screen.borrow_mut().handle(Event::Play);
        desk.app.receive(Message::Play(Event::Progress(Progress {
            stage: Stage::DownloadingGame,
            files_done: 1234,
            files_total: 3912,
            bytes_done: 400,
            bytes_total: 1000,
        })));
        let picture = desk.screen.picture("working");
        let status = "Downloading the game: 1,234 / 3,912 files";
        assert_eq!(desk.view(|view| view.get_status()), status);
        let cancel = desk.control("Cancel");
        assert_eq!(cancel.accessible_enabled(), Some(true));
        // The bar, 24 px from both sides, ends 20 px before Cancel and is 40% full.
        let status = desk.control(status);
        let y = (status.absolute_position().y + status.size().height) as u32 + 14;
        let (left, right) = (244, cancel.absolute_position().x as u32 - 20);
        let part = |tenths| left + (right - left) * tenths / 10;
        assert_eq!(picture.at(part(3), y), [0x7f, 0xd0, 0xa2]);
        assert_eq!(picture.at(part(5), y), [0x2c, 0x32, 0x3c]);
    }

    #[test]
    fn a_job_that_panics_leaves_the_window_up() {
        let mut desk = Desk::ready();
        desk.app.screen.borrow_mut().handle(Event::Play);
        let logs = desk.app.paths.logs();
        crate::panics::write_reports(logs.clone());
        let job = spawn_job(desk.runtime.handle(), |_| async { panic!("a bug of ours") });
        desk.runtime
            .spawn(watch_game(job, logs.clone(), desk.app.messages.clone()));
        desk.receive_until(|event| matches!(event, Event::Failed(_)));
        desk.screen.picture("panic");
        assert_eq!(
            desk.view(|view| view.get_problem()),
            "Prism Rust hit a bug and stopped that task.\nA report was saved in the logs folder."
        );
        assert!(desk.view(|view| view.get_can_play()));

        let files = std::fs::read_dir(&logs).unwrap().flatten();
        let reports: Vec<_> = files
            .map(|file| file.path())
            .filter(|file| {
                let name = file.file_name().unwrap().to_str().unwrap();
                name.starts_with("panic-") && name.ends_with("Z.txt") && !name.contains(':')
            })
            .map(|file| std::fs::read_to_string(file).unwrap())
            .filter(|text| text.contains("a bug of ours"))
            .collect();
        assert_eq!(reports.len(), 1);
        assert!(reports[0].starts_with("Prism Rust 0.1.0 (dev build) on "));
    }

    #[test]
    fn the_window_is_dropped_while_the_game_runs_and_a_new_one_opens() {
        let mut desk = Desk::ready();
        desk.click("Installations");
        desk.do_click("Edit");
        desk.app.screen.borrow_mut().handle(Event::Play);
        desk.app.receive(Message::Play(Event::Started));
        assert!(desk.app.window.borrow().is_none());
        // Dropped, not hidden: the test holds the only one left.
        let first = desk.screen.windows.borrow()[0].clone();
        assert_eq!(Rc::strong_count(&first), 2);

        desk.app.receive(Message::Play(Event::Exited(Verdict {
            reason: Reason::Normal,
            exit: GameExit::Code(0),
            crash_file: None,
            output_file: PathBuf::from("logs/launcher-output.log"),
        })));
        assert_eq!(desk.screen.windows.borrow().len(), 2);
        while !matches!(desk.receive(), Message::Hero(_)) {}
        desk.screen.picture("exited");
        let status = desk.view(|view| view.get_status());
        assert_eq!(status, "The game closed normally.");
        assert_eq!(desk.view(|view| view.get_crash_heading()), "");
        // On the Play screen, with everything as it was.
        assert!(desk.control_of("Play", AccessibleRole::Button).is_valid());
        assert_eq!(desk.view(|view| view.get_picker_text()), "Old world");
        assert_eq!(desk.view(|view| view.get_player()), "Player");
        assert!(desk.view(|view| view.get_can_play()));
        assert_eq!(desk.form(|form| form.get_name()), "Old world");
    }

    #[test]
    fn a_crash_is_told_when_the_window_comes_back() {
        crash_and_come_back(1280, 720, "crash");
    }

    #[test]
    fn a_crash_is_told_in_the_smallest_window() {
        crash_and_come_back(960, 600, "crash-small");
    }

    /// Neither file is there, so nothing is opened, and the panel says where they should be.
    fn crash_and_come_back(width: u32, height: u32, name: &str) {
        let mut desk = Desk::ready_with(width, height, &TWO);
        desk.app.screen.borrow_mut().handle(Event::Play);
        desk.app.receive(Message::Play(Event::Started));
        let folder = desk.app.store.game_folder("00000001");
        desk.app.receive(Message::Play(Event::Exited(Verdict {
            reason: Reason::OutOfMemory,
            exit: GameExit::Code(1),
            crash_file: Some(folder.join("crash-reports/crash-client.txt")),
            output_file: folder.join("logs/launcher-output.log"),
        })));
        while !matches!(desk.receive(), Message::Hero(_)) {}
        desk.screen.picture(name);
        assert!(desk.control("The game ran out of memory.").is_valid());
        assert!(desk.view(|view| view.get_can_play()));

        for (button, file) in [
            ("Open game output", "launcher-output.log"),
            ("Open crash report", "crash-client.txt"),
        ] {
            desk.click(button);
            desk.receive_until(|event| matches!(event, Event::NotOpened(_)));
            let shown = desk.view(|view| view.get_not_opened_file());
            assert!(shown.ends_with(file), "{shown}");
        }
        desk.screen.picture(&format!("{name}-not-opened"));

        desk.do_click("Dismiss");
        assert_eq!(desk.view(|view| view.get_crash_heading()), "");
        desk.screen.picture(&format!("{name}-dismissed"));
    }

    #[test]
    fn a_name_typed_is_the_name_played_under() {
        let mut desk = Desk::ready();
        desk.click("Player name");
        desk.press(Key::End);
        desk.press("s");
        assert_eq!(desk.receive_event(), Event::Rename("Players".to_owned()));
        assert_eq!(desk.view(|view| view.get_player()), "Players");
        assert_eq!(desk.app.screen.borrow().name(), "Players");
        assert_eq!(desk.view(|view| view.get_account()), "Offline");
    }

    /// The server knows no version's own file, so the start ends in an error. Until then nothing of the
    /// installations may change.
    #[test]
    fn play_in_the_list_starts_that_one_on_the_play_page() {
        let mut desk = Desk::ready();
        desk.click("Installations");
        let window = desk.app.window.borrow();
        let play = ElementHandle::find_by_accessible_label(window.as_ref().unwrap(), "Play");
        let play = play.last().unwrap();
        drop(window);
        desk.click_on(&play);
        while !matches!(desk.receive(), Message::PlayThis(id) if id == "00000002") {}
        assert!(desk.view(|view| view.get_working()));
        assert_eq!(desk.view(|view| view.get_picker_text()), "Survival");
        assert!(desk.control("Cancel").is_valid(), "on the Play page");
        assert!(!desk.form(|form| form.get_can_change()));
        desk.wait_until(|app| app.screen.borrow().can_play());
        assert!(desk.form(|form| form.get_can_change()));
    }

    #[test]
    fn cancel_works_before_there_is_a_job() {
        let mut desk = Desk::ready();
        desk.click_play();
        desk.click("Settings");
        desk.receive_until(|event| *event == Event::Play);
        desk.app.receive(Message::Play(Event::Cancel));
        desk.wait_until(|app| app.screen.borrow().can_play());
        let stopped = desk.view(|view| view.get_status());
        let failed = desk.view(|view| view.get_problem());
        assert!(stopped == "Stopped." || !failed.is_empty());
    }
}

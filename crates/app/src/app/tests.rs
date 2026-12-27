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
use slint::{LogicalPosition, Model as _, PhysicalSize, PlatformError, Rgb8Pixel};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::mpsc::unbounded_channel;
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;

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

/// The app with a data folder of its own and a server that knows only the version list.
struct Desk {
    app: Rc<App>,
    screen: Memory,
    messages: UnboundedReceiver<Message>,
    server: MockServer,
    runtime: Runtime,
    /// Deleted with the test.
    _folder: tempfile::TempDir,
}

impl Desk {
    fn new() -> Self {
        Self::sized(1280, 720)
    }

    /// Opened, with the version list and the picture on it.
    fn ready() -> Self {
        let mut desk = Self::new();
        desk.serve_versions();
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
        let setup = Setup {
            endpoints: Endpoints::mock(&server.uri()).unwrap(),
            paths,
            settings,
            autoplay: None,
        };
        Self {
            app: App::new(setup, runtime.handle().clone(), sender),
            screen,
            messages,
            server,
            runtime,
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

    fn open(&mut self) {
        self.app.start().unwrap();
        let mut left = ["hero", "versions"].len();
        while left > 0 {
            left -= usize::from(matches!(
                self.receive(),
                Message::Hero(_) | Message::Play(Event::Listed(_))
            ));
        }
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
fn a_window_shows_the_versions_the_server_lists() {
    let mut desk = Desk::new();
    desk.serve_versions();
    desk.app.start().unwrap();
    assert_eq!(
        desk.view(|view| view.get_picker_text()),
        "Loading versions..."
    );
    desk.screen.picture("loading");
    desk.receive_until(|event| matches!(event, Event::Listed(_)));
    assert_eq!(desk.view(|view| view.get_picker_text()), "26.4.1");
    assert_eq!(desk.view(|view| view.get_chosen()), 0);
    assert!(desk.view(|view| view.get_can_play()));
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
    desk.click("Show snapshots");
    desk.receive_until(|event| *event == Event::ShowSnapshots(true));
    assert!(desk.view(|view| view.get_versions().row_count()) > 500);
    desk.app
        .receive(Message::Play(Event::Choose("1.16.5".to_owned())));

    desk.click("Version");
    let picture = desk.screen.picture("picker");
    let rows = desk.rows();
    assert!((8..=12).contains(&rows.len()), "{rows:?}");
    let chosen = rows.iter().position(|(_, chosen)| *chosen);
    assert_eq!(rows[chosen.unwrap()].0, "1.16.5");
    // The chosen row is the fourth of eight, between the picker and its list's top.
    let list_top = desk.control("Version").absolute_position().y as u32 - 6 - 280;
    assert_eq!(picture.at(250, list_top + 4 + 3 * 34 + 5), GREEN);
}

#[test]
fn the_picker_works_from_the_keyboard() {
    let mut desk = Desk::ready();
    let releases = desk.view(|view| view.get_versions());
    let third = releases.row_data(2).unwrap();
    let last = releases.row_data(releases.row_count() - 1).unwrap();

    // Six pages, then the picker.
    for _ in 0..7 {
        desk.press(Key::Tab);
    }
    desk.screen.picture("focus");
    desk.press(Key::DownArrow);
    desk.press(Key::DownArrow);
    desk.press(Key::DownArrow);
    desk.press(Key::Return);
    assert_eq!(desk.receive_event(), Event::Choose(third.into()));

    desk.press(" ");
    desk.press(Key::End);
    desk.screen.picture("picker-end");
    assert_eq!(desk.rows().last().unwrap().0, last);
    desk.press(Key::Escape);
    assert_eq!(desk.rows(), []);
    assert!(desk.messages.is_empty());
}

#[test]
fn every_other_page_says_what_comes() {
    let desk = Desk::ready();
    for (page, note) in &PAGES[1..] {
        desk.click(page);
        let picture = desk.screen.picture(&page.to_lowercase());
        assert_eq!(picture.at(1030, 660), [0x14, 0x17, 0x1c], "{page}: no Play");
        assert!(desk.control(note).is_valid());
    }
    desk.click("Prism Launcher's website");
    let mut desk = desk;
    let address = "https://prismlauncher.org".to_owned();
    // Read here, not by the app, which would open the browser.
    let asked = desk.messages.try_recv().unwrap();
    assert!(matches!(asked, Message::OpenLink(link) if link == address));
    assert!(desk.control(&messages::version_line()).is_valid());
}

#[test]
fn a_list_that_fails_is_loaded_again_by_retry() {
    let mut desk = Desk::new();
    desk.open();
    let words = desk.view(|view| view.get_problem());
    assert!(words.starts_with("Couldn't load the list of versions.\n"));
    assert_eq!(desk.view(|view| view.get_picker_text()), "No versions");
    desk.screen.picture("no-list");
    desk.click("Details");
    desk.screen.picture("no-list-details");
    let details = desk.view(|view| view.get_details());
    assert!(details.contains("404"), "{details}");
    assert!(details.contains("\nLog: "), "{details}");

    desk.serve_versions();
    desk.click("Retry");
    desk.receive_until(|event| matches!(event, Event::Listed(Ok(_))));
    assert_eq!(desk.view(|view| view.get_problem()), "");
    assert!(desk.view(|view| view.get_can_play()));
}

#[test]
fn the_smallest_window_holds_everything() {
    let mut desk = Desk::sized(960, 600);
    desk.serve_versions();
    desk.open();
    desk.screen.picture("small");
    let play = desk.control_of("Play", AccessibleRole::Button);
    let right = play.absolute_position().x + play.size().width;
    assert_eq!((right, play.size().width), (960.0 - 24.0, 240.0));
    let mut left_of_play = vec![desk.control("Version")];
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
    use prism_rust_core::task::{Progress, Stage, spawn_job};

    use super::*;

    /// The server knows no version's own file, so a start ends in an error.
    #[test]
    fn play_remembers_the_choice_and_shows_why_it_failed() {
        let mut desk = Desk::ready();
        desk.app
            .receive(Message::Play(Event::Choose("1.16.5".to_owned())));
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
        assert_eq!(settings.last_version.as_deref(), Some("1.16.5"));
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
        desk.click("Settings");
        desk.app.screen.borrow_mut().handle(Event::Play);
        desk.app.receive(Message::Play(Event::Started));
        assert!(desk.app.window.borrow().is_none());
        // Dropped, not hidden: the test holds the only one left.
        let first = desk.screen.windows.borrow()[0].clone();
        assert_eq!(Rc::strong_count(&first), 2);

        desk.app.receive(Message::Play(Event::Exited {
            exit: GameExit::Signal(15),
            output: PathBuf::from("logs/launcher-output.log"),
        }));
        assert_eq!(desk.screen.windows.borrow().len(), 2);
        while !matches!(desk.receive(), Message::Hero(_)) {}
        desk.screen.picture("exited");
        assert_eq!(
            desk.view(|view| view.get_status()),
            "The game stopped with an error (exit code 143). Its output is in \
             logs/launcher-output.log."
        );
        // On the Play screen, with everything as it was.
        assert!(desk.control_of("Play", AccessibleRole::Button).is_valid());
        assert_eq!(desk.view(|view| view.get_picker_text()), "26.4.1");
        assert_eq!(desk.view(|view| view.get_player()), "Player");
        assert!(desk.view(|view| view.get_can_play()));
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
}

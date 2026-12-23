//! The sketch without a window: Slint's software renderer draws into memory.

use std::fs::File;
use std::io::BufReader;
use std::thread::sleep;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter, update_timers_and_animations};
use slint::{PhysicalSize, PlatformError, Rgb8Pixel};

use super::*;

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;

/// A screen in memory. Its clock moves only when a test moves it.
#[derive(Clone, Default)]
struct Memory {
    windows: Rc<RefCell<Vec<Rc<MinimalSoftwareWindow>>>>,
    clock: Rc<Cell<Duration>>,
}

impl Platform for Memory {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        window.set_size(PhysicalSize::new(WIDTH, HEIGHT));
        self.windows.borrow_mut().push(window.clone());
        Ok(window)
    }

    fn duration_since_start(&self) -> Duration {
        self.clock.get()
    }
}

impl Memory {
    fn open(options: Options) -> (Rc<App>, Self) {
        let screen = Self::default();
        slint::platform::set_platform(Box::new(screen.clone())).expect("the first platform");
        let app = App::new(options).expect("a runtime");
        app.open_window().expect("a window in memory");
        (app, screen)
    }

    /// Runs the timers and draws, as the event loop does, for that long on the test's clock.
    fn run(&self, time: Duration, mut each_turn: impl FnMut()) {
        let mut pixels = vec![Rgb8Pixel::default(); (WIDTH * HEIGHT) as usize];
        let end = self.clock.get() + time;
        while self.clock.get() < end {
            update_timers_and_animations();
            let window = self.windows.borrow().last().cloned();
            window.expect("a window").draw_if_needed(|renderer| {
                renderer.render(&mut pixels, WIDTH as usize);
            });
            each_turn();
            self.clock.set(self.clock.get() + Duration::from_millis(5));
        }
    }
}

/// The picture stays in the temp folder, or in `SPIKE_SHOTS`, for a person to look at.
#[test]
fn the_screenshot_has_every_part_of_the_screen() {
    let folder = std::env::var_os("SPIKE_SHOTS").map_or(std::env::temp_dir(), Into::into);
    let file = folder.join("slint-software-memory.png");
    let _ = std::fs::remove_file(&file);
    let (_app, screen) = Memory::open(Options {
        software: true,
        screenshot: Some(file.clone()),
        ..Options::default()
    });
    screen.run(common::SETTLE + Duration::from_millis(100), || {});

    let decoder = png::Decoder::new(BufReader::new(File::open(file).expect("a screenshot")));
    let mut reader = decoder.read_info().expect("a PNG");
    let mut rgba = vec![0; reader.output_buffer_size().expect("a small one")];
    let info = reader.next_frame(&mut rgba).expect("a whole PNG");
    assert_eq!((info.width, info.height), (WIDTH, HEIGHT));
    let at = |x: u32, y: u32| {
        let start = ((y * WIDTH + x) * 4) as usize;
        [rgba[start], rgba[start + 1], rgba[start + 2]]
    };
    assert_eq!(at(4, 4), [0x1b, 0x1f, 0x26], "the sidebar");
    assert_eq!(at(200, 90), [0x2f, 0x8f, 0x5b], "the chosen page");
    assert!(at(700, 20)[2] > 0x30, "the hero's evening sky");
    assert_eq!(
        at(250, 250),
        [0x3f, 0x7d, 0x58],
        "the first installation's icon"
    );
    assert_eq!(
        at(700, 262),
        [0x14, 0x17, 0x1c],
        "nothing of the hero in the list"
    );
    assert_eq!(at(700, 690), [0x2c, 0x32, 0x3c], "the empty progress bar");
    assert_eq!(at(1030, 660), [0x2f, 0x8f, 0x5b], "the Play button");
}

#[test]
fn play_shows_fifteen_updates_a_second_and_cancel_stops_it() {
    let (app, screen) = Memory::open(Options::default());
    let status = || {
        let window = app.window.borrow();
        let window = window.as_ref().expect("an open window");
        (window.get_status().to_string(), window.get_running())
    };
    assert_eq!(status(), ("Ready to play".to_owned(), false));

    app.window
        .borrow()
        .as_ref()
        .expect("an open window")
        .invoke_play();
    let mut shown = vec![status().0];
    screen.run(Duration::from_secs(1), || {
        // The job keeps the real time, on its own threads.
        sleep(Duration::from_millis(5));
        let now = status().0;
        if shown.last() != Some(&now) {
            shown.push(now);
        }
    });
    assert_eq!(shown[0], "Downloading assets 0 / 3,912");
    assert!((5..=16).contains(&shown.len()), "{shown:?}");
    assert!(status().1);

    app.window
        .borrow()
        .as_ref()
        .expect("an open window")
        .invoke_cancel();
    screen.run(Duration::from_millis(200), || {});
    assert_eq!(status(), ("Cancelled".to_owned(), false));
}

#[test]
fn the_window_goes_away_for_thirty_seconds_and_a_new_one_opens() {
    let (app, screen) = Memory::open(Options {
        close_window_after: Some(Duration::from_secs(2)),
        ..Options::default()
    });
    let seconds = Duration::from_secs;
    screen.run(seconds(1), || {});
    assert!(app.window.borrow().is_some());
    screen.run(seconds(2), || {});
    assert!(app.window.borrow().is_none(), "closed after two seconds");
    // The component and its window are dropped: the test holds the only one left.
    let first = screen.windows.borrow()[0].clone();
    assert_eq!(Rc::strong_count(&first), 2);
    screen.run(seconds(28), || {});
    assert!(app.window.borrow().is_none(), "still closed after thirty");
    screen.run(seconds(3), || {});
    assert!(app.window.borrow().is_some());
    assert_eq!((app.opened.get(), screen.windows.borrow().len()), (2, 2));
}

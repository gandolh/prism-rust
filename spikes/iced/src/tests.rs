//! The sketch without a window: iced's simulator draws into memory.

use std::fs::File;
use std::io::BufReader;
use std::time::Duration;

use iced::futures::StreamExt;
use iced::{Font, Settings, Size};
use iced_test::Simulator;
use iced_test::runtime::{Action, task, window};
use tokio::runtime::Builder;

use super::{App, FONT, Message, Moment, Options, Task, common, probe};

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;

fn simulate(app: &App) -> Simulator<'_, Message> {
    let settings = Settings {
        fonts: vec![FONT.into()],
        default_font: Font::with_name("Noto Sans"),
        ..Settings::default()
    };
    let size = Size::new(WIDTH as f32, HEIGHT as f32);
    Simulator::with_size(settings, size, app.view(app.window))
}

/// The picture stays in the temp folder, or in `SPIKE_SHOTS`, for a person to look at. It is twice
/// as wide and high as the window, which iced fixes. `ICED_TEST_BACKEND` picks the renderer.
#[test]
fn the_screenshot_has_every_part_of_the_screen() {
    let folder = std::env::var_os("SPIKE_SHOTS").map_or(std::env::temp_dir(), Into::into);
    let (app, _) = App::start(Options::default());
    let mut screen = simulate(&app);
    // wgpu decodes the hero beside the first frame and draws it in a later one.
    let _ = screen.snapshot(&App::theme());
    std::thread::sleep(Duration::from_millis(500));
    let picture = screen.snapshot(&App::theme()).expect("a picture");
    let file = folder.join(format!("iced-memory-{}.png", probe::drawn_by()));
    let _ = std::fs::remove_file(&file);
    assert!(
        picture
            .matches_image(folder.join("iced-memory.png"))
            .expect("a file")
    );

    let decoder = png::Decoder::new(BufReader::new(File::open(file).expect("a screenshot")));
    let mut reader = decoder.read_info().expect("a PNG");
    let mut rgba = vec![0; reader.output_buffer_size().expect("a small one")];
    let info = reader.next_frame(&mut rgba).expect("a whole PNG");
    assert_eq!((info.width, info.height), (WIDTH * 2, HEIGHT * 2));
    let at = |x: u32, y: u32| {
        let start = ((y * 2 * WIDTH * 2 + x * 2) * 4) as usize;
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
fn a_click_on_a_page_moves_the_highlight_and_the_title() {
    let (mut app, _) = App::start(Options::default());
    let mut screen = simulate(&app);
    screen.click("Servers").expect("the page's name");
    let messages: Vec<Message> = screen.into_messages().collect();
    for message in messages {
        let _ = app.update(message);
    }
    assert_eq!(app.page, 3);
}

/// On Tokio's paused clock, so the twenty seconds take none.
#[test]
fn play_shows_fifteen_updates_a_second_and_cancel_stops_it() {
    let runtime = Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .expect("a runtime");
    let (mut app, _) = App::start(Options::default());
    runtime.block_on(async {
        let mut looks = task::into_stream(app.update(Message::Play)).expect("messages");
        assert_eq!(app.status, "Downloading assets 0 / 3,912");
        let (mut shown, mut last) = (0, String::new());
        while let Some(Action::Output(message)) = looks.next().await {
            if matches!(message, Message::Progress(_)) {
                shown += 1;
                let _ = app.update(message);
                last = app.status.clone();
            } else {
                let _ = app.update(message);
            }
        }
        assert!((200..=300).contains(&shown), "{shown} in twenty seconds");
        assert_eq!(last, "Downloading assets 3,912 / 3,912");
        assert_eq!(app.status, common::DONE);

        let mut looks = task::into_stream(app.update(Message::Play)).expect("messages");
        assert!(looks.next().await.is_some());
        let _ = app.update(Message::Cancel);
        assert!(looks.next().await.is_none(), "nothing comes after Cancel");
        assert_eq!(app.status, "Cancelled");
        assert!(app.job.is_none());
    });
}

/// What the event loop does with these messages needs a real window. This follows the sketch's side.
#[test]
fn the_window_goes_away_for_thirty_seconds_and_a_new_one_opens() {
    let runtime = Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .expect("a runtime");
    let (mut app, _) = App::start(Options {
        close_window_after: Some(Duration::from_secs(2)),
        ..Options::default()
    });
    runtime.block_on(async {
        let first = app.window;
        let start = tokio::time::Instant::now();
        let task = app.first_frame(&Moment::now(), Size::new(1280.0, 720.0), 1.0);
        let message = next_message(task).await;
        assert!(matches!(message, Message::CloseWindow));
        assert_eq!(start.elapsed().as_secs(), 2);
        let mut close = task::into_stream(app.update(message)).expect("an action");
        let action = close.next().await;
        assert!(matches!(action, Some(Action::Window(window::Action::Close(id))) if id == first));

        let message = next_message(app.update(Message::WindowClosed)).await;
        assert!(matches!(message, Message::OpenWindow));
        assert_eq!(start.elapsed().as_secs(), 32);
        let mut open = task::into_stream(app.update(message)).expect("an action");
        let action = open.next().await;
        assert!(
            matches!(action, Some(Action::Window(window::Action::Open(id, ..))) if id != first)
        );
        assert_eq!((app.opened, app.first_frame_drawn), (2, false));
    });
}

async fn next_message(task: Task<Message>) -> Message {
    match task::into_stream(task).expect("a message").next().await {
        Some(Action::Output(message)) => message,
        _ => panic!("no message came"),
    }
}

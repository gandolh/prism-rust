//! The spike screen on Slint. Nothing here downloads or starts anything.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[path = "../../assets/common.rs"]
mod common;

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::rc::Rc;
use std::time::Duration;

use slint::{
    BackendSelector, CloseRequestResponse, Color, ComponentHandle, ModelRc, RenderingState,
    SharedString, Timer, TimerMode,
};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use common::{Moment, Options};

/// What Slint makes of `ui/main.slint`. That code holds what our lints refuse.
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::todo)]
mod ui {
    slint::include_modules!();
}
use ui::{Installation, MainWindow, Paint};

fn main() -> Result<(), Box<dyn Error>> {
    let options = Options::from_args();
    let renderer = if options.software {
        "software"
    } else {
        "femtovg"
    };
    BackendSelector::new()
        .backend_name("winit".to_owned())
        .renderer_name(renderer.to_owned())
        .select()?;
    let app = App::new(options)?;
    app.open_window()?;
    slint::run_event_loop_until_quit()?;
    Ok(())
}

/// Everything that outlives the window.
struct App {
    options: Options,
    runtime: Runtime,
    window: RefCell<Option<MainWindow>>,
    opened: Cell<u32>,
    job: RefCell<Option<JoinHandle<()>>>,
    look: Timer,
}

impl App {
    fn new(options: Options) -> std::io::Result<Rc<Self>> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        Ok(Rc::new(Self {
            options,
            runtime,
            window: RefCell::default(),
            opened: Cell::default(),
            job: RefCell::default(),
            look: Timer::default(),
        }))
    }

    fn open_window(self: &Rc<Self>) -> Result<(), slint::PlatformError> {
        let window = MainWindow::new()?;
        fill(&window);
        window.on_play({
            let app = Rc::downgrade(self);
            move || {
                if let Some(app) = app.upgrade() {
                    app.play();
                }
            }
        });
        window.on_cancel({
            let app = Rc::downgrade(self);
            move || {
                if let Some(app) = app.upgrade() {
                    app.cancel();
                }
            }
        });
        window.window().on_close_requested(|| {
            let _ = slint::quit_event_loop();
            CloseRequestResponse::HideWindow
        });
        self.opened.set(self.opened.get() + 1);
        self.watch_first_frame(&window);
        window.show()?;
        self.window.replace(Some(window));
        Ok(())
    }

    /// The GPU renderer says when it drew. The software one has no such notice, so there the window's
    /// background tells that a frame is being drawn, and the next turn of the event loop that it was.
    fn watch_first_frame(self: &Rc<Self>, window: &MainWindow) {
        let drawn = Cell::new(false);
        let app = Rc::downgrade(self);
        let notice = window.window().set_rendering_notifier(move |state, _api| {
            if matches!(state, RenderingState::AfterRendering)
                && !drawn.replace(true)
                && let Some(app) = app.upgrade()
            {
                app.log_first_frame("femtovg");
                Timer::single_shot(Duration::ZERO, move || app.after_first_frame());
            }
        });
        if notice.is_ok() {
            window.global::<Paint>().on_back(|color| color);
            return;
        }
        let drawn = Cell::new(false);
        let app = Rc::downgrade(self);
        window.global::<Paint>().on_back(move |color| {
            if !drawn.replace(true)
                && let Some(app) = app.upgrade()
            {
                Timer::single_shot(Duration::ZERO, move || {
                    app.log_first_frame("software");
                    app.after_first_frame();
                });
            }
            color
        });
    }

    fn log_first_frame(&self, renderer: &str) {
        let now = Moment::now();
        if let Some(window) = &*self.window.borrow() {
            let size = window.window().size();
            let scale = window.window().scale_factor();
            now.log_first_frame(
                self.opened.get(),
                renderer,
                (size.width, size.height),
                scale,
            );
        }
    }

    fn after_first_frame(self: &Rc<Self>) {
        if self.opened.get() > 1 {
            return;
        }
        if self.options.screenshot.is_some() {
            let app = self.clone();
            Timer::single_shot(common::SETTLE, move || {
                app.save_screenshot();
                app.after_screenshot();
            });
        } else {
            self.after_screenshot();
        }
    }

    fn save_screenshot(&self) {
        if let Some(file) = &self.options.screenshot
            && let Some(window) = &*self.window.borrow()
        {
            match window.window().take_snapshot() {
                Ok(image) => {
                    common::save_png(file, image.as_bytes(), image.width(), image.height());
                }
                Err(problem) => common::log(&format!("screenshot failed: {problem}")),
            }
        }
    }

    fn after_screenshot(self: &Rc<Self>) {
        if self.options.exit_after_first_frame {
            let _ = slint::quit_event_loop();
        } else if let Some(after) = self.options.close_window_after {
            let app = self.clone();
            Timer::single_shot(after, move || app.close_window_for_a_while());
        }
    }

    fn close_window_for_a_while(self: Rc<Self>) {
        // Hidden is not enough: outside Wayland the window and its renderer live until the
        // component is dropped.
        if let Some(window) = self.window.take() {
            let _ = window.hide();
        }
        common::log("window-closed");
        Timer::single_shot(common::CLOSED, move || {
            if let Err(problem) = self.open_window() {
                common::log(&format!("the second window failed: {problem}"));
            }
        });
    }

    fn play(self: &Rc<Self>) {
        let (sender, files) = watch::channel(0);
        self.job
            .replace(Some(self.runtime.spawn(common::job(sender))));
        self.show_progress(0, true);
        let app = Rc::downgrade(self);
        self.look.start(TimerMode::Repeated, common::LOOK, move || {
            let Some(app) = app.upgrade() else { return };
            // Asked first, so that the last number isn't missed.
            let ended = files.has_changed().is_err();
            app.show_progress(*files.borrow(), true);
            if ended {
                app.stop(common::DONE);
            }
        });
    }

    fn cancel(&self) {
        if let Some(job) = self.job.take() {
            job.abort();
        }
        self.stop(common::CANCELLED);
    }

    fn stop(&self, status: &str) {
        self.look.stop();
        self.show_progress(0, false);
        if let Some(window) = &*self.window.borrow() {
            window.set_status(status.into());
        }
    }

    fn show_progress(&self, files: u32, running: bool) {
        if let Some(window) = &*self.window.borrow() {
            window.set_running(running);
            window.set_progress(common::fraction(files));
            window.set_status(common::status(files).into());
        }
    }
}

fn fill(window: &MainWindow) {
    let installations = common::installations();
    let choices = installations.iter().take(common::PICKER_ENTRIES);
    let choices: Vec<SharedString> = choices.map(|one| one.name.as_str().into()).collect();
    let rows: Vec<Installation> = installations
        .iter()
        .map(|one| Installation {
            name: one.name.as_str().into(),
            letter: one.name.chars().take(1).collect::<String>().into(),
            version: one.version.into(),
            loader: one.loader.into(),
            color: Color::from_rgb_u8(one.color[0], one.color[1], one.color[2]),
        })
        .collect();
    window.set_name(common::NAME.into());
    window.set_player(common::PLAYER.into());
    window.set_scripts(common::SCRIPTS.into());
    window.set_pages(ModelRc::from(common::PAGES.map(SharedString::from)));
    window.set_choices(ModelRc::from(choices.as_slice()));
    window.set_installations(ModelRc::from(rows.as_slice()));
    window.set_status(common::READY.into());
}

#[cfg(test)]
mod tests;

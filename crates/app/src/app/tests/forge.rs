//! Forge and NeoForge in the form, in the list and on the Play screen.

use prism_rust_core::task::{Progress, Stage};

use super::*;

const MAVEN: &str = "maven.minecraftforge.net/net/minecraftforge/forge/maven-metadata.xml";
const PROMOTIONS: &str = "files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";
const NEOFORGE: &str = "maven.neoforged.net/api/maven/versions/releases/net/neoforged";

/// A player's build, with an account that owns the game, on the Installations screen.
fn opened(width: u32, height: u32, installations: &[(&str, &str, &str)]) -> Desk {
    let policy = OfflinePolicy::NeedsOwnedAccount;
    let mut desk = Desk::with(Memory::new(width, height), policy);
    desk.serve_versions();
    desk.serve_loaders("26.4.1", (200, FABRIC_LIST), (200, QUILT_LIST));
    desk.serve_loaders("1.20.1", (200, FABRIC_LIST), (200, QUILT_LIST));
    desk.serve_loaders("1.12.2", (200, FABRIC_LIST), (400, "[]"));
    desk.serve_forges();
    desk.save_two_players();
    write_installations(&desk.app.paths, installations);
    desk.open();
    desk.click("Installations");
    desk
}

impl Desk {
    fn serve_forges(&self) {
        let (forge, neoforge) = (format!("{NEOFORGE}/forge"), format!("{NEOFORGE}/neoforge"));
        for (at, list) in [
            (
                MAVEN,
                include_str!("../../../../core/tests/fixtures/forge/maven-metadata.xml"),
            ),
            (
                PROMOTIONS,
                include_str!("../../../../core/tests/fixtures/forge/promotions_slim.json"),
            ),
            (
                &*neoforge,
                include_str!("../../../../core/tests/fixtures/forge/neoforged-neoforge.json"),
            ),
            (
                &*forge,
                include_str!("../../../../core/tests/fixtures/forge/neoforged-forge.json"),
            ),
        ] {
            let list = Mock::given(path(format!("/{at}")))
                .respond_with(ResponseTemplate::new(200).set_body_string(list));
            self.runtime.block_on(list.mount(&self.server));
        }
    }

    fn pick_version(&mut self, version: &str) {
        let event = installations::Event::PickVersion(version.to_owned());
        self.app.receive(Message::Installations(event));
    }

    /// Picks it in the open list.
    fn pick_loader(&mut self, name: &str) {
        let row = self.control_of(name, AccessibleRole::ListItem);
        row.invoke_accessible_default_action();
        self.press(Key::Escape);
        self.catch_up();
        self.wait_for_loaders();
        assert_eq!(self.form(|form| form.get_loader_text()), name);
    }

    /// Whether it is on the picture as a whole: in the window, and as wide and high as it wants to be.
    fn assert_whole(&self, label: &str) {
        let control = self.control(label);
        let (corner, size) = (control.absolute_position(), control.size());
        let window = self.screen.size.get();
        assert!(size.width > 0.0 && size.height > 0.0, "{label}");
        assert!(corner.x + size.width <= window.width as f32, "{label}");
        assert!(corner.y + size.height <= window.height as f32, "{label}");
    }
}

/// From the form to the list and the Play screen, for a player who takes Forge.
fn take_forge(width: u32, height: u32, suffix: &str) {
    let two = [
        ("00000001", "Old world", "1.20.1"),
        ("00000002", "Mods", "26.4.1 with NeoForge 26.4.1.7-beta"),
    ];
    let mut desk = opened(width, height, &two);
    let shot = |desk: &Desk, name: &str| {
        desk.screen.picture(&format!("{name}{suffix}"));
    };
    desk.do_click("New installation");
    desk.pick_version("1.20.1");
    desk.do_click("Loader");
    desk.wait_for_loaders();
    shot(&desk, "form-loaders-with-forge");
    desk.pick_loader("NeoForge");
    assert_eq!(desk.form(|form| form.get_loader_version_text()), "47.1.106");
    assert!(!desk.has("Support Forge"));
    shot(&desk, "form-neoforge");

    desk.do_click("Loader");
    desk.pick_loader("Forge");
    assert_eq!(desk.form(|form| form.get_loader_version_text()), "47.4.32");
    shot(&desk, "form-forge");
    for label in [
        "Forge is free and funded by its download page.",
        "Support Forge",
        "Memory",
        "Save",
        "Cancel",
    ] {
        desk.assert_whole(label);
    }
    // Read here: the app would open a browser.
    desk.click("Support Forge");
    let asked = desk.messages.try_recv().unwrap();
    assert!(
        matches!(&asked, Message::OpenLink(page) if page == "https://files.minecraftforge.net/"),
        "{asked:?}"
    );
    desk.do_click("Loader version");
    let rows = desk.rows();
    assert_eq!(rows[0], ("47.4.32".into(), true));
    shot(&desk, "form-forge-versions");
    desk.press(Key::Escape);

    desk.do_click("Save");
    desk.wait_until(|app| app.installations.borrow().rows().len() == 3);
    desk.wait_until(|app| app.installations.borrow().form().is_none());
    let notes = desk.form(|view| {
        view.get_rows()
            .iter()
            .map(|row| row.note)
            .collect::<Vec<_>>()
    });
    assert!(notes.contains(&"Version 1.20.1, Forge 47.4.32, default memory".into()));
    shot(&desk, "installations-forge");
    desk.click("Play");
    assert_eq!(
        desk.view(|view| view.get_version()),
        "1.20.1, Forge 47.4.32"
    );
    desk.click("Installation");
    shot(&desk, "play-forge");
    desk.press(Key::Escape);

    desk.app.screen.borrow_mut().handle(Event::Play);
    desk.app.receive(Message::Play(Event::Progress(Progress {
        stage: Stage::InstallingLoader("Forge"),
        files_done: 12,
        files_total: 52,
        bytes_done: 400,
        bytes_total: 1000,
    })));
    let status = "Installing Forge: 12 / 52 files";
    assert_eq!(desk.view(|view| view.get_status()), status);
    desk.assert_whole(status);
    desk.assert_whole("Cancel");
    shot(&desk, "play-installing-forge");
}

#[test]
fn an_installation_is_made_with_forge_and_plays() {
    take_forge(1280, 720, "");
}

#[test]
fn forge_fits_the_smallest_window() {
    take_forge(960, 600, "-small");
}

fn offer_forge_alone(width: u32, height: u32, suffix: &str) {
    let mut desk = opened(width, height, &TWO);
    desk.do_click("New installation");
    desk.pick_version("1.12.2");
    desk.do_click("Loader");
    desk.wait_for_loaders();
    desk.screen.picture(&format!("form-1.12.2{suffix}"));
    let names: Vec<_> = desk.rows().into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["None", "Fabric", "Quilt", "Forge"]);
}

#[test]
fn an_older_version_of_the_game_offers_forge_and_not_neoforge() {
    offer_forge_alone(1280, 720, "");
}

#[test]
fn an_older_version_of_the_game_offers_forge_in_the_smallest_window() {
    offer_forge_alone(960, 600, "-small");
}

/// The link is reached and pressed without a mouse.
#[test]
fn the_way_to_forges_page_works_from_the_keyboard() {
    let forge = [("00000001", "Mods", "1.20.1 with Forge 47.4.32")];
    let mut desk = opened(1280, 720, &forge);
    desk.do_click("Edit");
    desk.wait_for_loaders();
    desk.click("Name");
    for _ in [
        "Version",
        "Show snapshots",
        "Loader",
        "Loader version",
        "the link",
    ] {
        desk.press(Key::Tab);
    }
    desk.screen.picture("form-forge-link-focus");
    desk.press(Key::Return);
    let asked = desk.messages.try_recv().unwrap();
    assert!(matches!(&asked, Message::OpenLink(_)), "{asked:?}");
}

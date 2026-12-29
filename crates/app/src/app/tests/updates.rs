//! Updates on the Mods page, with the stand-in for Modrinth of the view that finds mods.

use serde_json::{Map, Value};

use super::find_page::{API, version};
use super::mods_page::jar;
use super::*;
use crate::screens::mods as state;
use prism_rust_core::task::{Progress, Stage};

const FABRIC_MOD: &str = "fabric.mod.json";
/// As long as many are on Modrinth.
const OLD_WIRES: &str = "mc1.21.1-3.0.7+fabric";
const NEW_WIRES: &str = "mc1.21.1-4.0.0+fabric";
const FILES: [(&str, &str, &str, &str); 5] = [
    ("lamps-2.0.jar", FABRIC_MOD, "Lamps", "2.0"),
    ("my-own.jar", FABRIC_MOD, "My own mod", "1"),
    ("sodium-0.5.8.jar", FABRIC_MOD, "Sodium", "0.5.8"),
    ("wires-3.jar.disabled", FABRIC_MOD, "Wires", OLD_WIRES),
    ("zinc-1.jar", FABRIC_MOD, "Zinc", "1"),
];

fn hash_of(version: &Value) -> String {
    let hash = &version["files"][0]["hashes"]["sha512"];
    hash.as_str().unwrap().to_owned()
}

/// What Modrinth says about these files: for each, by its hash, a version.
fn answer(pairs: &[(&Value, &Value)]) -> Value {
    let pairs = pairs.iter();
    let pairs = pairs.map(|(file, version)| (hash_of(file), (*version).clone()));
    Value::Object(pairs.collect::<Map<_, _>>())
}

impl Desk {
    fn line(&self) -> String {
        self.mods(|view| view.get_about_updates()).into()
    }

    fn check_for_updates(&mut self) {
        self.do_click("Check for updates");
        self.wait_until(|app| !app.mods.borrow().updates().is_checking());
    }

    /// Everything a player sees of updates, from the first check to the last mod.
    fn update_everything(&mut self, size: &str) {
        let old = [
            ("Lamps", "2.0"),
            ("Sodium", "0.5.8"),
            ("Wires", OLD_WIRES),
            ("Zinc", "1"),
        ];
        let old = old.map(|(title, number)| version(title, number, "release", 10, &[]));
        let known = answer(&old.each_ref().map(|one| (one, one)));
        self.serve(Mock::given(path(format!("{API}/version_files"))), &known);
        let call = format!("{API}/version_files/update");
        // The first time there is nothing new.
        let nothing = ResponseTemplate::new(200).set_body_json(&known);
        let nothing = Mock::given(path(call.clone())).respond_with(nothing);
        self.runtime
            .block_on(nothing.up_to_n_times(1).mount(&self.server));
        let new = [
            version("Lamps", "2.1", "release", 20, &["Lamp Library"]),
            version("Sodium", "0.6.1", "release", 20, &[]),
            version("Wires", NEW_WIRES, "release", 20, &[]),
        ];
        let newer = answer(&[(&old[0], &new[0]), (&old[1], &new[1]), (&old[2], &new[2])]);
        self.serve(Mock::given(path(call)), &newer);
        // Another file comes than Modrinth said.
        let damaged = ResponseTemplate::new(200).set_body_bytes(b"cut".to_vec());
        let sodium = Mock::given(path("/cdn.modrinth.com/data/sodium-0.6.1.jar"));
        let sodium = sodium.respond_with(damaged);
        self.runtime.block_on(sodium.mount(&self.server));
        self.serve_mod("Lamps", &new[..1]);
        self.serve_mod("Wires", &new[2..]);
        let library = version("Lamp Library", "8.0.3", "release", 19, &[]);
        self.serve_mod("Lamp Library", &[library]);

        assert_eq!(self.asked(API), 0, "nobody asked yet");
        self.check_for_updates();
        let picture = |desk: &Self, name: &str| {
            desk.screen.picture(&format!("updates-{size}-{name}"));
        };
        picture(self, "none");
        let rest = "1 mod isn't from Modrinth, so it can't be checked.";
        assert_eq!(self.line(), format!("Everything is up to date. {rest}"));

        self.check_for_updates();
        picture(self, "some");
        assert_eq!(self.line(), format!("3 updates found. {rest}"));
        let rows: Vec<_> = self.mods(|view| view.get_rows().iter().collect());
        let rows = rows.iter().map(|row| (&*row.version, row.has_update));
        assert_eq!(
            rows.collect::<Vec<_>>(),
            [
                ("2.0 → 2.1", true),
                ("1", false),
                ("0.5.8 → 0.6.1", true),
                ("mc1.21.1-3.0.7+fabric → mc1.21.1-4.0.0+fabric", true),
                ("1", false)
            ]
        );

        self.do_click("Update Wires");
        picture(self, "one");
        assert_eq!(
            self.mods(|view| view.get_question()),
            "Update Wires mc1.21.1-3.0.7+fabric → mc1.21.1-4.0.0+fabric?"
        );
        self.press(Key::Escape);
        self.catch_up();
        self.do_click("Update all (3)");
        picture(self, "question");
        assert_eq!(
            self.mods(|view| view.get_question()),
            "Update 3 mods?\n\nLamps 2.0 → 2.1\nSodium 0.5.8 → 0.6.1\nWires mc1.21.1-3.0.7+fabric → mc1.21.1-4.0.0+fabric\n\n\
             Will be added: Lamp Library 8.0.3\n\n\
             If this installation came from a modpack, updating its mods can break it."
        );
        assert_eq!(self.asked("/cdn"), 0, "nothing before the yes");

        self.do_click("Update");
        assert!(!self.view(|view| view.get_can_play()), "it waits");
        // As the job says it. What it really sent is still unread.
        let progress = Progress {
            stage: Stage::Downloading,
            files_done: 1,
            files_total: 3,
            ..Progress::default()
        };
        let progress = state::Event::Updating(progress);
        self.app.receive(Message::Mods(progress));
        picture(self, "running");
        assert_eq!(self.line(), "Updating 2 of 3 mods");
        self.wait_until(|app| !app.mods.borrow().is_busy());
        picture(self, "ended");
        assert_eq!(
            self.mods(|view| view.get_problem()),
            "Updated 2 mods. Modrinth sent a damaged file for Sodium. The old version is still in place."
        );
        assert_eq!(
            self.files(),
            [
                "lamp-library-8.0.3.jar",
                "lamps-2.1.jar",
                "my-own.jar",
                "sodium-0.5.8.jar",
                "wires-mc1.21.1-4.0.0+fabric.jar.disabled",
                "zinc-1.jar",
            ]
        );
        let kept = std::fs::read(self.mods_folder().join("sodium-0.5.8.jar")).unwrap();
        assert_eq!(kept, jar(FABRIC_MOD, "Sodium", "0.5.8"));
        assert!(self.view(|view| view.get_can_play()));
        // The one that failed can be tried again.
        assert_eq!(self.mods(|view| view.get_updates()), 1);
    }
}

#[test]
fn updates_are_found_and_put_in() {
    Desk::with_mods(1280, 720, &FILES).update_everything("large");
}

#[test]
fn updates_fit_the_smallest_window() {
    Desk::with_mods(960, 600, &FILES).update_everything("small");
}

#[test]
fn without_a_network_the_page_says_so() {
    let mut desk = Desk::with_mods(960, 600, &FILES[..1]);
    // As the worker says it, which would first try for a while.
    let lost = Error::new(ErrorKind::Offline, "no way to the server");
    desk.app.receive(Message::Mods(state::Event::Checked {
        installation: "00000002".to_owned(),
        checked: Err(messages::modrinth_failure(&lost, Path::new("latest.log"))),
    }));
    desk.screen.picture("updates-offline");
    let words = "Can't reach Modrinth. Check your connection and try again.";
    assert_eq!(desk.mods(|view| view.get_problem()), words);
    desk.catch_up();
}

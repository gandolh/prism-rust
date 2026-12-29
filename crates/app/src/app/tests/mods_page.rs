//! The Mods page, with jars made here.

use std::io::{Cursor, Write as _};

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::ui::ModRow;
use super::*;
use crate::screens::mods as state;

pub(super) const FABRIC: [(&str, &str, &str); 2] = [
    ("00000001", "Old world", "1.20.1"),
    ("00000002", "Survival", "1.21.1 with Fabric 0.16.10"),
];
const SEVEN: [(&str, &str, &str, &str); 7] = [
    (
        "fabric-api-0.116.19+1.21.1.jar",
        "fabric.mod.json",
        "Fabric API",
        "0.116.19+1.21.1",
    ),
    (
        "jei-1.21.1.jar",
        "mcmod.info",
        "Just Enough Items",
        "19.21.0",
    ),
    (
        "lamps.jar.disabled",
        "fabric.mod.json",
        "Lamps & Lights",
        "2.1.0",
    ),
    ("optics-HD.jar", "", "", ""),
    ("sodium-0.5.jar", "fabric.mod.json", "Sodium", "0.5.11"),
    ("sodium-0.6.jar", "fabric.mod.json", "Sodium", "0.6.0"),
    ("wires.jar.disabled", "mcmod.info", "Wires", "${version}"),
];

/// A jar with this file in it, whose mod's id is made of its name.
pub(super) fn jar(file: &str, name: &str, version: &str) -> Vec<u8> {
    let id = name.to_lowercase().replace(' ', "-");
    let mut text =
        format!(r#"{{"id": "{id}", "modid": "{id}", "name": "{name}", "version": "{version}"}}"#);
    if file == "mcmod.info" {
        text = format!("[{text}]");
    }
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let file = if file.is_empty() { "a.class" } else { file };
    zip.start_file(file, SimpleFileOptions::default()).unwrap();
    zip.write_all(text.as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}

impl Desk {
    /// With the Mods page open on Survival, which has these files.
    pub(super) fn with_mods(width: u32, height: u32, files: &[(&str, &str, &str, &str)]) -> Self {
        let mut desk = Self::ready_with(width, height, &FABRIC);
        let folder = desk.mods_folder();
        std::fs::create_dir_all(&folder).unwrap();
        for (file, format, name, version) in files {
            std::fs::write(folder.join(file), jar(format, name, version)).unwrap();
        }
        desk.app
            .receive(Message::Play(Event::Choose("00000002".to_owned())));
        desk.open_mods();
        desk
    }

    pub(super) fn mods_folder(&self) -> PathBuf {
        self.app.store.game_folder("00000002").join("mods")
    }

    pub(super) fn open_mods(&mut self) {
        self.click("Mods");
        self.screen.picture("mods-loading");
        self.wait_until(|app| app.mods.borrow().can_change());
    }

    pub(super) fn mods<T>(&self, read: impl FnOnce(ModsView<'_>) -> T) -> T {
        let window = self.app.window.borrow();
        read(window.as_ref().unwrap().global::<ModsView>())
    }

    /// The names of the files, by name.
    pub(super) fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.mods_folder())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn settle(&mut self) {
        self.catch_up();
        self.wait_until(|app| !app.mods.borrow().is_busy());
    }

    /// Answers the file dialog with a jar outside the installation.
    fn pick(&mut self, file: &str, format: &str, name: &str) {
        let path = self.app.paths.root.join(file);
        std::fs::write(&path, jar(format, name, "0.7")).unwrap();
        self.answer.replace(Picked::File(path));
        self.click("Add from file");
        while !matches!(self.receive(), Message::Mods(state::Event::Changed { .. })) {}
    }
}

#[test]
fn the_mods_of_the_installation_on_play_are_listed() {
    let desk = Desk::with_mods(1280, 720, &SEVEN);
    let picture = desk.screen.picture("mods");
    assert_eq!(
        desk.mods(|view| view.get_heading()),
        "Survival, 1.21.1, Fabric 0.16.10"
    );
    let rows: Vec<ModRow> = desk.mods(|view| view.get_rows().iter().collect());
    let first = "Two files hold Sodium: sodium-0.5.jar and sodium-0.6.jar. Remove one.";
    assert_eq!(rows[0].warning, first);
    let shown: Vec<_> = rows[1..]
        .iter()
        .map(|row| format!("{}|{}|{}|{}", row.name, row.version, row.fit, row.on))
        .collect();
    assert_eq!(
        shown,
        [
            "Fabric API|0.116.19+1.21.1|Fits|true",
            "Just Enough Items|19.21.0|Made for Forge|true",
            "Lamps & Lights|2.1.0|Fits|false",
            "optics-HD.jar||Can't tell|true",
            "Sodium|0.5.11|Fits|true",
            "Sodium|0.6.0|Fits|true",
            "Wires|unknown version|Made for Forge|false",
        ]
    );
    let green = |name| {
        let switch = desk.control_of(name, AccessibleRole::Switch);
        let corner = switch.absolute_position();
        picture.at(corner.x as u32 + 10, corner.y as u32 + 4) == GREEN
    };
    assert!(green("Fabric API") && !green("Lamps & Lights"));
}

#[test]
fn a_mod_is_switched_with_the_mouse_and_with_the_keyboard() {
    let mut desk = Desk::with_mods(1280, 720, &SEVEN[..3]);
    let switch = desk.control_of("Fabric API", AccessibleRole::Switch);
    desk.click_on(&switch);
    let switch = desk.messages.try_recv().unwrap();
    desk.app.receive(switch);
    assert!(!desk.view(|view| view.get_can_play()), "it waits");
    desk.settle();
    assert!(desk.view(|view| view.get_can_play()));
    let on = "fabric-api-0.116.19+1.21.1.jar";
    let off = "fabric-api-0.116.19+1.21.1.jar.disabled";
    assert_eq!(desk.files()[0], off);
    assert!(!desk.mods(|view| view.get_rows().row_data(0).unwrap().on));

    // Six pages, the chip, four buttons, then the first row's switch, which keeps the keyboard.
    for _ in 0..12 {
        desk.press(Key::Tab);
    }
    for expected in [on, off, on] {
        desk.press(" ");
        desk.settle();
        assert_eq!(desk.files()[0], expected);
    }
}

#[test]
fn a_mod_is_removed_from_its_menu_after_a_question() {
    let mut desk = Desk::with_mods(1280, 720, &SEVEN);
    desk.click("More for Fabric API");
    desk.screen.picture("mods-menu");
    let rows = desk.rows();
    for name in ["Remove", "Show in folder"] {
        assert!(rows.iter().any(|(row, _)| row == name), "{rows:?}");
    }
    desk.press(Key::Return);
    desk.catch_up();
    let picture = desk.screen.picture("mods-remove");
    assert_eq!(
        desk.mods(|view| view.get_question()),
        "Remove Fabric API? The file fabric-api-0.116.19+1.21.1.jar is deleted."
    );
    let remove = desk.last_control("Remove").absolute_position();
    assert_eq!(picture.at(remove.x as u32 + 8, remove.y as u32 + 8), RED);
    // Keep has the keyboard.
    desk.press(Key::Return);
    desk.catch_up();
    assert!(!desk.mods(|view| view.get_asks()));
    assert_eq!(desk.files().len(), 7);

    desk.click("More for Fabric API");
    desk.press(Key::Return);
    desk.catch_up();
    let remove = desk.last_control("Remove");
    desk.click_on(&remove);
    desk.settle();
    assert_eq!(desk.files()[0], "jei-1.21.1.jar");

    // Never given to the app: it would open the file manager.
    desk.click("More for Sodium");
    desk.press(Key::DownArrow);
    desk.press(Key::Return);
    let sent = desk.messages.try_recv().unwrap();
    assert!(matches!(sent, Message::Mods(state::Event::OpenFolder)));
}

#[test]
fn a_file_is_added_replaced_and_added_anyway() {
    let mut desk = Desk::with_mods(1280, 720, &SEVEN[4..5]);
    desk.pick("maps.jar", "fabric.mod.json", "Maps");
    assert_eq!(desk.files(), ["maps.jar", "sodium-0.5.jar"]);

    desk.pick("sodium-0.7.jar", "fabric.mod.json", "Sodium");
    desk.screen.picture("mods-replace");
    assert_eq!(
        desk.mods(|view| view.get_question()),
        "This installation already has Sodium (sodium-0.5.jar). Replace it with sodium-0.7.jar?"
    );
    desk.press(Key::Escape);
    desk.catch_up();
    assert_eq!(desk.files(), ["maps.jar", "sodium-0.5.jar"]);
    desk.pick("sodium-0.7.jar", "fabric.mod.json", "Sodium");
    desk.do_click("Replace");
    desk.settle();
    assert_eq!(desk.files(), ["maps.jar", "sodium-0.7.jar"]);

    desk.pick("jei.jar", "mcmod.info", "Just Enough Items");
    let picture = desk.screen.picture("mods-anyway");
    assert_eq!(
        desk.mods(|view| view.get_question()),
        "This mod is made for Forge, and this installation uses Fabric. It won't load. Add anyway?"
    );
    let anyway = desk.control("Add anyway").absolute_position();
    assert_eq!(picture.at(anyway.x as u32 + 8, anyway.y as u32 + 8), GREEN);
    desk.do_click("Add anyway");
    desk.settle();
    assert_eq!(desk.files(), ["jei.jar", "maps.jar", "sodium-0.7.jar"]);
    assert_eq!(desk.mods(|view| view.get_rows().row_count()), 3);
}

#[test]
fn without_a_file_dialog_the_page_says_what_to_do() {
    let mut desk = Desk::with_mods(960, 600, &SEVEN[..2]);
    desk.answer.replace(Picked::NotOpened);
    desk.click("Add from file");
    desk.wait_until(|app| app.mods.borrow().problem().is_some());
    desk.screen.picture("mods-no-picker");
    assert_eq!(
        desk.mods(|view| view.get_problem()),
        "Prism Rust can't open a file picker here. Use Open mods folder and copy the file in."
    );
    // The player copies it there and presses Refresh.
    let copied = desk.mods_folder().join("maps.jar");
    std::fs::write(copied, jar("fabric.mod.json", "Maps", "1")).unwrap();
    desk.do_click("Refresh");
    desk.wait_until(|app| app.mods.borrow().rows().len() == 3);
    assert_eq!(desk.mods(|view| view.get_problem()), "");
}

#[test]
fn a_page_without_mods_or_without_a_loader_says_so() {
    let mut desk = Desk::with_mods(960, 600, &[]);
    desk.screen.picture("mods-none");
    let place = desk.mods(|view| view.get_in_their_place());
    assert_eq!(place, "No mods yet. Add one from a file.");

    let folder = desk.app.store.game_folder("00000001").join("mods");
    std::fs::create_dir_all(&folder).unwrap();
    let sodium = jar("fabric.mod.json", "Sodium", "0.5.11");
    std::fs::write(folder.join("sodium.jar"), sodium).unwrap();
    // The page is open while the installation on Play changes.
    desk.app
        .receive(Message::Play(Event::Choose("00000001".to_owned())));
    desk.wait_until(|app| app.mods.borrow().can_change());
    desk.screen.picture("mods-no-loader");
    assert_eq!(
        desk.mods(|view| view.get_no_loader()),
        "This installation has no loader, so mods won't load. Edit it to add Fabric or Quilt."
    );
    let row = desk.mods(|view| view.get_rows().row_data(0).unwrap());
    assert_eq!((&*row.name, &*row.fit), ("Sodium", "Made for Fabric"));
}

#[test]
fn a_long_list_fits_the_smallest_window() {
    let names: Vec<(String, String)> = (1..=40)
        .map(|number| {
            (
                format!("mod-{number:02}.jar"),
                format!("Mod number {number:02}"),
            )
        })
        .collect();
    let mut files: Vec<_> = names
        .iter()
        .map(|(file, name)| (&**file, "fabric.mod.json", &**name, "1.0"))
        .collect();
    let long = "a-very-long-file-name-with-everything-in-it-1.21.1-fabric-0.16.10-build";
    let (one, two) = (format!("{long}.271.jar"), format!("{long}.272.jar"));
    let long = "A Mod Whose Author Couldn't Stop Naming It Until the Line Was Full";
    files.push((&one, "fabric.mod.json", long, "1.21.1-0.16.10-build.271"));
    files.push((&two, "fabric.mod.json", long, "1.21.1-0.16.10-build.272"));
    let desk = Desk::with_mods(960, 600, &files);
    desk.screen.picture("mods-small");
    let made = desk.rows().len();
    assert!(made < 12, "{made} of 42 rows");

    // The last row in sight opens its menu upwards.
    let menus = |desk: &Desk| {
        let window = desk.app.window.borrow();
        let mut mods = (1..=40).filter_map(|number| {
            let label = format!("More for Mod number {number:02}");
            ElementHandle::find_by_accessible_label(window.as_ref().unwrap(), &label).next()
        });
        mods.rfind(|menu| menu.absolute_position().y + 38.0 < 568.0)
    };
    let last = menus(&desk).unwrap();
    desk.click_on(&last);
    desk.screen.picture("mods-small-menu");
    let show = desk.control("Show in folder");
    assert!(show.absolute_position().y + show.size().height < last.absolute_position().y);
    desk.press(Key::Escape);

    desk.app
        .receive(Message::Mods(state::Event::AskRemove(one)));
    desk.screen.picture("mods-small-remove");
}

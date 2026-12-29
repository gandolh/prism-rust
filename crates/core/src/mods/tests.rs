use std::fs::{self, File};
use std::io::{Cursor, Write as _};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use tempfile::TempDir;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::*;
use crate::error::ErrorKind;
use crate::installation::InstallationStore;
use crate::paths::DataPaths;

const FABRIC: &str = r#"{"schemaVersion": 1, "id": "sodium", "version": "0.6.0", "name": "Sodium",
    "authors": ["Someone"], "depends": {"minecraft": "~1.21.1"}}"#;
const QUILT: &str = r#"{"schema_version": 1, "quilt_loader": {"group": "org.example", "id": "lamps",
    "version": "2.1.0", "metadata": {"name": "Lamps & Lights"}}}"#;
const FORGE: &str = r#"
modLoader = "javafml"
loaderVersion = "[47,)"
[[mods]]
modId = "wires"
version = "3.0"
displayName = "Wires"
[[mods]]
modId = "wires_extra"
version = "9"
[[dependencies.wires]]
modId = "forge"
mandatory = true
"#;
const NEOFORGE: &str = r#"
modLoader = "javafml"
[[mods]]
modId = "jei"
version = "19.1"
displayName = "Just Enough Items"
"#;
const MCMOD: &str =
    r#"[{"modid": "OldMod", "name": "The Old Mod", "version": "1.7", "mcversion": "1.12.2"}]"#;

fn jar(files: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("com/example/Main.class", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"code").unwrap();
    for (name, text) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn fabric_mod(id: &str, name: &str) -> Vec<u8> {
    let text = format!(r#"{{"id": "{id}", "name": "{name}", "version": "1.0"}}"#);
    jar(&[("fabric.mod.json", &text)])
}

/// What an installation that takes these loaders' mods makes of a jar called `some.jar`.
fn seen(files: &[(&str, &str)], accepted: &[&str]) -> ModInfo {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("some.jar");
    fs::write(&path, jar(files)).unwrap();
    ModInfo::read(&path, accepted).unwrap()
}

/// Its id, name and version.
fn words(one: &ModInfo) -> [&str; 3] {
    let id = one.mod_id.as_deref().unwrap_or("no id");
    [id, &one.name, one.version_text()]
}

#[test]
fn each_format_says_what_the_mod_is_and_who_loads_it() {
    let read = |file, text| {
        let one = seen(&[(file, text)], &[]);
        let words = words(&one).map(str::to_owned);
        (words, one.made_for)
    };
    let expected = |id: &str, name: &str, version: &str, made_for| {
        ([id, name, version].map(str::to_owned), vec![made_for])
    };
    assert_eq!(
        read("fabric.mod.json", FABRIC),
        expected("sodium", "Sodium", "0.6.0", "fabric")
    );
    assert_eq!(
        read("quilt.mod.json", QUILT),
        expected("lamps", "Lamps & Lights", "2.1.0", "quilt")
    );
    assert_eq!(
        read("META-INF/mods.toml", FORGE),
        expected("wires", "Wires", "3.0", "forge")
    );
    assert_eq!(
        read("META-INF/neoforge.mods.toml", NEOFORGE),
        expected("jei", "Just Enough Items", "19.1", "neoforge")
    );
    assert_eq!(
        read("mcmod.info", MCMOD),
        expected("OldMod", "The Old Mod", "1.7", "forge")
    );
}

/// NeoForge up to 20.4 read Forge's file.
#[test]
fn a_mods_toml_that_needs_neoforge_is_made_for_it() {
    let needs = FORGE.replace(r#"modId = "forge""#, r#"modId = "neoforge""#);
    let one = seen(&[("META-INF/mods.toml", &needs)], &["neoforge"]);
    assert_eq!((one.made_for, one.fit), (vec!["neoforge"], Fit::Yes));
}

#[test]
fn a_jar_for_several_loaders_is_shown_as_the_installations_own() {
    let files = [
        ("META-INF/neoforge.mods.toml", NEOFORGE),
        ("META-INF/mods.toml", FORGE),
        ("quilt.mod.json", QUILT),
        ("fabric.mod.json", FABRIC),
    ];
    let shown = |accepted: &[&str]| {
        let one = seen(&files, accepted);
        assert_eq!(one.made_for, ["fabric", "quilt", "forge", "neoforge"]);
        one.name
    };
    assert_eq!(shown(&["forge"]), "Wires");
    assert_eq!(shown(&["neoforge"]), "Just Enough Items");
    assert_eq!(shown(&["quilt", "fabric"]), "Lamps & Lights");
    assert_eq!(shown(&["fabric"]), "Sodium");
    assert_eq!(shown(&[]), "Sodium", "the first of them");
    let fabric = seen(&files[3..], &["quilt", "fabric"]);
    assert_eq!((&*fabric.name, fabric.fit), ("Sodium", Fit::Yes));
}

#[test]
fn a_jar_that_says_nothing_shows_its_files_name() {
    let one = seen(&[("assets/icon.txt", "")], &["fabric"]);
    assert_eq!(words(&one), ["no id", "some.jar", ""]);
    assert_eq!(one.fit_text(), "Can't tell");

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("no zip.jar.disabled");
    fs::write(&path, "a page that says 404").unwrap();
    let one = ModInfo::read(&path, &["fabric"]).unwrap();
    assert_eq!((&*one.name, one.enabled), ("no zip.jar", false));
    assert_eq!(one.fit, Fit::CantTell);

    // Its file is there, so the loader is known.
    let broken = seen(&[("fabric.mod.json", "{")], &["forge"]);
    assert_eq!(words(&broken), ["no id", "some.jar", "unknown version"]);
    assert_eq!(broken.fit_text(), "Made for Fabric");
}

#[test]
fn a_part_of_another_kind_is_only_missing() {
    let text = r#"{"id": "maps", "name": {"en": "Maps"}, "version": 3, "unheard": [1]}"#;
    let one = seen(&[("fabric.mod.json", text)], &["fabric"]);
    assert_eq!(words(&one), ["maps", "maps", "unknown version"]);
}

#[test]
fn the_jars_own_version_comes_from_its_manifest() {
    let toml = FORGE.replace(r#""3.0""#, r#""${file.jarVersion}""#);
    let version = |manifest: Option<&str>| {
        let mut files = vec![("META-INF/mods.toml", &*toml)];
        files.extend(manifest.map(|text| ("META-INF/MANIFEST.MF", text)));
        seen(&files, &["forge"]).version_text().to_owned()
    };
    let wrapped = "Manifest-Version: 1.0\r\nImplementation-Title: Wires\r\n\
        Implementation-Version: 3.1.4-a-long-build-na\r\n me+1.20.1\r\nBuilt-By: x\r\n\r\n";
    assert_eq!(version(Some(wrapped)), "3.1.4-a-long-build-name+1.20.1");
    let of_a_package = "Manifest-Version: 1.0\n\nName: com/example/\nImplementation-Version: 9\n";
    assert_eq!(version(Some(of_a_package)), "unknown version");
    assert_eq!(version(None), "unknown version");

    for left in ["${version}", "@VERSION@"] {
        let left = MCMOD.replace("1.7", left);
        let left = seen(&[("mcmod.info", &left)], &["forge"]);
        assert_eq!(left.version_text(), "unknown version");
    }
}

#[test]
fn a_mcmod_info_written_by_hand_is_read() {
    let read = |text: &str| {
        let one = seen(&[("mcmod.info", text)], &["forge"]);
        words(&one).map(str::to_owned)
    };
    let expected = ["OldMod", "The Old Mod", "1.7"].map(str::to_owned);
    let in_an_object = format!(r#"{{"modListVersion": 2, "modList": {MCMOD}}}"#);
    assert_eq!(read(&in_an_object), expected);
    let commas = r#"[{"modid": "OldMod", "name": "The Old Mod", "version": "1.7",
        "authorList": ["A, ]", "B",], }, ]"#;
    assert_eq!(read(commas), expected);
    let line_breaks = "\u{feff}[{\"modid\": \"OldMod\", \"description\": \"One \\\"line\\\",\nand\r\n\tone\",\n\
        \"name\": \"The Old\nMod\", \"version\": \"1.7\"}]";
    assert_eq!(read(line_breaks), expected);
    let hopeless = ["no id", "some.jar", "unknown version"].map(str::to_owned);
    assert_eq!(read("[{modid: OldMod}]"), hopeless);
    assert_eq!(read("[]"), hopeless);
}

/// Every loader's installations against every loader's mods, with what the row says.
#[tokio::test]
async fn what_fits_follows_the_installations_loader() {
    let made_for = [
        ("Fabric", "fabric.mod.json", FABRIC),
        ("Quilt", "quilt.mod.json", QUILT),
        ("Forge", "META-INF/mods.toml", FORGE),
        ("NeoForge", "META-INF/neoforge.mods.toml", NEOFORGE),
    ];
    for (loader, game, fitting) in [
        (None, "1.21.1", &[][..]),
        (Some(LoaderKind::Fabric), "1.21.1", &["Fabric"]),
        (Some(LoaderKind::Quilt), "1.21.1", &["Fabric", "Quilt"]),
        (Some(LoaderKind::Forge), "1.20.1", &["Forge"]),
        (Some(LoaderKind::NeoForge), "1.21.1", &["NeoForge"]),
        (Some(LoaderKind::NeoForge), "1.20.1", &["Forge", "NeoForge"]),
    ] {
        let desk = Desk::with(loader, game).await;
        let accepted = accepted_loaders(&desk.installation);
        for (kind, file, text) in made_for {
            let says = seen(&[(file, text)], accepted).fit_text();
            let expected = if fitting.contains(&kind) {
                "Fits".to_owned()
            } else {
                format!("Made for {kind}")
            };
            assert_eq!(says, expected, "{loader:?} {game}");
        }
    }
}

/// An installation in a data folder of its own.
struct Desk {
    folder: TempDir,
    store: ModStore,
    installation: Installation,
}

impl Desk {
    async fn fabric() -> Self {
        Self::with(Some(LoaderKind::Fabric), "1.21.1").await
    }

    async fn with(loader: Option<LoaderKind>, game: &str) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(folder.path().join("data"))).unwrap();
        let store = Arc::new(InstallationStore::new(&paths));
        let loader = loader.map(|kind| (kind, "1"));
        let made = store.create_with_loader("Survival", game, loader, None);
        Self {
            installation: made.await.unwrap(),
            store: ModStore::new(store),
            folder,
        }
    }

    fn mods(&self) -> PathBuf {
        self.store.folder(&self.installation)
    }

    fn put(&self, name: &str, bytes: &[u8]) {
        fs::create_dir_all(self.mods()).unwrap();
        fs::write(self.mods().join(name), bytes).unwrap();
    }

    /// A file outside the installation.
    fn source(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.folder.path().join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    /// Everything in the folder, hidden files too.
    fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.mods())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    async fn list(&self) -> Vec<ModInfo> {
        self.store.list(&self.installation).await.unwrap()
    }

    async fn names(&self) -> Vec<String> {
        self.list().await.into_iter().map(|one| one.name).collect()
    }

    async fn switch(&self, file: &str, on: bool) -> Result<String, Error> {
        self.store.set_enabled(&self.installation, file, on).await
    }

    async fn add(&self, source: &Path, allow: Allow) -> Result<Added, Error> {
        self.store.add_file(&self.installation, source, allow).await
    }
}

const REPLACE: Allow = Allow {
    replace: true,
    misfit: false,
};

fn asked(added: Added) -> String {
    match added {
        Added::Ask(question) => question.sentence(),
        Added::Done(name) => panic!("{name} was added without a question"),
    }
}

#[tokio::test]
async fn the_list_is_by_name_with_the_switched_off_ones_in_their_place() {
    let desk = Desk::fabric().await;
    assert_eq!(desk.names().await, [""; 0], "no folder yet");
    desk.put("z.jar", &fabric_mod("a", "apples"));
    desk.put("b.jar.disabled", &fabric_mod("b", "Bees"));
    desk.put("a.jar", &fabric_mod("c", "Cakes"));
    desk.put("notes.txt", b"not a mod");
    desk.put(".half.jar", &fabric_mod("d", "Half"));
    fs::create_dir(desk.mods().join("folder.jar")).unwrap();
    let list = desk.list().await;
    let shown: Vec<_> = list.iter().map(|one| (&*one.name, one.enabled)).collect();
    assert_eq!(shown, [("apples", true), ("Bees", false), ("Cakes", true)]);
}

/// More than the readers take in one go.
#[tokio::test]
async fn a_long_folder_is_listed_whole() {
    let desk = Desk::fabric().await;
    let names: Vec<String> = (100..150).map(|number| format!("Mod {number}")).collect();
    for name in &names {
        desk.put(&format!("{name}.jar"), &fabric_mod(name, name));
    }
    assert_eq!(desk.names().await, names);
}

#[tokio::test]
async fn a_file_is_read_again_only_when_it_changed() {
    let desk = Desk::fabric().await;
    let written = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let set_time = |time| {
        let file = File::options().write(true).open(desk.mods().join("a.jar"));
        file.unwrap().set_modified(time).unwrap();
    };
    let write = |name: &str, time| {
        desk.put("a.jar", &fabric_mod("a", name));
        set_time(time);
    };
    write("One", written);
    assert_eq!(desk.names().await, ["One"]);
    // As long as before, at the same time.
    write("Two", written);
    assert_eq!(desk.names().await, ["One"], "it was opened again");
    write("Two", written + Duration::from_secs(2));
    assert_eq!(desk.names().await, ["Two"]);
    write("Three", written + Duration::from_secs(2));
    assert_eq!(desk.names().await, ["Three"]);

    // One that is added is never taken for the one it replaces, however alike they are.
    let source = desk.source("a.jar", &fabric_mod("a", "Seven"));
    write("Three", written);
    desk.list().await;
    desk.add(&source, REPLACE).await.unwrap();
    set_time(written);
    assert_eq!(desk.names().await, ["Seven"]);
}

#[tokio::test]
async fn a_mod_is_switched_off_and_on_by_its_files_name() {
    let desk = Desk::fabric().await;
    desk.put("sodium.jar", &fabric_mod("sodium", "Sodium"));
    let off = desk.switch("sodium.jar", false).await.unwrap();
    assert_eq!(off, "sodium.jar.disabled");
    assert_eq!(desk.files(), [&*off]);
    assert!(!desk.list().await[0].enabled);
    assert_eq!(desk.switch(&off, false).await.unwrap(), off, "it is off");
    assert_eq!(desk.switch(&off, true).await.unwrap(), "sodium.jar");
    assert_eq!(desk.files(), ["sodium.jar"]);
    assert!(desk.list().await[0].enabled);

    desk.put("twice.jar.disabled.disabled", b"");
    let once = desk.switch("twice.jar.disabled.disabled", true).await;
    assert_eq!(once.unwrap(), "twice.jar.disabled", "the last one only");
}

#[tokio::test]
async fn a_switch_never_takes_the_place_of_another_file() {
    let desk = Desk::fabric().await;
    desk.put("sodium.jar", b"on");
    desk.put("sodium.jar.disabled", b"off");
    let refused = desk.switch("sodium.jar", false).await.unwrap_err();
    assert_eq!(
        refused.sentence(),
        "sodium.jar.disabled already exists next to sodium.jar. Remove one of them first."
    );
    let refused = desk.switch("sodium.jar.disabled", true).await.unwrap_err();
    assert_eq!(
        refused.sentence(),
        "sodium.jar already exists next to sodium.jar.disabled. Remove one of them first."
    );
    let read = |name| fs::read(desk.mods().join(name)).unwrap();
    assert_eq!(read("sodium.jar"), b"on");
    assert_eq!(read("sodium.jar.disabled"), b"off");
}

#[tokio::test]
async fn only_a_mod_of_the_folder_is_removed() {
    let desk = Desk::fabric().await;
    desk.put("sodium.jar.disabled", b"");
    desk.put("notes.txt", b"");
    let outside = desk.mods().join("../options.jar");
    fs::write(&outside, "").unwrap();
    let remove = |file| desk.store.remove(&desk.installation, file);
    for wrong in ["../options.jar", "notes.txt", "sodium.jar", "", "."] {
        let refused = remove(wrong).await.unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::Invalid, "{wrong}");
        assert!(refused.sentence().starts_with("There is no mod file"));
    }
    remove("sodium.jar.disabled").await.unwrap();
    assert_eq!(desk.files(), ["notes.txt"]);
    assert!(outside.exists());
}

#[tokio::test]
async fn a_jar_is_copied_in() {
    let desk = Desk::fabric().await;
    let bytes = fabric_mod("sodium", "Sodium");
    let source = desk.source("sodium-0.6.JAR", &bytes);
    let added = desk.add(&source, Allow::default()).await.unwrap();
    assert_eq!(added, Added::Done("sodium-0.6.jar".to_owned()));
    assert_eq!(desk.files(), ["sodium-0.6.jar"]);
    assert_eq!(fs::read(desk.mods().join("sodium-0.6.jar")).unwrap(), bytes);
    assert!(source.exists(), "it was moved");

    // Old mods say nothing about themselves. Whether they fit is the player's to know.
    let silent = desk.source("optics.jar", &jar(&[]));
    let added = desk.add(&silent, Allow::default()).await.unwrap();
    assert_eq!(added, Added::Done("optics.jar".to_owned()));

    let other = desk.source("sodium.zip", &bytes);
    let refused = desk.add(&other, Allow::default()).await.unwrap_err();
    assert_eq!(refused.sentence(), "Only .jar files are mods.");
    let gone = desk.folder.path().join("gone.jar");
    assert!(desk.add(&gone, Allow::default()).await.is_err());
    assert_eq!(desk.files(), ["optics.jar", "sodium-0.6.jar"]);
}

#[tokio::test]
async fn a_jar_for_another_loader_is_added_only_when_told_to() {
    let desk = Desk::fabric().await;
    let source = desk.source("wires.jar", &jar(&[("META-INF/mods.toml", FORGE)]));
    let question = asked(desk.add(&source, REPLACE).await.unwrap());
    assert_eq!(
        question,
        "This mod is made for Forge, and this installation uses Fabric. It won't load. Add anyway?"
    );
    assert!(
        !desk.mods().exists(),
        "nothing is written before the answer"
    );
    let anyway = Allow {
        replace: false,
        misfit: true,
    };
    let added = desk.add(&source, anyway).await.unwrap();
    assert_eq!(added, Added::Done("wires.jar".to_owned()));

    let plain = Desk::with(None, "1.21.1").await;
    let both = jar(&[("fabric.mod.json", FABRIC), ("quilt.mod.json", QUILT)]);
    let source = plain.source("both.jar", &both);
    let question = asked(plain.add(&source, REPLACE).await.unwrap());
    assert_eq!(
        question,
        "This mod is made for Fabric and Quilt, and this installation has no loader. It won't \
         load. Add anyway?"
    );
}

#[tokio::test]
async fn a_mod_that_is_there_already_is_replaced_only_when_told_to() {
    let desk = Desk::fabric().await;
    let old = fabric_mod("sodium", "Sodium");
    desk.put("sodium-0.5.jar", &old);
    desk.put("sodium-0.4.jar.disabled", &old);
    let new = jar(&[("fabric.mod.json", FABRIC)]);
    let source = desk.source("sodium-0.6.jar", &new);
    let question = asked(desk.add(&source, Allow::default()).await.unwrap());
    assert_eq!(
        question,
        "This installation already has Sodium (sodium-0.5.jar). Replace it with sodium-0.6.jar?"
    );
    assert_eq!(desk.files(), ["sodium-0.4.jar.disabled", "sodium-0.5.jar"]);
    desk.add(&source, REPLACE).await.unwrap();
    assert_eq!(desk.files(), ["sodium-0.4.jar.disabled", "sodium-0.6.jar"]);

    // The same name, on or off, for another mod.
    let other = fabric_mod("lithium", "Lithium");
    let source = desk.source("sodium-0.4.jar", &other);
    let question = asked(desk.add(&source, Allow::default()).await.unwrap());
    assert_eq!(
        question,
        "This installation already has Sodium (sodium-0.4.jar.disabled). Replace it with \
         sodium-0.4.jar?"
    );
    desk.add(&source, REPLACE).await.unwrap();
    assert_eq!(desk.files(), ["sodium-0.4.jar", "sodium-0.6.jar"]);
    assert_eq!(desk.names().await, ["Lithium", "Sodium"]);
}

/// Where these are one file, deleting the old one would delete the new one.
#[tokio::test]
async fn a_name_in_other_letters_is_the_same_file() {
    let desk = Desk::fabric().await;
    desk.put("Sodium.jar", &fabric_mod("sodium", "Sodium"));
    let new = jar(&[("fabric.mod.json", FABRIC)]);
    let source = desk.source("sodium.jar", &new);
    let added = desk.add(&source, REPLACE).await.unwrap();
    assert_eq!(added, Added::Done("Sodium.jar".to_owned()));
    assert_eq!(desk.files(), ["Sodium.jar"]);
    assert_eq!(fs::read(desk.mods().join("Sodium.jar")).unwrap(), new);
}

/// The copy is whole when its name turns out to be taken by a folder.
#[tokio::test]
async fn a_copy_that_fails_leaves_nothing_and_the_old_mod_stays() {
    let desk = Desk::fabric().await;
    desk.put("sodium-0.5.jar", &fabric_mod("sodium", "Sodium"));
    fs::create_dir_all(desk.mods().join("sodium-0.6.jar/inside")).unwrap();
    let source = desk.source("sodium-0.6.jar", &fabric_mod("sodium", "Sodium"));
    desk.add(&source, REPLACE).await.unwrap_err();
    assert_eq!(desk.files(), ["sodium-0.5.jar", "sodium-0.6.jar"]);
    assert_eq!(desk.names().await, ["Sodium"]);
}

#[tokio::test]
async fn files_that_hold_one_mod_are_named() {
    let desk = Desk::fabric().await;
    let sodium = fabric_mod("sodium", "Sodium");
    desk.put("sodium-0.5.jar", &sodium);
    desk.put("other.jar", &fabric_mod("other", "Sodium"));
    desk.put("silent-1.jar", &jar(&[]));
    desk.put("silent-2.jar", &jar(&[]));
    desk.put("sodium-0.4.jar.disabled", &sodium);
    assert_eq!(doubles(&desk.list().await), [""; 0]);
    desk.put("sodium-0.6.jar", &sodium);
    assert_eq!(
        doubles(&desk.list().await),
        ["Two files hold Sodium: sodium-0.5.jar and sodium-0.6.jar. Remove one."]
    );
    desk.put("sodium-0.7.jar", &sodium);
    assert_eq!(
        doubles(&desk.list().await),
        [
            "3 files hold Sodium: sodium-0.5.jar, sodium-0.6.jar and sodium-0.7.jar. Keep one and \
             remove the others."
        ]
    );
}

/// Real jars, found through Modrinth's API, against what Modrinth lists for them.
#[tokio::test]
#[ignore = "downloads five mods from Modrinth"]
async fn live_real_mod_jars() {
    use crate::build_info::user_agent;
    use crate::endpoints::Endpoints;
    use crate::net::client::{Client, ClientOptions};
    use reqwest::Url;
    use serde_json::Value;

    let endpoints = Endpoints::live().unwrap();
    let client = Client::new(endpoints, &user_agent(None), ClientOptions::default()).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let api = "https://api.modrinth.com/v2/project";
    for (project, loader, game) in [
        ("fabric-api", "fabric", "1.21.1"),
        ("qsl", "quilt", "1.20.1"),
        ("jei", "forge", "1.20.1"),
        ("jei", "neoforge", "1.21.1"),
        ("foamfix", "forge", "1.12.2"),
    ] {
        let title = Url::parse(&format!("{api}/{project}")).unwrap();
        let title: Value = client.get_json(&title).await.unwrap();
        let mut url = Url::parse(&format!("{api}/{project}/version")).unwrap();
        url.query_pairs_mut()
            .append_pair("loaders", &format!("[{loader:?}]"))
            .append_pair("game_versions", &format!("[{game:?}]"));
        let versions: Value = client.get_json(&url).await.unwrap();
        let newest = &versions[0];
        let file = &newest["files"][0];
        let jar = Url::parse(file["url"].as_str().unwrap()).unwrap();
        let path = folder.path().join(file["filename"].as_str().unwrap());
        fs::write(&path, client.get_bytes(&jar).await.unwrap()).unwrap();
        let read = ModInfo::read(&path, &[loader]).unwrap();
        writeln!(
            std::io::stderr(),
            "{}: {:?} {:?} {:?} for {:?}; Modrinth: {} {} for {}",
            read.file_name,
            read.mod_id,
            read.name,
            read.version_text(),
            read.made_for,
            title["title"],
            newest["version_number"],
            newest["loaders"]
        )
        .unwrap();
        assert_eq!(read.fit, Fit::Yes, "{project} for {loader}");
        assert!(read.mod_id.is_some());
        // FoamFix's file has `@VERSION@`, which its build never filled in.
        assert_eq!(read.version.is_some(), project != "foamfix", "{project}");
        let listed = newest["loaders"].as_array().unwrap();
        for loader in &read.made_for {
            assert!(listed.iter().any(|one| one == loader), "{loader}");
        }
    }
}

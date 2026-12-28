use std::sync::Mutex as StdMutex;

use super::*;

const SURVIVAL: &str = include_str!("../../../tests/fixtures/installations/survival.toml");
const PLAIN: &str =
    "name = \"Plain\"\n[[components]]\nuid = \"net.minecraft\"\nversion = \"1.20.1\"\n";

struct Folder {
    dir: tempfile::TempDir,
    store: InstallationStore,
}

impl Folder {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(dir.path().to_owned())).unwrap();
        Self {
            store: InstallationStore::new(&paths),
            dir,
        }
    }

    /// Hands out these ids, one after the other.
    fn with_ids(ids: &'static [&'static str]) -> Self {
        let mut folder = Self::new();
        let left = StdMutex::new(ids.iter());
        folder.store.new_id = Arc::new(move || {
            let next = left.lock().unwrap().next().copied();
            next.unwrap().to_owned()
        });
        folder
    }

    fn write(&self, name: &str, text: &str) {
        let file = self.dir.path().join("installations").join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn read(&self, id: &str) -> toml::Table {
        let text = fs::read_to_string(self.store.folder(id).join(FILE)).unwrap();
        text.parse().unwrap()
    }

    async fn folders(&self) -> Vec<String> {
        let found = fs::read_dir(self.dir.path().join("installations")).unwrap();
        let mut names: Vec<String> = found
            .map(|found| found.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// `name (id)` for one that can be played, or why it can't.
    async fn listed(&self) -> Vec<String> {
        let entries = self.store.list().await.unwrap();
        let words = entries.into_iter().map(|entry| match entry {
            Entry::Ready(found) => format!("{} ({})", found.name, found.id),
            Entry::Unusable { id, why } => format!("{why:?} ({id})"),
        });
        words.collect()
    }
}

#[tokio::test]
async fn a_change_keeps_every_key_it_doesnt_know() {
    let folder = Folder::new();
    folder.write("1a2b3c4d/installation.toml", SURVIVAL);
    let before = folder.store.get("1a2b3c4d").await.unwrap();
    assert_eq!(before.name, "Survival: with friends?");
    assert_eq!(before.minecraft(), "1.21.4");
    assert_eq!(before.memory_mb, Some(3072));

    let change = |installation: &mut Installation| {
        installation.name = "Creative".to_owned();
        installation.memory_mb = None;
        installation.set_minecraft("1.21.5");
    };
    let after = folder.store.update("1a2b3c4d", change).await.unwrap();
    assert_eq!(folder.store.get("1a2b3c4d").await.unwrap(), after);
    let expected: toml::Table = r#"
        format_version = 1
        name = "Creative"
        icon = "grass"
        notes = { seed = "404" }
        components = [
            { uid = "net.minecraft", version = "1.21.5", pinned = true },
            { uid = "net.fabricmc.fabric-loader", version = "0.16.10" },
        ]
    "#
    .parse()
    .unwrap();
    assert_eq!(folder.read("1a2b3c4d"), expected);
    assert_eq!(folder.folders().await, ["1a2b3c4d"]);
}

#[tokio::test]
async fn a_title_no_folder_could_have_stays_in_the_file() {
    let folder = Folder::new();
    for title in ["CON", "a:b/../c?", "trailing dots..."] {
        let made = folder.store.create(title, "26.4.1", Some(3072)).await;
        let made = made.unwrap();
        assert_eq!(made.id.len(), 8);
        let is_hex = |char: char| char.is_ascii_digit() || ('a'..='f').contains(&char);
        assert!(made.id.chars().all(is_hex), "{}", made.id);
        assert_eq!(folder.store.get(&made.id).await.unwrap(), made);
        assert_eq!(made.name, title);
        let file = folder.read(&made.id);
        assert_eq!(file["name"].as_str(), Some(title));
        assert_eq!(file["memory_mb"].as_integer(), Some(3072));
        let game = folder.store.game_folder(&made.id);
        let expected = format!("installations/{}/minecraft", made.id);
        assert_eq!(game, folder.dir.path().join(expected));
    }
    let nameless = folder.store.create("  ", "26.4.1", None).await;
    assert_eq!(nameless.unwrap_err().kind(), ErrorKind::Invalid);
    assert_eq!(folder.folders().await.len(), 3);
}

#[tokio::test]
async fn an_id_that_is_taken_is_drawn_again() {
    let folder = Folder::with_ids(&["11111111", "11111111", "11111111", "22222222"]);
    let first = folder.store.create("First", "1.20.1", None).await.unwrap();
    let second = folder.store.create("Second", "1.21.4", None).await.unwrap();
    assert_eq!((&*first.id, &*second.id), ("11111111", "22222222"));
    assert_eq!(folder.store.get("11111111").await.unwrap(), first);
}

#[tokio::test]
async fn the_scan_lists_by_name_and_leaves_out_what_is_no_installation() {
    let folder = Folder::new();
    assert_eq!(folder.listed().await, [""; 0], "no folder yet");
    folder.write(
        "00000001/installation.toml",
        &PLAIN.replace("Plain", "beta"),
    );
    folder.write(
        "00000002/installation.toml",
        &PLAIN.replace("Plain", "Alpha"),
    );
    folder.write(
        "00000003/installation.toml",
        &PLAIN.replace("Plain", "Beta"),
    );
    folder.write(".modpack/installation.toml", PLAIN);
    folder.write("empty/minecraft/options.txt", "");
    folder.write("a-file", PLAIN);
    assert_eq!(
        folder.listed().await,
        ["Alpha (00000002)", "beta (00000001)", "Beta (00000003)"]
    );
}

#[tokio::test]
async fn a_file_cut_short_is_read_from_its_backup() {
    let folder = Folder::new();
    // Still good TOML, with nothing left to play.
    folder.write(
        "00000001/installation.toml",
        "format_version = 1\nname = \"Pla\"\n",
    );
    folder.write("00000001/installation.toml.bak", PLAIN);
    assert_eq!(folder.listed().await, ["Plain (00000001)"]);
    fs::remove_file(folder.store.folder("00000001").join(FILE)).unwrap();
    assert_eq!(folder.listed().await, ["Plain (00000001)"]);
}

#[tokio::test]
async fn what_cant_be_used_is_listed_last_with_its_reason() {
    let folder = Folder::new();
    for (id, text) in [
        ("00000001", "name = "),
        (
            "00000002",
            "[[components]]\nuid = \"net.minecraft\"\nversion = \"1.20.1\"\n",
        ),
        ("00000003", &PLAIN.replace("\"Plain\"", "7")),
        ("00000004", &PLAIN.replace("net.minecraft", "net.neoforged")),
        ("00000005", &format!("format_version = \"one\"\n{PLAIN}")),
        (
            "00000006",
            "format_version = 2\ntitle = \"From tomorrow\"\n",
        ),
        ("00000007", PLAIN),
    ] {
        folder.write(&format!("{id}/installation.toml"), text);
    }
    assert_eq!(
        folder.listed().await,
        [
            "Plain (00000007)",
            "Damaged (00000001)",
            "Damaged (00000002)",
            "Damaged (00000003)",
            "Damaged (00000004)",
            "Damaged (00000005)",
            "NewerVersion (00000006)",
        ]
    );

    let newer = folder.store.get("00000006").await.unwrap_err();
    let words = "A newer version of Prism Rust made this installation.";
    assert_eq!(newer.sentence(), words);
    let refused = folder.store.update("00000006", |_| {}).await.unwrap_err();
    assert_eq!(refused.sentence(), words);
    assert_eq!(
        folder.read("00000006")["title"].as_str(),
        Some("From tomorrow")
    );
    folder.store.delete("00000001").await.unwrap();
    assert_eq!(folder.listed().await.len(), 6);
}

/// A file the system keeps from us may be a good one.
#[tokio::test]
async fn a_file_that_cant_be_read_isnt_called_damaged() {
    let folder = Folder::new();
    folder.write("00000001/installation.toml/inside", "");
    let listed = folder.listed().await;
    assert!(listed[0].starts_with("Unreadable("), "{listed:?}");
}

#[tokio::test]
async fn a_memory_that_is_no_size_is_the_default() {
    let folder = Folder::new();
    for bad in ["\"lots\"", "-5", "0", "99999999999"] {
        folder.write(
            "00000001/installation.toml",
            &format!("memory_mb = {bad}\n{PLAIN}"),
        );
        let read = folder.store.get("00000001").await.unwrap();
        assert_eq!((read.memory_mb, &*read.name), (None, "Plain"), "{bad}");
    }
}

#[tokio::test]
async fn delete_takes_the_worlds_too_and_nothing_else() {
    let folder = Folder::new();
    folder.write("00000001/installation.toml", PLAIN);
    folder.write("00000001/installation.toml.bak", PLAIN);
    folder.write("00000001/minecraft/saves/World/level.dat", "world");
    folder.write("00000002/installation.toml", PLAIN);
    folder.write("no-installation/minecraft/options.txt", "");
    folder.store.delete("00000001").await.unwrap();
    assert_eq!(folder.folders().await, ["00000002", "no-installation"]);

    fs::write(folder.dir.path().join(FILE), PLAIN).unwrap();
    for id in [
        "00000001",
        "no-installation",
        "..",
        ".",
        "",
        "../installations/00000002",
        "/",
    ] {
        let refused = folder.store.delete(id).await.unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::Invalid, "{id:?}");
    }
    assert_eq!(folder.folders().await, ["00000002", "no-installation"]);
}

#[cfg(unix)]
#[tokio::test]
async fn delete_doesnt_follow_a_link_out_of_the_folder() {
    let folder = Folder::new();
    folder.write("00000001/installation.toml", PLAIN);
    let elsewhere = tempfile::tempdir().unwrap();
    fs::write(elsewhere.path().join(FILE), PLAIN).unwrap();
    fs::write(elsewhere.path().join("photo.jpg"), "mine").unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), folder.store.folder("linked")).unwrap();
    folder.store.delete("linked").await.unwrap();
    assert_eq!(folder.folders().await, ["00000001"]);
    assert!(elsewhere.path().join("photo.jpg").exists());
}

/// The game, or a scanner, holds a world's file.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn delete_waits_for_another_program_to_close_a_file() {
    use std::os::windows::fs::OpenOptionsExt;
    use std::time::Duration;

    let folder = Folder::new();
    folder.write("00000001/installation.toml", PLAIN);
    folder.write("00000001/minecraft/level.dat", "world");
    let world = folder.store.game_folder("00000001").join("level.dat");
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&world)
        .unwrap();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        drop(held);
    });
    folder.store.delete("00000001").await.unwrap();
    assert_eq!(folder.folders().await, [""; 0]);
}

#[tokio::test]
async fn a_loader_comes_right_after_the_game_and_there_is_one_at_most() {
    let uids = |installation: &Installation| -> Vec<(String, String)> {
        let parts = installation.components().iter();
        parts
            .map(|part| (part.uid.clone(), part.version.clone()))
            .collect()
    };
    let part = |uid: &str, version: &str| (uid.to_owned(), version.to_owned());
    let game = part("net.minecraft", "1.21.4");
    let other = part("com.example.shaders", "2");
    let folder = Folder::new();
    let more = "\n[[components]]\nuid = \"com.example.shaders\"\nversion = \"2\"\n";
    let text = SURVIVAL.replace(
        "version = \"0.16.10\"",
        "version = \"0.16.10\"\nhidden = true",
    );
    folder.write("1a2b3c4d/installation.toml", &format!("{text}{more}"));
    let read = folder.store.get("1a2b3c4d").await.unwrap();
    assert_eq!(read.loader(), Some((LoaderKind::Fabric, "0.16.10")));

    let set = async |loader: Option<(LoaderKind, &'static str)>| {
        let change = move |one: &mut Installation| one.set_loader(loader);
        folder.store.update("1a2b3c4d", change).await.unwrap();
        folder.store.get("1a2b3c4d").await.unwrap()
    };
    let newer = set(Some((LoaderKind::Fabric, "0.20.1"))).await;
    let fabric = part("net.fabricmc.fabric-loader", "0.20.1");
    assert_eq!(uids(&newer), [game.clone(), fabric, other.clone()]);
    let on_disk = folder.read("1a2b3c4d");
    let parts = on_disk["components"].as_array().unwrap();
    assert_eq!(parts[0]["pinned"].as_bool(), Some(true));
    assert_eq!(parts[1]["hidden"].as_bool(), Some(true));

    let quilt = set(Some((LoaderKind::Quilt, "0.30.1"))).await;
    assert_eq!(quilt.loader(), Some((LoaderKind::Quilt, "0.30.1")));
    let new = part("org.quiltmc.quilt-loader", "0.30.1");
    assert_eq!(uids(&quilt), [game.clone(), new, other.clone()]);
    let parts = folder.read("1a2b3c4d")["components"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(parts[1].get("hidden"), None, "Fabric's, not Quilt's");

    let plain = set(None).await;
    assert_eq!((plain.loader(), uids(&plain)), (None, vec![game, other]));
}

#[tokio::test]
async fn one_is_made_with_a_loader_and_an_old_file_has_none() {
    let folder = Folder::new();
    let loader = Some((LoaderKind::Quilt, "0.30.1"));
    let made = folder
        .store
        .create_with_loader("Mods", "1.20.1", loader, None);
    let made = made.await.unwrap();
    assert_eq!(folder.store.get(&made.id).await.unwrap(), made);
    assert_eq!((made.minecraft(), made.loader()), ("1.20.1", loader));

    // As a version without loaders wrote it.
    let old = include_str!("../../../tests/fixtures/installations/before-loaders.toml");
    folder.write("0000000a/installation.toml", old);
    let read = folder.store.get("0000000a").await.unwrap();
    assert_eq!((read.minecraft(), read.loader()), ("1.20.1", None));
    folder.store.update("0000000a", |_| ()).await.unwrap();
    let written = fs::read_to_string(folder.store.folder("0000000a").join(FILE)).unwrap();
    assert_eq!(written, old);
}

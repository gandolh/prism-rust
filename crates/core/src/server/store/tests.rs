use super::*;
use crate::server::{NewServer, accept_eula, is_eula_accepted};

const PLAIN: &str =
    "name = \"Plain\"\n[[components]]\nuid = \"net.minecraft\"\nversion = \"1.20.1\"\n";

struct Folder {
    dir: tempfile::TempDir,
    store: ServerStore,
}

impl Folder {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(dir.path().to_owned())).unwrap();
        Self {
            store: ServerStore::new(&paths),
            dir,
        }
    }

    fn write(&self, name: &str, text: &str) {
        let file = self.dir.path().join("servers").join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.dir.path().join("servers").join(name)).unwrap()
    }

    fn folders(&self) -> Vec<String> {
        let found = fs::read_dir(self.dir.path().join("servers")).unwrap();
        let mut names: Vec<String> = found
            .map(|found| found.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// `name (id)` for one that can be used, or why it can't.
    async fn listed(&self) -> Vec<String> {
        let entries = self.store.list().await.unwrap();
        let words = entries.into_iter().map(|entry| match entry {
            Entry::Ready(found) => format!("{} ({})", found.name, found.id),
            Entry::Unusable { id, why } => format!("{why:?} ({id})"),
        });
        words.collect()
    }
}

fn new(name: &str, operator: Option<&str>) -> Result<Server, Error> {
    Server::new(NewServer {
        name: name.to_owned(),
        minecraft: "1.21.1".to_owned(),
        loader: None,
        memory_mb: None,
        port: 25570,
        operator: operator.map(str::to_owned),
    })
}

#[tokio::test]
async fn a_save_keeps_every_key_it_doesnt_know() {
    let folder = Folder::new();
    let written = r#"
        format_version = 1
        name = "Friends: at home?"
        icon = "grass"
        memory_mb = 3072
        port = 25570
        pending_op = "Steve"
        [[components]]
        uid = "net.minecraft"
        version = "1.21.4"
        pinned = true
        [[components]]
        uid = "net.fabricmc.fabric-loader"
        version = "0.16.10"
        [backups]
        every = "day"
    "#;
    folder.write("1a2b3c4d/server.toml", written);
    let before = folder.store.get("1a2b3c4d").await.unwrap();
    assert_eq!((&*before.name, before.port), ("Friends: at home?", 25570));
    assert_eq!((before.minecraft(), before.memory()), ("1.21.4", 3072));
    assert_eq!(before.pending_op.as_deref(), Some("Steve"));

    let change = |server: &mut Server| {
        server.name = "Friends".to_owned();
        server.memory_mb = None;
        server.pending_op = None;
    };
    let after = folder.store.update("1a2b3c4d", change).await.unwrap();
    assert_eq!(folder.store.get("1a2b3c4d").await.unwrap(), after);
    assert_eq!(after.memory(), 4096);
    let mut expected: toml::Table = written.parse().unwrap();
    expected.insert("name".to_owned(), "Friends".into());
    expected.remove("memory_mb");
    expected.remove("pending_op");
    let saved: toml::Table = folder.read("1a2b3c4d/server.toml").parse().unwrap();
    assert_eq!(saved, expected);
}

/// A file from before the note has no word of it, and stays that way until the note was shown.
#[tokio::test]
async fn the_join_note_is_remembered_once_it_was_shown() {
    let folder = Folder::new();
    folder.write("00000001/server.toml", PLAIN);
    let file = || folder.read("00000001/server.toml");
    let update = |change: fn(&mut Server)| folder.store.update("00000001", change);
    let before = update(|server| server.port = 25570).await.unwrap();
    assert!(!before.join_note_shown);
    assert!(!file().contains("join_note_shown"), "{}", file());
    update(|server| server.join_note_shown = true)
        .await
        .unwrap();
    assert!(file().contains("\njoin_note_shown = true\n"), "{}", file());
    assert!(folder.store.get("00000001").await.unwrap().join_note_shown);
}

#[tokio::test]
async fn a_bad_value_is_a_missing_one_and_a_bad_name_never_becomes_a_command() {
    let folder = Folder::new();
    let bad = "memory_mb = 0\nport = 70000\npending_op = \"Steve\\nstop\"\n";
    folder.write("00000001/server.toml", &format!("{bad}{PLAIN}"));
    let read = folder.store.get("00000001").await.unwrap();
    assert_eq!((read.memory(), read.port), (2048, 25565));
    assert_eq!(read.pending_op, None);

    for name in ["ab", "seventeen_letters", "Ste ve", "Stev\u{e9}", "a\nstop"] {
        let refused = new("Friends", Some(name)).unwrap_err();
        let words = "Names are 3 to 16 letters, digits or underscores.";
        assert_eq!(refused.sentence(), words, "{name:?}");
    }
    new("Friends", Some("sixteen_letters_")).unwrap();
    assert_eq!(
        new(" ", None).unwrap_err().sentence(),
        "A server needs a name."
    );
}

#[tokio::test]
async fn servers_are_listed_by_name_and_the_unusable_ones_last() {
    let folder = Folder::new();
    assert_eq!(folder.listed().await, [""; 0], "no folder yet");
    folder.write("00000001/server.toml", &PLAIN.replace("Plain", "beta"));
    folder.write("00000002/server.toml", &PLAIN.replace("Plain", "Alpha"));
    // Cut short: still good TOML, with no game left to run.
    folder.write("00000003/server.toml", "name = \"Pla\"\n");
    folder.write("00000003/server.toml.bak", PLAIN);
    folder.write("00000004/server.toml", "name = ");
    folder.write("00000005/server.toml", "format_version = 2\n");
    folder.write(".new/server.toml", PLAIN);
    folder.write("no-server/world/level.dat", "");
    let listed = [
        "Alpha (00000002)",
        "beta (00000001)",
        "Plain (00000003)",
        "Damaged (00000004)",
        "NewerVersion (00000005)",
    ];
    assert_eq!(folder.listed().await, listed);
    let newer = folder.store.update("00000005", |_| {}).await.unwrap_err();
    let words = "A newer version of Prism Rust made this server.";
    assert_eq!(newer.sentence(), words);
    assert_eq!(folder.read("00000005/server.toml"), "format_version = 2\n");
}

#[tokio::test]
async fn a_server_is_there_whole_or_not_at_all() {
    let folder = Folder::new();
    folder.write(".new/half-a-jar", "from a launcher that was stopped");
    let failing = |_: Server, staged: PathBuf| async move {
        assert!(!staged.join("half-a-jar").exists());
        fs::write(staged.join("server.jar"), "jar").unwrap();
        Err(Error::new(ErrorKind::Offline, "the rest"))
    };
    let server = new("CON: a/b", Some("Steve")).unwrap();
    let failed = folder.store.create(server.clone(), failing).await;
    assert_eq!(failed.unwrap_err().kind(), ErrorKind::Offline);
    assert_eq!(folder.folders(), [""; 0]);

    let store = folder.store.clone();
    let filling = |server: Server, staged: PathBuf| async move {
        assert_eq!(store.list().await.unwrap(), [], "not yet");
        fs::write(staged.join("server.jar"), server.id).unwrap();
        Ok(())
    };
    let made = folder.store.create(server, filling).await.unwrap();
    let is_hex = |letter: char| matches!(letter, '0'..='9' | 'a'..='f');
    assert!(
        made.id.len() == 8 && made.id.chars().all(is_hex),
        "{}",
        made.id
    );
    assert_eq!(folder.folders(), [made.id.as_str()]);
    assert_eq!(folder.read(&format!("{}/server.jar", made.id)), made.id);
    assert_eq!(folder.store.get(&made.id).await.unwrap(), made);
    let expected: toml::Table = r#"
        format_version = 1
        name = "CON: a/b"
        port = 25570
        pending_op = "Steve"
        components = [{ uid = "net.minecraft", version = "1.21.1" }]
    "#
    .parse()
    .unwrap();
    let file = folder.read(&format!("{}/server.toml", made.id));
    assert_eq!(file.parse::<toml::Table>().unwrap(), expected);
}

#[tokio::test]
async fn settings_change_together_and_the_port_in_both_files() {
    let folder = Folder::new();
    folder.write("00000001/server.toml", PLAIN);
    folder.write("00000001/server.properties", "#mine\nmotd=x\nother=1\n");
    let change = |pairs: &[(&str, &str)]| {
        let pairs = pairs
            .iter()
            .map(|(key, value)| ((*key).into(), (*value).into()));
        folder.store.change_properties("00000001", pairs.collect())
    };
    change(&[("motd", "a:b"), ("server-port", "25571")])
        .await
        .unwrap();
    let written = "#mine\nmotd=a\\:b\nother=1\nserver-port=25571\n";
    assert_eq!(folder.read("00000001/server.properties"), written);
    assert_eq!(folder.store.get("00000001").await.unwrap().port, 25571);

    let refused = change(&[("motd", "new"), ("view-distance", "99")]).await;
    assert_eq!(refused.unwrap_err().kind(), ErrorKind::Invalid);
    assert_eq!(folder.read("00000001/server.properties"), written);
}

#[tokio::test]
async fn the_eula_is_accepted_as_the_server_reads_it_and_only_when_asked() {
    let folder = Folder::new();
    folder.write("00000001/server.toml", PLAIN);
    let accepted = async || is_eula_accepted(&folder.store, "00000001").await.unwrap();
    assert!(!accepted().await, "no file yet");
    for (text, wanted) in [
        ("eula=false\n", false),
        ("eula=true\n", true),
        ("eula = TRUE\n", true),
        ("eula:true", true),
        ("eula true", true),
        ("eula=true\neula=false\n", false),
        ("eula=false\neula=true\n", true),
        ("#eula=true\n", false),
        ("eula=true \n", false),
        ("eula=yes\n", false),
        ("", false),
    ] {
        folder.write("00000001/eula.txt", text);
        assert_eq!(accepted().await, wanted, "{text:?}");
        assert_eq!(folder.read("00000001/eula.txt"), text, "only read");
    }

    let link = "#By changing the setting below to TRUE you agree (https://aka.ms/MinecraftEULA).\n";
    folder.write("00000001/eula.txt", &format!("{link}eula=false\n"));
    accept_eula(&folder.store, "00000001").await.unwrap();
    assert!(accepted().await);
    assert_eq!(
        folder.read("00000001/eula.txt"),
        format!("{link}eula=true\n")
    );
    accept_eula(&folder.store, "00000002").await.unwrap_err();
    assert_eq!(folder.folders(), ["00000001"]);
}

#[tokio::test]
async fn delete_takes_the_world_too_and_nothing_else() {
    let folder = Folder::new();
    folder.write("00000001/server.toml", PLAIN);
    folder.write("00000001/world/level.dat", "world");
    folder.write("00000002/server.toml", PLAIN);
    folder.write("no-server/world/level.dat", "");
    folder.store.delete("00000001").await.unwrap();
    assert_eq!(folder.folders(), ["00000002", "no-server"]);

    fs::write(folder.dir.path().join(FILE), PLAIN).unwrap();
    for id in [
        "00000001",
        "no-server",
        "..",
        ".",
        "",
        "../servers/00000002",
        "/",
    ] {
        let refused = folder.store.delete(id).await.unwrap_err();
        let words = format!("There is no server with the id {id}.");
        assert_eq!(refused.sentence(), words);
    }
    assert_eq!(folder.folders(), ["00000002", "no-server"]);
}

#[cfg(unix)]
#[tokio::test]
async fn delete_doesnt_follow_a_link_out_of_the_folder() {
    let folder = Folder::new();
    folder.write("00000001/server.toml", PLAIN);
    let elsewhere = tempfile::tempdir().unwrap();
    fs::write(elsewhere.path().join(FILE), PLAIN).unwrap();
    fs::write(elsewhere.path().join("photo.jpg"), "mine").unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), folder.store.folder("linked")).unwrap();
    folder.store.delete("linked").await.unwrap();
    assert_eq!(folder.folders(), ["00000001"]);
    assert!(elsewhere.path().join("photo.jpg").exists());
}

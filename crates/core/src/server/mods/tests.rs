//! Jars and packs made here, a stand-in for Modrinth on this computer, and no server that starts.

use std::fs;
use std::io::{Cursor, Write as _};
use std::time::Duration;

use serde_json::json;
use tokio::runtime::Handle;
use wiremock::matchers::path as at;
use wiremock::{Mock, MockServer, ResponseTemplate};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::*;
use crate::build_info::user_agent;
use crate::endpoints::Endpoints;
use crate::loader::LoaderKind;
use crate::mods::{Added, Allow, Question};
use crate::net::client::ClientOptions;
use crate::server::{NewServer, ServerStore};
use crate::task::spawn_job;

const VERSIONS: &str = include_str!("../../../tests/fixtures/version_manifest_v2.json");
const VERSIONS_PLACE: &str = "/piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const FOR_THE_WINDOW: &str = r#"{"id": "zoom", "name": "Zoom", "environment": "client"}"#;
const FOR_BOTH: &str = r#"{"id": "api", "name": "API", "environment": "*"}"#;

fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// A data folder, a server's folder in it, and a stand-in for the services.
struct Desk {
    services: MockServer,
    dir: tempfile::TempDir,
    paths: DataPaths,
}

impl Desk {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(dir.path().join("data"))).unwrap();
        paths.ensure().unwrap();
        let desk = Self {
            services: MockServer::start().await,
            dir,
            paths,
        };
        desk.serve(VERSIONS_PLACE, VERSIONS.as_bytes()).await;
        desk
    }

    async fn serve(&self, place: &str, bytes: &[u8]) {
        let answer = ResponseTemplate::new(200).set_body_bytes(bytes);
        let mock = Mock::given(at(place)).respond_with(answer);
        mock.mount(&self.services).await;
    }

    /// Modrinth knows these files, each with where it runs.
    async fn modrinth_knows(&self, files: &[(&[u8], &str)]) {
        let known = files.iter().map(|(bytes, environment)| {
            let hash = Hash::Sha512(Sha512::digest(bytes).into()).to_string();
            (hash, json!({"id": "AAAA", "environment": environment}))
        });
        let known = serde_json::Value::Object(known.collect()).to_string();
        self.serve("/api.modrinth.com/v2/version_files", known.as_bytes())
            .await;
    }

    async fn asked_for(&self, place: &str) -> bool {
        let asked = self.services.received_requests().await.unwrap();
        asked
            .iter()
            .any(|request| request.url.path().contains(place))
    }

    fn client(&self) -> Client {
        let endpoints = Endpoints::mock(&self.services.uri()).unwrap();
        let options = ClientOptions {
            retry_delays: vec![Duration::from_millis(1); 3],
            ..ClientOptions::default()
        };
        Client::new(endpoints, &user_agent(None), options).unwrap()
    }

    fn folder(&self) -> PathBuf {
        self.dir.path().join("server")
    }

    /// Everything in the new server's folder, as `path: text`.
    fn made(&self) -> Vec<String> {
        fn look(folder: &Path, inside: &str, found: &mut Vec<String>) {
            for one in fs::read_dir(folder).unwrap() {
                let one = one.unwrap();
                let name = format!("{inside}{}", one.file_name().to_str().unwrap());
                if one.path().is_dir() {
                    look(&one.path(), &format!("{name}/"), found);
                } else if !name.ends_with(".bak") {
                    let text = fs::read(one.path()).unwrap();
                    let text = String::from_utf8(text).unwrap_or_else(|_| "a jar".to_owned());
                    found.push(format!("{name}: {text}"));
                }
            }
        }
        let mut found = Vec::new();
        look(&self.folder(), "", &mut found);
        found.sort();
        found
    }

    async fn fill(&self, source: Source, server: Server) -> Result<Notes, Error> {
        let (client, folder) = (self.client(), self.folder());
        fs::create_dir_all(&folder).unwrap();
        let options = DownloadOptions {
            retry_delays: Vec::new(),
            ..DownloadOptions::new(&self.paths, 1)
        };
        let job = spawn_job(&Handle::current(), move |ctx| async move {
            fill(&source, &server, &folder, &client, options, &ctx).await
        });
        job.wait().await
    }

    /// With the manifest's files, whose text is what they hold.
    fn pack(
        &self,
        loader: (&str, &str),
        files: &serde_json::Value,
        inside: &[(&str, &str)],
    ) -> PathBuf {
        self.pack_for("1.21.1", loader, files, inside)
    }

    fn pack_for(
        &self,
        minecraft: &str,
        loader: (&str, &str),
        files: &serde_json::Value,
        inside: &[(&str, &str)],
    ) -> PathBuf {
        let index = json!({
            "formatVersion": 1, "game": "minecraft", "versionId": "1", "name": "Mountains",
            "files": files, "dependencies": {"minecraft": minecraft, loader.0: loader.1},
        });
        let index = index.to_string();
        let mut all = vec![("modrinth.index.json", &*index)];
        all.extend(inside);
        let file = self.dir.path().join("mountains.mrpack");
        fs::write(&file, zip(&all)).unwrap();
        file
    }

    async fn read_pack(&self, file: PathBuf) -> Result<ServerPack, String> {
        let read = read_pack(file, &self.client(), &self.paths).await;
        read.map_err(|err| err.sentence().to_owned())
    }
}

/// A file of a pack's index. It holds its own path.
fn listed(path: &str, server: Option<&str>) -> serde_json::Value {
    let hash = Hash::Sha512(Sha512::digest(path.as_bytes()).into()).to_string();
    let mut file = json!({
        "path": path, "hashes": {"sha512": hash, "sha1": ""}, "fileSize": path.len(),
        "downloads": [format!("https://cdn.modrinth.com/data/{}", path.replace('/', "-"))],
    });
    if let Some(server) = server {
        file["env"] = json!({"client": "required", "server": server});
    }
    file
}

fn server(kind: LoaderKind) -> Server {
    server_for("1.21.1", kind)
}

fn server_for(minecraft: &str, kind: LoaderKind) -> Server {
    let new = NewServer {
        name: "Friends".to_owned(),
        minecraft: minecraft.to_owned(),
        loader: Some((kind, "0.30.1".to_owned())),
        memory_mb: None,
        port: 25565,
        operator: None,
    };
    Server::new(new).unwrap()
}

fn left_out(notes: &Notes) -> Vec<String> {
    let all = notes.left_out.iter();
    all.map(|one| format!("{}: {}", one.file, one.why.text()))
        .collect()
}

#[test]
fn modrinths_word_for_where_a_mod_runs() {
    let says = |environment: Option<&str>| {
        let version = Version {
            environment: environment.map(str::to_owned),
            ..Version::default()
        };
        said_by_modrinth(Some(&version))
    };
    for leaves_out in [
        "client_only",
        "singleplayer_only",
        "client_only_server_optional",
    ] {
        assert_eq!(says(Some(leaves_out)), ServerSide::No, "{leaves_out}");
    }
    for keeps in [
        "client_and_server",
        "server_only",
        "dedicated_server_only",
        "server_only_client_optional",
        "client_or_server",
        "client_or_server_prefers_both",
        "a word of next year",
    ] {
        assert_eq!(says(Some(keeps)), ServerSide::Yes, "{keeps}");
    }
    for says_nothing in [says(None), says(Some("unknown")), said_by_modrinth(None)] {
        assert_eq!(says_nothing, ServerSide::Unknown);
    }
}

#[test]
fn a_jars_word_counts_when_modrinth_has_none() {
    let dir = tempfile::tempdir().unwrap();
    let jar = dir.path().join("some.jar");
    let side = |files: &[(&str, &str)], accepted: &[&str], modrinths| {
        fs::write(&jar, zip(files)).unwrap();
        server_side(&jar, accepted, modrinths).unwrap()
    };
    let (fabric, quilt) = (&["fabric"][..], &["quilt", "fabric"][..]);
    for (environment, expected) in [
        (r#""environment": "client""#, ServerSide::No),
        (r#""environment": "server""#, ServerSide::Yes),
        (r#""environment": "*""#, ServerSide::Yes),
        (r#""id": "zoom""#, ServerSide::Yes),
        (
            "\"description\": \"two\nlines\", \"environment\": \"client\"",
            ServerSide::No,
        ),
        ("no JSON", ServerSide::Unknown),
    ] {
        let text = format!("{{{environment}}}");
        let own = side(&[("fabric.mod.json", &text)], fabric, None);
        assert_eq!(own, expected, "{environment}");
    }
    // Quilt has a file of its own, and reads Fabric's when that is missing.
    let quilts = r#"{"minecraft": {"environment": "client"}}"#;
    let both = [("fabric.mod.json", FOR_BOTH), ("quilt.mod.json", quilts)];
    assert_eq!(side(&both, quilt, None), ServerSide::No);
    assert_eq!(side(&both, fabric, None), ServerSide::Yes);
    let fabrics = [("fabric.mod.json", FOR_THE_WINDOW)];
    assert_eq!(side(&fabrics, quilt, None), ServerSide::No);
    // Forge's hints don't count, and a jar can say nothing at all.
    let forges = [("META-INF/mods.toml", "clientSideOnly = true")];
    assert_eq!(side(&forges, &["forge"], None), ServerSide::Unknown);
    assert_eq!(side(&[("A.class", "")], fabric, None), ServerSide::Unknown);

    let modrinths = Version {
        environment: Some("client_and_server".to_owned()),
        ..Version::default()
    };
    assert_eq!(side(&fabrics, fabric, Some(&modrinths)), ServerSide::Yes);
}

#[tokio::test]
async fn an_installations_mods_are_copied_when_they_may_run_on_a_server() {
    let desk = Desk::new().await;
    let game = desk.dir.path().join("game");
    // It says of itself that it runs anywhere, and Modrinth knows better.
    let shaders = zip(&[(
        "fabric.mod.json",
        r#"{"id": "shaders", "environment": "*"}"#,
    )]);
    let api = zip(&[("fabric.mod.json", FOR_BOTH)]);
    let zoom = zip(&[("fabric.mod.json", FOR_THE_WINDOW)]);
    let silent = zip(&[("A.class", "")]);
    let forges = zip(&[("META-INF/mods.toml", "")]);
    fs::create_dir_all(game.join("mods")).unwrap();
    let all = [
        ("shaders.jar", &shaders),
        ("api.jar", &api),
        ("zoom.jar", &zoom),
        ("silent.jar", &silent),
        ("wires.jar", &forges),
        ("off.jar.disabled", &api),
        ("notes.txt", &silent),
    ];
    for (name, bytes) in all {
        fs::write(game.join("mods").join(name), bytes).unwrap();
    }
    let known = [(&*shaders, "client_only"), (&*api, "client_and_server")];
    desk.modrinth_knows(&known).await;
    let modrinth = Arc::new(Modrinth::new(desk.client(), &desk.paths));
    let source = Source::Installation {
        game_folder: game.clone(),
        modrinth,
    };
    let notes = desk.fill(source, server(LoaderKind::Fabric)).await.unwrap();
    assert_eq!(
        desk.made(),
        ["mods/api.jar: a jar", "mods/silent.jar: a jar"]
    );
    assert_eq!(fs::read(desk.folder().join("mods/api.jar")).unwrap(), api);
    assert_eq!(
        left_out(&notes),
        [
            "wires.jar: Made for Forge",
            "shaders.jar: Only for the game window, says Modrinth",
            "zoom.jar: Only for the game window, says the mod",
        ]
    );
    assert_eq!(notes.unsure, ["silent.jar"]);
    assert_eq!(
        Notes::unsure_text("silent.jar"),
        "Prism Rust couldn't tell if silent.jar works on a server"
    );
    // Copies, so all of it is where it was.
    for (name, bytes) in all {
        assert_eq!(
            &fs::read(game.join("mods").join(name)).unwrap(),
            bytes,
            "{name}"
        );
    }
}

/// NeoForge for 1.20.1 is still Forge under another name, and takes its mods.
#[tokio::test]
async fn a_forge_mods_own_hints_leave_it_on_the_server_with_a_note() {
    let desk = Desk::new().await;
    let game = desk.dir.path().join("game");
    let about = |id: &str| {
        format!(
            "modLoader = \"javafml\"\nloaderVersion = \"[47,)\"\nclientSideOnly = true\n\
             [[mods]]\nmodId = \"{id}\"\nversion = \"1\"\n\
             [[dependencies.{id}]]\nmodId = \"minecraft\"\nside = \"CLIENT\"\n"
        )
    };
    let forges = |id: &str| zip(&[("META-INF/mods.toml", &about(id))]);
    let (hints, known, for_both) = (forges("hints"), forges("known"), forges("both"));
    let fabrics = zip(&[("fabric.mod.json", FOR_BOTH)]);
    fs::create_dir_all(game.join("mods")).unwrap();
    for (name, bytes) in [
        ("hints.jar", &hints),
        ("known.jar", &known),
        ("both.jar", &for_both),
        ("fabrics.jar", &fabrics),
    ] {
        fs::write(game.join("mods").join(name), bytes).unwrap();
    }
    let modrinths = [(&*known, "client_only"), (&*for_both, "client_and_server")];
    desk.modrinth_knows(&modrinths).await;
    let source = || Source::Installation {
        game_folder: game.clone(),
        modrinth: Arc::new(Modrinth::new(desk.client(), &desk.paths)),
    };
    let neoforge = server_for("1.20.1", LoaderKind::NeoForge);
    for server in [server_for("1.20.1", LoaderKind::Forge), neoforge] {
        let notes = desk.fill(source(), server).await.unwrap();
        assert_eq!(
            desk.made(),
            ["mods/both.jar: a jar", "mods/hints.jar: a jar"]
        );
        assert_eq!(notes.unsure, ["hints.jar"]);
        assert_eq!(
            left_out(&notes),
            [
                "fabrics.jar: Made for Fabric",
                "known.jar: Only for the game window, says Modrinth",
            ]
        );
        fs::remove_dir_all(desk.folder()).unwrap();
    }
}

#[tokio::test]
async fn a_server_isnt_filled_by_guesses_when_modrinth_is_away() {
    let desk = Desk::new().await;
    let game = desk.dir.path().join("game");
    fs::create_dir_all(game.join("mods")).unwrap();
    fs::write(
        game.join("mods/api.jar"),
        zip(&[("fabric.mod.json", FOR_BOTH)]),
    )
    .unwrap();
    let modrinth = Arc::new(Modrinth::new(desk.client(), &desk.paths));
    let source = Source::Installation {
        game_folder: game,
        modrinth,
    };
    desk.fill(source, server(LoaderKind::Fabric))
        .await
        .unwrap_err();
    assert_eq!(desk.made(), [""; 0]);
}

#[tokio::test]
async fn a_packs_files_for_a_server_go_into_its_folder() {
    let desk = Desk::new().await;
    let files = json!([
        listed("mods/api.jar", None),
        listed("mods/lamps.jar", Some("required")),
        listed("mods/shaders.jar", Some("unsupported")),
        listed("mods/map.jar", Some("optional")),
        listed("mods/chat.jar", Some("optional")),
        listed("ops.json", None),
    ]);
    for path in ["mods/api.jar", "mods/lamps.jar", "mods/map.jar"] {
        let place = format!("/cdn.modrinth.com/data/{}", path.replace('/', "-"));
        desk.serve(&place, path.as_bytes()).await;
    }
    let inside = [
        ("overrides/config/a.toml", "both"),
        ("overrides/config/b.toml", "both"),
        ("overrides/options.txt", "the window's"),
        (
            "overrides/server.properties",
            "motd=Hi\nonline-mode=false\nenable-rcon=true\n",
        ),
        ("overrides/eula.txt", "eula=true"),
        ("server-overrides/config/b.toml", "the server's"),
        ("server-overrides/Whitelist.json", "[]"),
        ("client-overrides/config/a.toml", "the window's"),
    ];
    let pack = desk.pack(("fabric-loader", "0.30.1"), &files, &inside);
    let pack = desk.read_pack(pack).await.unwrap();
    let names = |files: &[crate::modplatform::modrinth::PackFile]| {
        files
            .iter()
            .map(|file| file.path.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&pack.plan.files), ["mods/api.jar", "mods/lamps.jar"]);
    // Nobody has chosen one of these yet.
    assert_eq!(
        names(&pack.plan.optional),
        ["mods/map.jar", "mods/chat.jar"]
    );

    let choices = Choices {
        optional: vec!["mods/map.jar".to_owned()],
        hosts: Vec::new(),
    };
    let filled = desk.fill(Source::Pack(pack, choices), server(LoaderKind::Fabric));
    let notes = filled.await.unwrap();
    assert_eq!(
        desk.made(),
        [
            "config/a.toml: both",
            "config/b.toml: the server's",
            "mods/api.jar: mods/api.jar",
            "mods/lamps.jar: mods/lamps.jar",
            "mods/map.jar: mods/map.jar",
            "options.txt: the window's",
            "server.properties: motd=Hi\nonline-mode=true\nenable-rcon=false\n",
        ]
    );
    assert_eq!(
        left_out(&notes),
        [
            "shaders.jar: Only for the game window, says the modpack",
            "ops.json: Yours to decide, not the modpack's",
            "eula.txt: Yours to decide, not the modpack's",
            "Whitelist.json: Yours to decide, not the modpack's",
        ]
    );
    assert_eq!(notes.unsure, [""; 0]);
}

#[tokio::test]
async fn a_packs_own_jars_go_by_what_they_say() {
    let desk = Desk::new().await;
    let index = desk.pack(("quilt-loader", "0.30.1"), &json!([]), &[]);
    // The jars' bytes are no text, so this pack is put together here.
    let mut pack = ZipWriter::new_append(Cursor::new(fs::read(&index).unwrap())).unwrap();
    let zoom = zip(&[("fabric.mod.json", FOR_THE_WINDOW)]);
    let api = zip(&[("fabric.mod.json", FOR_BOTH)]);
    let silent = zip(&[("A.class", "")]);
    for (name, bytes) in [
        ("overrides/mods/zoom.jar", &zoom),
        ("overrides/mods/api.jar", &api),
        ("overrides/mods/silent.jar", &silent),
        ("overrides/mods/kept.jar", &zoom),
        // On purpose, whatever the jar says.
        ("server-overrides/mods/kept.jar", &zoom),
    ] {
        pack.start_file(name, SimpleFileOptions::default()).unwrap();
        pack.write_all(bytes).unwrap();
    }
    fs::write(&index, pack.finish().unwrap().into_inner()).unwrap();
    let pack = desk.read_pack(index).await.unwrap();
    let filled = desk.fill(
        Source::Pack(pack, Choices::default()),
        server(LoaderKind::Quilt),
    );
    let notes = filled.await.unwrap();
    assert_eq!(
        desk.made(),
        [
            "mods/api.jar: a jar",
            "mods/kept.jar: a jar",
            "mods/silent.jar: a jar",
        ]
    );
    let words = "zoom.jar: Only for the game window, says the mod";
    assert_eq!(left_out(&notes), [words]);
    assert_eq!(notes.unsure, ["silent.jar"]);
}

#[tokio::test]
async fn a_pack_that_no_server_can_be_made_of_is_refused_before_a_download() {
    let desk = Desk::new().await;
    let files = json!([listed("mods/api.jar", None)]);
    for (minecraft, loader, words) in [
        (
            "1.16.5",
            ("neoforge", "36.2.34"),
            "This version of Prism Rust can't make NeoForge servers for Minecraft 1.16.5 yet.",
        ),
        (
            "1.21.1",
            ("fabric-loader", "0.11.7"),
            "Fabric servers need Fabric Loader 0.12 or newer. Pick a newer loader version.",
        ),
    ] {
        let pack = desk.pack_for(minecraft, loader, &files, &[]);
        assert_eq!(desk.read_pack(pack).await.unwrap_err(), words);
    }
    for path in [
        "server-overrides/../../out.txt",
        "overrides/mods/../../out.txt",
    ] {
        let pack = desk.pack(("fabric-loader", "0.30.1"), &files, &[(path, "out")]);
        let words = format!(
            "This modpack tries to write outside its folder ({path}). Nothing was installed."
        );
        assert_eq!(desk.read_pack(pack).await.unwrap_err(), words);
    }
    let out = json!([listed("../out.jar", Some("required"))]);
    let pack = desk.pack(("fabric-loader", "0.30.1"), &out, &[]);
    let words =
        "This modpack tries to write outside its folder (../out.jar). Nothing was installed.";
    assert_eq!(desk.read_pack(pack).await.unwrap_err(), words);
    assert!(!desk.asked_for("cdn.modrinth.com").await);
}

#[tokio::test]
async fn a_servers_mods_are_listed_switched_removed_and_added() {
    let desk = Desk::new().await;
    let store = ServerStore::new(&desk.paths);
    let made = store.create(server(LoaderKind::Fabric), |_, _| async { Ok(()) });
    let id = made.await.unwrap().id;
    let listed = async |modrinth: Option<&Modrinth>| {
        let mods = store.mods(&id, modrinth).await.unwrap();
        let words = mods
            .iter()
            .map(|one| format!("{} {:?}", one.info.file_name, one.side));
        words.collect::<Vec<_>>()
    };
    assert_eq!(listed(None).await, [""; 0]);

    let new = |name: &str, text: &str| {
        let file = desk.dir.path().join(name);
        fs::write(&file, zip(&[("fabric.mod.json", text)])).unwrap();
        file
    };
    let add = async |file: &Path, allow| store.add_mod(&id, file, allow).await.unwrap();
    let api = new("api-1.jar", FOR_BOTH);
    assert_eq!(
        add(&api, Allow::default()).await,
        Added::Done("api-1.jar".to_owned())
    );
    let zoom = new("zoom.jar", FOR_THE_WINDOW);
    add(&zoom, Allow::default()).await;
    assert_eq!(listed(None).await, ["api-1.jar Yes", "zoom.jar No"]);
    desk.modrinth_knows(&[(&fs::read(&api).unwrap(), "client_only")])
        .await;
    let modrinth = Modrinth::new(desk.client(), &desk.paths);
    assert_eq!(
        listed(Some(&modrinth)).await,
        ["api-1.jar No", "zoom.jar No"]
    );

    // Another version of a mod that is there.
    let newer = new("api-2.jar", FOR_BOTH);
    let asks = Question::Replace {
        name: "API".to_owned(),
        old: vec!["api-1.jar".to_owned()],
        new: "api-2.jar".to_owned(),
    };
    assert_eq!(add(&newer, Allow::default()).await, Added::Ask(asks));
    let replace = Allow {
        replace: true,
        misfit: false,
    };
    add(&newer, replace).await;
    assert_eq!(listed(None).await, ["api-2.jar Yes", "zoom.jar No"]);
    let forges = desk.dir.path().join("wires.jar");
    fs::write(&forges, zip(&[("META-INF/mods.toml", "")])).unwrap();
    let asks = Question::Misfit {
        made_for: vec!["forge"],
        loader: Some(LoaderKind::Fabric),
    };
    assert_eq!(add(&forges, Allow::default()).await, Added::Ask(asks));

    let off = store.switch_mod(&id, "zoom.jar", false).await.unwrap();
    assert_eq!(off, "zoom.jar.disabled");
    assert_eq!(
        listed(None).await,
        ["api-2.jar Yes", "zoom.jar.disabled No"]
    );
    store.switch_mod(&id, &off, true).await.unwrap();
    store.remove_mod(&id, "zoom.jar").await.unwrap();
    assert_eq!(listed(None).await, ["api-2.jar Yes"]);
    for file in ["zoom.jar", "../server.toml", "../mods/api-2.jar"] {
        let refused = store.remove_mod(&id, file).await.unwrap_err();
        let words = format!("There is no mod file {file} on this server.");
        assert_eq!(refused.sentence(), words);
    }
}

#[cfg(test)]
#[cfg(unix)]
#[tokio::test]
async fn a_running_servers_mods_stay_as_they_are() {
    use crate::server::{ServerCommand, spawn};
    let desk = Desk::new().await;
    let store = ServerStore::new(&desk.paths);
    let made = store.create(server(LoaderKind::Fabric), |_, _| async { Ok(()) });
    let made = made.await.unwrap();
    let mods = store.folder(&made.id).join("mods");
    fs::create_dir_all(&mods).unwrap();
    fs::write(mods.join("api.jar"), zip(&[])).unwrap();
    let command = ServerCommand {
        program: PathBuf::from("/bin/sh"),
        args: vec!["-c".to_owned(), "read -r line".to_owned()],
        cwd: store.folder(&made.id),
    };
    let running = spawn(&command, &made, &store).unwrap();
    let switched = store.switch_mod(&made.id, "api.jar", false).await;
    let removed = store.remove_mod(&made.id, "api.jar").await;
    running.stop();
    running.wait().await;
    let words = "Stop the server before changing its mods.";
    assert_eq!(switched.unwrap_err().sentence(), words);
    assert_eq!(removed.unwrap_err().sentence(), words);
    assert!(mods.join("api.jar").exists());
    store.remove_mod(&made.id, "api.jar").await.unwrap();
}

//! Against a stand-in for Modrinth on this computer, with mods made here.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Write as _};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use sha2::{Digest, Sha512};
use tempfile::TempDir;
use tokio::runtime::Handle;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, ResponseTemplate};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::*;
use crate::build_info::user_agent;
use crate::endpoints::Endpoints;
use crate::error::{Error, ErrorKind};
use crate::installation::{Installation, InstallationStore};
use crate::loader::{LoaderKind, accepted_mod_loaders};
use crate::mods::{ModStore, accepted_loaders};
use crate::net::client::{Client, ClientOptions};
use crate::net::download::{DownloadOptions, Hash};
use crate::paths::DataPaths;
use crate::task::Stage;

mod updates;

const RELEASE: &str = "release";
const FABRIC: &str = "Minecraft 1.21.1 with Fabric";

/// What the stand-in has.
#[derive(Default)]
struct Shelf {
    projects: Vec<Value>,
    versions: Vec<Value>,
    /// By their path on the server.
    files: BTreeMap<String, ResponseTemplate>,
    /// Said to every search, with its ETag.
    search: Option<(&'static str, Value)>,
    refuses: Option<u16>,
}

impl Shelf {
    fn answer(&self, request: &Request) -> ResponseTemplate {
        if let Some(status) = self.refuses {
            return ResponseTemplate::new(status);
        }
        let path = request.url.path();
        let Some(call) = path.strip_prefix("/api.modrinth.com/v2/") else {
            let file = self.files.get(path).cloned();
            return file.unwrap_or(ResponseTemplate::new(404));
        };
        let listed = |name: &str| -> Vec<String> {
            let mut pairs = request.url.query_pairs();
            let found = pairs.find(|(key, _)| key == name);
            found.map_or_else(Vec::new, |(_, value)| serde_json::from_str(&value).unwrap())
        };
        let has = |version: &Value, key: &str, asked: &[String]| {
            let own = version[key].as_array().unwrap();
            own.iter().any(|one| asked.iter().any(|asked| one == asked))
        };
        let found = match call.split('/').collect::<Vec<_>>()[..] {
            ["search"] => {
                let (etag, page) = self.search.as_ref().unwrap();
                let known = request.headers.get("if-none-match");
                if known.is_some_and(|known| known == etag) {
                    return ResponseTemplate::new(304);
                }
                return ResponseTemplate::new(200)
                    .insert_header("etag", *etag)
                    .set_body_json(page);
            }
            ["project", id] => {
                let mut projects = self.projects.iter();
                projects
                    .find(|one| one["id"] == id || one["slug"] == id)
                    .cloned()
            }
            ["project", id, "version"] => {
                let (loaders, games) = (listed("loaders"), listed("game_versions"));
                let fitting = self.versions.iter().filter(|one| {
                    one["project_id"] == id
                        && has(one, "loaders", &loaders)
                        && has(one, "game_versions", &games)
                });
                Some(fitting.cloned().collect())
            }
            ["versions"] => {
                let ids = listed("ids");
                let asked = self.versions.iter();
                let asked = asked.filter(|one| ids.iter().any(|id| one["id"] == *id));
                Some(asked.cloned().collect())
            }
            ["version_files"] => {
                let body: Value = request.body_json().unwrap();
                assert_eq!(body["algorithm"], "sha512");
                let mut found = serde_json::Map::new();
                for hash in body["hashes"].as_array().unwrap() {
                    let of_file = |one: &&Value| one["files"][0]["hashes"]["sha512"] == *hash;
                    if let Some(version) = self.versions.iter().find(of_file) {
                        let hash = hash.as_str().unwrap().to_owned();
                        found.insert(hash, version.clone());
                    }
                }
                Some(Value::Object(found))
            }
            ["version_files", "update"] => {
                let body: Value = request.body_json().unwrap();
                assert_eq!(body["algorithm"], "sha512");
                let asked = |key: &str| -> Vec<String> {
                    serde_json::from_value(body[key].clone()).unwrap()
                };
                let (loaders, games) = (asked("loaders"), asked("game_versions"));
                let types = asked("version_types");
                let mut found = serde_json::Map::new();
                for hash in asked("hashes") {
                    let of_file = |one: &&Value| one["files"][0]["hashes"]["sha512"] == *hash;
                    let Some(own) = self.versions.iter().find(of_file) else {
                        continue;
                    };
                    // The last one that was put on the shelf is the newest.
                    let newest = self.versions.iter().rfind(|one| {
                        one["project_id"] == own["project_id"]
                            && has(one, "loaders", &loaders)
                            && has(one, "game_versions", &games)
                            && types.iter().any(|kind| one["version_type"] == *kind)
                    });
                    if let Some(newest) = newest {
                        found.insert(hash, newest.clone());
                    }
                }
                Some(Value::Object(found))
            }
            _ => None,
        };
        let answer = found.map(|found| ResponseTemplate::new(200).set_body_json(found));
        answer.unwrap_or(ResponseTemplate::new(404))
    }

    /// A project with this title, called the same in lower case with dashes, and its id.
    fn project(&mut self, title: &str) -> String {
        let slug = title.to_lowercase().replace(' ', "-");
        let id = format!("P-{slug}");
        self.projects
            .push(json!({ "id": id, "slug": slug, "title": title, "project_type": "mod" }));
        id
    }

    /// A version of it for Fabric 1.21.1 that needs these projects, with its file. Its id.
    fn version(&mut self, title: &str, number: &str, kind: &str, needs: &[Value]) -> String {
        let bytes = jar(title, number);
        self.version_with(title, number, kind, needs, bytes)
    }

    fn version_with(
        &mut self,
        title: &str,
        number: &str,
        kind: &str,
        needs: &[Value],
        bytes: Vec<u8>,
    ) -> String {
        let slug = title.to_lowercase().replace(' ', "-");
        let id = format!("V-{slug}-{number}");
        let file = format!("{slug}-{number}.jar");
        let day = self.versions.len() + 10;
        self.versions.push(json!({
            "id": id,
            "project_id": format!("P-{slug}"),
            "version_number": number,
            "version_type": kind,
            "date_published": format!("2026-01-{day}T10:00:00.000000Z"),
            "loaders": ["fabric"],
            "game_versions": ["1.21.1"],
            "dependencies": needs,
            "files": [{
                "url": format!("https://cdn.modrinth.com/data/{file}"),
                "filename": file,
                "primary": true,
                "size": bytes.len(),
                "hashes": { "sha512": sha512(&bytes) },
            }],
        }));
        let answer = ResponseTemplate::new(200).set_body_bytes(bytes);
        self.files.insert(served(&file), answer);
        id
    }

    /// Both, for a mod with one version.
    fn put(&mut self, title: &str, number: &str, needs: &[Value]) -> String {
        self.project(title);
        self.version(title, number, RELEASE, needs)
    }

    fn change(&mut self, version: &str, change: impl FnOnce(&mut Value)) {
        let mut versions = self.versions.iter_mut();
        change(versions.find(|one| one["id"] == version).unwrap());
    }
}

fn served(file: &str) -> String {
    format!("/cdn.modrinth.com/data/{file}")
}

fn sha512(bytes: &[u8]) -> String {
    Hash::Sha512(Sha512::digest(bytes).into()).to_string()
}

/// A Fabric mod whose id is made of its name.
fn jar(name: &str, version: &str) -> Vec<u8> {
    let id = name.to_lowercase().replace(' ', "-");
    let text = json!({ "id": id, "name": name, "version": version }).to_string();
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("fabric.mod.json", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(text.as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}

fn needs(kind: &str, title: &str) -> Value {
    let slug = title.to_lowercase().replace(' ', "-");
    json!({ "project_id": format!("P-{slug}"), "version_id": null, "file_name": null,
        "dependency_type": kind })
}

fn required(title: &str) -> Value {
    needs("required", title)
}

/// An installation in a data folder of its own, and the stand-in.
struct Shop {
    shelf: Arc<Mutex<Shelf>>,
    server: MockServer,
    paths: DataPaths,
    store: Arc<InstallationStore>,
    mods: Arc<ModStore>,
    installer: Arc<ModInstaller>,
    installation: Installation,
    _folder: TempDir,
}

impl Shop {
    async fn new(fill: impl FnOnce(&mut Shelf)) -> Self {
        Self::with(Some(LoaderKind::Fabric), "1.21.1", fill).await
    }

    async fn with(loader: Option<LoaderKind>, game: &str, fill: impl FnOnce(&mut Shelf)) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(folder.path().join("data"))).unwrap();
        paths.ensure().unwrap();
        let mut shelf = Shelf::default();
        fill(&mut shelf);
        let shelf = Arc::new(Mutex::new(shelf));
        let server = MockServer::start().await;
        let answers = Arc::clone(&shelf);
        Mock::given(any())
            .respond_with(move |request: &Request| answers.lock().unwrap().answer(request))
            .mount(&server)
            .await;
        let store = Arc::new(InstallationStore::new(&paths));
        let mods = Arc::new(ModStore::new(Arc::clone(&store)));
        let modrinth = Arc::new(modrinth(&server.uri(), &paths));
        let installer = Arc::new(ModInstaller::new(modrinth, Arc::clone(&mods)));
        let loader = loader.map(|kind| (kind, "1"));
        let made = store.create_with_loader("Survival", game, loader, None);
        Self {
            installation: made.await.unwrap(),
            shelf,
            server,
            paths,
            store,
            mods,
            installer,
            _folder: folder,
        }
    }

    fn folder(&self) -> PathBuf {
        self.mods.folder(&self.installation)
    }

    /// A file in the mods folder.
    fn has(&self, name: &str, bytes: &[u8]) {
        fs::create_dir_all(self.folder()).unwrap();
        fs::write(self.folder().join(name), bytes).unwrap();
    }

    /// Everything in the mods folder, hidden files too.
    fn files(&self) -> Vec<String> {
        names_in(&self.folder())
    }

    async fn plan(&self, project: &str) -> Result<InstallPlan, Error> {
        let plan = self
            .installer
            .plan_install(&self.installation, project, None);
        plan.await
    }

    /// The sentence the player reads.
    async fn refusal(&self, project: &str) -> String {
        self.plan(project).await.unwrap_err().sentence().to_owned()
    }

    fn options(&self) -> DownloadOptions {
        DownloadOptions {
            retry_delays: vec![Duration::from_millis(1); 3],
            ..DownloadOptions::new(&self.paths, 1)
        }
    }

    async fn run(&self, plan: InstallPlan) -> Result<Installed, Error> {
        let job = self
            .installer
            .run_install(plan, self.options(), &Handle::current());
        job.wait().await
    }

    async fn install(&self, project: &str) -> Result<Installed, Error> {
        self.run(self.plan(project).await?).await
    }

    async fn requests(&self, host: &str) -> Vec<Request> {
        let all = self.server.received_requests().await.unwrap();
        let host = format!("/{host}/");
        all.into_iter()
            .filter(|request| request.url.path().starts_with(&host))
            .collect()
    }
}

fn names_in(folder: &std::path::Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn modrinth(server: &str, paths: &DataPaths) -> Modrinth {
    let options = ClientOptions {
        retry_delays: vec![Duration::from_millis(1); 3],
        ..ClientOptions::default()
    };
    let endpoints = Endpoints::mock(server).unwrap();
    let client = Client::new(endpoints, &user_agent(None), options).unwrap();
    Modrinth::new(client, paths)
}

/// Titles and version numbers of what is added.
fn added(plan: &InstallPlan) -> Vec<(&str, &str)> {
    let add = plan.add.iter();
    add.map(|one| (&*one.title, &*one.version.version_number))
        .collect()
}

fn titles(mods: &[PresentMod]) -> Vec<&str> {
    mods.iter().map(|one| &*one.title).collect()
}

fn find(text: &str, loaders: &'static [&'static str], game: &str) -> Search {
    Search {
        kind: Kind::Mod,
        text: text.to_owned(),
        game: Some(game.to_owned()),
        loaders: loaders.to_vec(),
        offset: 0,
    }
}

#[tokio::test]
async fn a_search_is_for_the_installations_loader_and_version() {
    let shop = Shop::new(|shelf| shelf.search = Some(("one", json!({ "hits": [] })))).await;
    let modrinth = shop.installer.modrinth();
    let facets = async |search: Search| {
        modrinth.search(&search).await.unwrap();
        let sent = shop.requests("api.modrinth.com").await.pop().unwrap();
        assert_eq!(sent.headers["user-agent"], *user_agent(None));
        let pairs: BTreeMap<String, String> = sent.url.query_pairs().into_owned().collect();
        (pairs["facets"].clone(), pairs["index"].clone())
    };
    for (loader, game, expected) in [
        (
            LoaderKind::Fabric,
            "1.21.1",
            r#"[["project_type:mod"],["versions:1.21.1"],["categories:fabric"]]"#,
        ),
        (
            LoaderKind::Quilt,
            "1.21.1",
            r#"[["project_type:mod"],["versions:1.21.1"],["categories:quilt","categories:fabric"]]"#,
        ),
        (
            LoaderKind::Forge,
            "1.20.1",
            r#"[["project_type:mod"],["versions:1.20.1"],["categories:forge"]]"#,
        ),
        (
            LoaderKind::NeoForge,
            "1.21.1",
            r#"[["project_type:mod"],["versions:1.21.1"],["categories:neoforge"]]"#,
        ),
        (
            LoaderKind::NeoForge,
            "1.20.1",
            r#"[["project_type:mod"],["versions:1.20.1"],["categories:neoforge","categories:forge"]]"#,
        ),
    ] {
        let search = find("lamps", accepted_mod_loaders(loader, game), game);
        let (sent, order) = facets(search).await;
        assert_eq!((&*sent, &*order), (expected, "relevance"), "{loader:?}");
    }
    let popular = find("  ", &["fabric"], "1.21.1");
    assert_eq!(facets(popular).await.1, "downloads");
    let pack = Search {
        kind: Kind::Modpack,
        game: None,
        ..find("", &[], "")
    };
    assert_eq!(facets(pack).await.0, r#"[["project_type:modpack"]]"#);

    let mut next = find("lamps & wires", &["fabric"], "1.21.1");
    next.offset = 20;
    facets(next).await;
    let sent = shop.requests("api.modrinth.com").await.pop().unwrap();
    assert_eq!(
        sent.url.query(),
        Some(
            "query=lamps+%26+wires&facets=%5B%5B%22project_type%3Amod%22%5D%2C%5B%22versions%3A1.21\
             .1%22%5D%2C%5B%22categories%3Afabric%22%5D%5D&index=relevance&offset=20&limit=20"
        )
    );
}

#[tokio::test]
async fn lists_go_into_the_address_as_json() {
    let shop = Shop::new(|shelf| {
        shelf.put("Lamps", "1", &[]);
    })
    .await;
    let modrinth = shop.installer.modrinth();
    let versions = modrinth.project_versions("P-lamps", &["quilt", "fabric"], &["1.21.1"]);
    assert_eq!(versions.await.unwrap().len(), 1);
    assert_eq!(
        modrinth
            .versions(&["V-lamps-1", "V-x"])
            .await
            .unwrap()
            .len(),
        1
    );
    assert_eq!(modrinth.project("lamps").await.unwrap().title, "Lamps");
    let sent = shop.requests("api.modrinth.com").await;
    let sent: Vec<_> = sent
        .iter()
        .map(|request| match request.url.query() {
            Some(query) => format!("{}?{query}", request.url.path()),
            None => request.url.path().to_owned(),
        })
        .collect();
    assert_eq!(
        sent,
        [
            "/api.modrinth.com/v2/project/P-lamps/version?loaders=%5B%22quilt%22%2C%22fabric%22%5D\
             &game_versions=%5B%221.21.1%22%5D&include_changelog=false",
            "/api.modrinth.com/v2/versions?ids=%5B%22V-lamps-1%22%2C%22V-x%22%5D",
            "/api.modrinth.com/v2/project/lamps",
        ]
    );
}

/// Without the algorithm Modrinth takes every hash for a SHA-1 and finds nothing.
#[tokio::test]
async fn files_are_looked_up_with_the_name_of_the_hash() {
    let server = MockServer::start().await;
    let folder = tempfile::tempdir().unwrap();
    let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
    let modrinth = modrinth(&server.uri(), &paths);
    let answer = ResponseTemplate::new(200).set_body_string("{}");
    Mock::given(any()).respond_with(answer).mount(&server).await;
    let hashes = ["ab".to_owned(), "cd".to_owned()];
    for (algo, name) in [(HashAlgo::Sha1, "sha1"), (HashAlgo::Sha512, "sha512")] {
        modrinth.version_files(&hashes, algo).await.unwrap();
        let types = [VersionType::Release, VersionType::Beta];
        let update =
            modrinth.version_files_update(&hashes, algo, &["quilt", "fabric"], &["1.21.1"], &types);
        update.await.unwrap();
        let mut sent = server.received_requests().await.unwrap();
        let update = sent.pop().unwrap();
        let lookup = sent.pop().unwrap();
        assert_eq!(lookup.url.path(), "/api.modrinth.com/v2/version_files");
        assert_eq!(lookup.headers["content-type"], "application/json");
        assert_eq!(
            lookup.body_json::<Value>().unwrap(),
            json!({ "hashes": ["ab", "cd"], "algorithm": name })
        );
        assert_eq!(
            update.url.path(),
            "/api.modrinth.com/v2/version_files/update"
        );
        assert_eq!(
            update.body_json::<Value>().unwrap(),
            json!({ "hashes": ["ab", "cd"], "algorithm": name, "loaders": ["quilt", "fabric"],
                "game_versions": ["1.21.1"], "version_types": ["release", "beta"] })
        );
    }
    let before = server.received_requests().await.unwrap().len();
    let none = modrinth.version_files(&[], HashAlgo::Sha512).await.unwrap();
    assert!(none.is_empty());
    assert_eq!(server.received_requests().await.unwrap().len(), before);
}

#[tokio::test]
async fn an_unchanged_search_is_answered_from_memory() {
    let page = |title: &str| json!({ "hits": [{ "title": title }], "total_hits": 41 });
    let shop = Shop::new(|shelf| shelf.search = Some(("one", page("Lamps")))).await;
    let modrinth = shop.installer.modrinth();
    let search = async |text: &str| {
        let page = modrinth.search(&find(text, &["fabric"], "1.21.1")).await;
        let page = page.unwrap();
        assert_eq!(page.total_hits, 41);
        page.hits[0].title.clone()
    };
    let known = async || {
        let sent = shop.requests("api.modrinth.com").await.pop().unwrap();
        sent.headers.contains_key("if-none-match")
    };
    assert_eq!(search("lamps").await, "Lamps");
    assert!(!known().await);
    // The stand-in answers a known ETag with a 304 and no body.
    assert_eq!(search("lamps").await, "Lamps");
    assert!(known().await);
    shop.shelf.lock().unwrap().search = Some(("two", page("Wires")));
    assert_eq!(search("lamps").await, "Wires");

    // It remembers fifty, and nothing of them is on the disk.
    for number in 0..50 {
        search(&format!("lamps {number}")).await;
    }
    search("lamps 0").await;
    assert!(known().await);
    search("lamps").await;
    assert!(!known().await);
    assert_eq!(names_in(&shop.paths.meta().join("modrinth")), [""; 0]);
}

#[tokio::test]
async fn a_retired_api_asks_for_a_newer_build() {
    let shop = Shop::new(|shelf| shelf.refuses = Some(410)).await;
    let modrinth = shop.installer.modrinth();
    let old = "This Prism Rust is too old for Modrinth. Get a newer build.";
    let search = find("", &["fabric"], "1.21.1");
    assert_eq!(modrinth.search(&search).await.unwrap_err().sentence(), old);
    assert_eq!(modrinth.project("x").await.unwrap_err().sentence(), old);
    let hashes = ["ab".to_owned()];
    let files = modrinth.version_files(&hashes, HashAlgo::Sha512).await;
    assert_eq!(files.unwrap_err().sentence(), old);

    shop.shelf.lock().unwrap().refuses = None;
    assert_eq!(
        modrinth
            .project("no-such-mod")
            .await
            .unwrap_err()
            .sentence(),
        "Modrinth has nothing called no-such-mod."
    );
}

fn fixture<T: serde::de::DeserializeOwned>(name: &str) -> T {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/modrinth");
    serde_json::from_slice(&fs::read(folder.join(name)).unwrap()).unwrap()
}

/// What Modrinth really said, recorded by `cargo xtask fixtures`.
#[test]
fn recorded_answers_are_read() {
    let page: SearchPage = fixture("search-sodium.json");
    let first = &page.hits[0];
    assert_eq!((&*first.title, &*first.slug), ("Sodium", "sodium"));
    assert_eq!(first.project_id, "AANobbMI");
    assert!(first.downloads > 200_000_000 && !first.author.is_empty());
    assert!(page.total_hits > page.hits.len() as u64);

    let project: Project = fixture("project-sodium-extra.json");
    assert_eq!(
        (&*project.id, &*project.title, &*project.project_type),
        ("PtjYWJkn", "Sodium Extra", "mod")
    );

    let versions: Vec<Version> = fixture("versions-sodium-extra.json");
    let newest = newest(&versions).unwrap();
    assert_eq!(newest.version_type, VersionType::Release);
    let needed: Vec<_> = newest
        .dependencies
        .iter()
        .filter(|other| other.dependency_type == DependencyType::Required)
        .map(|other| (other.project_id.as_deref(), other.version_id.as_deref()))
        .collect();
    assert_eq!(needed, [(Some("AANobbMI"), None)]);
    let file = newest.files.iter().find(|file| file.primary).unwrap();
    assert!(file.filename.ends_with(".jar") && file.size > 100_000);
    assert!(
        versions
            .iter()
            .any(|one| one.version_type == VersionType::Beta)
    );

    let files: std::collections::HashMap<String, Version> = fixture("version-files.json");
    assert_eq!(files[&file.hashes.sha512], *newest);

    let newer: std::collections::HashMap<String, Version> = fixture("version-files-update.json");
    let old = &versions[1];
    let file = old.files.iter().find(|file| file.primary).unwrap();
    let new = &newer[&file.hashes.sha512];
    // Not the whole version: each call lists the dependencies in an order of its own.
    assert_eq!(
        (newer.len(), &new.id, &new.files),
        (1, &newest.id, &newest.files)
    );
    assert!(new.id != old.id && new.date_published > old.date_published);
}

#[test]
fn the_newest_release_is_taken_then_a_beta_then_an_alpha() {
    let version = |number: &str, version_type, day: u32| Version {
        version_number: number.to_owned(),
        version_type,
        date_published: format!("2026-01-{day:02}T10:00:00Z"),
        ..Version::default()
    };
    let mut versions = vec![
        version("1.0", VersionType::Release, 2),
        // Its number is higher, but it is older: a fix for people who stayed on it.
        version("0.9.9", VersionType::Release, 5),
        version("2.0-beta.1", VersionType::Beta, 7),
        version("2.0-beta.2", VersionType::Beta, 8),
        version("2.0-alpha.9", VersionType::Alpha, 9),
    ];
    let mut picked = Vec::new();
    while let Some(best) = newest(&versions).cloned() {
        versions.retain(|one| one.version_type != best.version_type);
        picked.push(best.version_number);
    }
    assert_eq!(picked, ["0.9.9", "2.0-beta.2", "2.0-alpha.9"]);
}

#[tokio::test]
async fn a_mod_comes_with_what_it_needs_and_what_that_needs() {
    let shop = Shop::new(|shelf| {
        let others = [
            required("Sodium"),
            needs("optional", "Maps"),
            needs("embedded", "Maps"),
        ];
        shelf.put("Sodium Extra", "0.6", &others);
        shelf.put("Sodium", "0.5", &[required("Fabric API")]);
        // A loop is no fault: it is being installed already.
        shelf.put("Fabric API", "0.116", &[required("Sodium Extra")]);
        shelf.version("Sodium", "0.6-beta", "beta", &[]);
    })
    .await;
    let plan = shop.plan("sodium-extra").await.unwrap();
    assert_eq!(plan.title, "Sodium Extra");
    assert_eq!(
        added(&plan),
        [
            ("Sodium Extra", "0.6"),
            ("Sodium", "0.5"),
            ("Fabric API", "0.116")
        ]
    );
    let done = shop.run(plan).await.unwrap();
    let files = [
        "sodium-extra-0.6.jar",
        "sodium-0.5.jar",
        "fabric-api-0.116.jar",
    ];
    assert_eq!(done.added, files);
    assert_eq!(
        shop.files(),
        [
            "fabric-api-0.116.jar",
            "sodium-0.5.jar",
            "sodium-extra-0.6.jar"
        ]
    );
    assert_eq!(
        fs::read(shop.folder().join("sodium-0.5.jar")).unwrap(),
        jar("Sodium", "0.5")
    );
    // Nothing is left of the folder they were downloaded to.
    assert_eq!(names_in(&shop.paths.cache_partial()), [""; 0]);

    let again = shop.plan("sodium-extra").await.unwrap();
    assert_eq!(added(&again), []);
    assert_eq!(titles(&again.already_there), ["Sodium Extra"]);
    assert_eq!(shop.run(again).await.unwrap(), Installed::default());
    assert_eq!(shop.files().len(), 3);
}

#[tokio::test]
async fn a_pinned_version_is_taken_as_it_is() {
    let shop = Shop::new(|shelf| {
        shelf.project("Sodium");
        let old = shelf.version("Sodium", "0.4", "alpha", &[]);
        shelf.change(&old, |one| one["game_versions"] = json!(["1.21"]));
        shelf.version("Sodium", "0.5", RELEASE, &[]);
        let mut pin = required("Sodium");
        pin["version_id"] = json!(old);
        shelf.put("Sodium Extra", "0.6", &[pin.clone()]);
        // Only the version is named.
        pin["project_id"] = Value::Null;
        shelf.put("Iris", "1.8", &[pin]);
    })
    .await;
    for project in ["sodium-extra", "iris"] {
        let plan = shop.plan(project).await.unwrap();
        assert_eq!(added(&plan)[1], ("Sodium", "0.4"), "{project}");
    }
}

#[tokio::test]
async fn the_player_can_take_another_version_that_fits() {
    let shop = Shop::new(|shelf| {
        shelf.put("Sodium", "0.5", &[]);
        shelf.version("Sodium", "0.6-beta", "beta", &[]);
        shelf.version("Sodium", "0.7", RELEASE, &[]);
        let other = shelf.version("Sodium", "0.8", RELEASE, &[]);
        shelf.change(&other, |one| one["loaders"] = json!(["neoforge"]));
    })
    .await;
    let own = &shop.installation;
    let fitting = shop.installer.fitting_versions(own, "P-sodium").await;
    let fitting = fitting.unwrap();
    let numbers: Vec<_> = fitting.iter().map(|one| &*one.version_number).collect();
    assert_eq!(numbers, ["0.7", "0.6-beta", "0.5"]);
    let plan = |version| shop.installer.plan_install(own, "sodium", Some(version));
    let beta = plan("V-sodium-0.6-beta").await.unwrap();
    assert_eq!(added(&beta), [("Sodium", "0.6-beta")]);
    assert_eq!(
        plan("V-sodium-0.8").await.unwrap_err().sentence(),
        format!("Sodium has no version V-sodium-0.8 for {FABRIC}.")
    );
}

#[tokio::test]
async fn what_cant_be_had_is_named() {
    let shop = Shop::new(|shelf| {
        shelf.put("Sodium Extra", "0.6", &[required("Sodium")]);
        let sodium = shelf.put("Sodium", "0.5", &[]);
        shelf.change(&sodium, |one| one["game_versions"] = json!(["1.20.1"]));
        shelf.put("Lamps", "1", &[required("Nothing")]);
        let odd = shelf.put("Odd", "1", &[]);
        shelf.change(&odd, |one| one["files"][0]["filename"] = json!("NUL.jar"));
    })
    .await;
    assert_eq!(
        shop.refusal("sodium-extra").await,
        format!("Sodium Extra needs Sodium, which has no version for {FABRIC}.")
    );
    assert_eq!(
        shop.refusal("sodium").await,
        format!("Sodium has no version for {FABRIC}.")
    );
    assert_eq!(
        shop.refusal("lamps").await,
        "Lamps needs a mod that isn't on Modrinth anymore."
    );
    assert_eq!(
        shop.refusal("odd").await,
        "Modrinth sent a file name Prism Rust won't write: NUL.jar."
    );
    let plain = Shop::with(None, "1.21.1", |_| {}).await;
    assert_eq!(
        plain.refusal("sodium").await,
        "Add a loader to this installation to use mods."
    );
}

#[tokio::test]
async fn a_chain_of_mods_is_followed_eight_deep() {
    let shop = Shop::new(|shelf| {
        for number in 0..10 {
            let next = format!("Mod {}", number + 1);
            shelf.put(&format!("Mod {number}"), "1", &[required(&next)]);
        }
        shelf.put("Mod 10", "1", &[]);
    })
    .await;
    assert_eq!(shop.plan("mod-2").await.unwrap().add.len(), 9);
    assert_eq!(
        shop.refusal("mod-1").await,
        "Mod 1 needs too many other mods, one after the other."
    );
}

#[tokio::test]
async fn mods_that_dont_go_together_are_refused() {
    let shop = Shop::new(|shelf| {
        shelf.put("Iris", "1.8", &[needs("incompatible", "OptiFabric")]);
        shelf.put("OptiFabric", "1", &[]);
        shelf.put("Shaders", "1", &[required("Iris"), required("OptiFabric")]);
        let mut only = needs("incompatible", "OptiFabric");
        only["version_id"] = json!("V-optifabric-0");
        shelf.put("Lamps", "1", &[only]);
    })
    .await;
    assert_eq!(
        shop.refusal("shaders").await,
        "Iris doesn't work with OptiFabric, and this install needs both."
    );
    assert_eq!(added(&shop.plan("iris").await.unwrap()).len(), 1);
    shop.has("whatever.jar", &jar("OptiFabric", "1"));
    assert_eq!(
        shop.refusal("iris").await,
        "Iris doesn't work with OptiFabric, which this installation has. Remove OptiFabric first."
    );
    // Only an older one is meant.
    assert_eq!(added(&shop.plan("lamps").await.unwrap()).len(), 1);
}

#[tokio::test]
async fn a_mod_that_is_there_stays_whatever_its_version_and_name() {
    let shop = Shop::new(|shelf| {
        let others = [required("Fabric API"), required("Indium")];
        shelf.put("Sodium Extra", "0.6", &others);
        shelf.put("Fabric API", "0.100", &[]);
        shelf.version("Fabric API", "0.116", RELEASE, &[]);
        shelf.put("Indium", "1", &[]);
    })
    .await;
    shop.has("renamed.jar", &jar("Fabric API", "0.100"));
    shop.has("indium-1.jar.disabled", &jar("Indium", "1"));
    shop.has("own.jar", &jar("Homemade", "1"));
    let installed = shop.installer.installed(&shop.installation).await.unwrap();
    let known: Vec<_> = installed
        .iter()
        .map(|one| (&*one.file_name, &*one.version.id, one.enabled))
        .collect();
    assert_eq!(
        known,
        [
            ("renamed.jar", "V-fabric-api-0.100", true),
            ("indium-1.jar.disabled", "V-indium-1", false)
        ]
    );

    let plan = shop.plan("sodium-extra").await.unwrap();
    assert_eq!(added(&plan), [("Sodium Extra", "0.6")]);
    assert_eq!(titles(&plan.already_there), ["Fabric API"]);
    assert_eq!(titles(&plan.switch_on), ["Indium"]);
    let done = shop.run(plan).await.unwrap();
    assert_eq!(done.switched_on, ["indium-1.jar"]);
    assert_eq!(
        shop.files(),
        [
            "indium-1.jar",
            "own.jar",
            "renamed.jar",
            "sodium-extra-0.6.jar"
        ]
    );
}

/// A file is hashed again when it changed: the old hash would name another mod.
#[tokio::test]
async fn a_replaced_file_is_another_mod() {
    let shop = Shop::new(|shelf| {
        shelf.put("Lamps", "1", &[]);
        shelf.put("Wires and Switches", "1", &[]);
    })
    .await;
    let known = async || {
        let installed = shop.installer.installed(&shop.installation).await.unwrap();
        installed[0].version.id.clone()
    };
    shop.has("mod.jar", &jar("Lamps", "1"));
    assert_eq!(known().await, "V-lamps-1");
    shop.has("mod.jar", &jar("Wires and Switches", "1"));
    assert_eq!(known().await, "V-wires-and-switches-1");
}

#[tokio::test]
async fn a_jar_modrinth_doesnt_know_is_kept() {
    let shop = Shop::new(|shelf| {
        shelf.put("Sodium", "0.6", &[required("Fabric API")]);
        shelf.put("Fabric API", "0.116", &[]);
    })
    .await;
    shop.has("fabric-api-custom.jar", &jar("Fabric API", "custom"));
    let done = shop.install("sodium").await.unwrap();
    assert_eq!(done.added, ["sodium-0.6.jar"]);
    let kept: Vec<String> = done.kept.iter().map(Kept::sentence).collect();
    assert_eq!(
        kept,
        ["Fabric API was already in the mods folder as fabric-api-custom.jar, so it was kept."]
    );
    assert_eq!(shop.files(), ["fabric-api-custom.jar", "sodium-0.6.jar"]);
}

fn three_mods(shelf: &mut Shelf) {
    let others = [required("Lamps"), required("Wires")];
    shelf.put("Sodium", "0.6", &others);
    shelf.put("Lamps", "1", &[]);
    shelf.put("Wires", "1", &[]);
}

#[tokio::test]
async fn a_damaged_file_leaves_the_folder_as_it_was() {
    let shop = Shop::new(|shelf| {
        three_mods(shelf);
        let mut damaged = jar("Wires", "1");
        damaged[40] ^= 1;
        let damaged = ResponseTemplate::new(200).set_body_bytes(damaged);
        shelf.files.insert(served("wires-1.jar"), damaged);
    })
    .await;
    shop.has("own.jar", &jar("Homemade", "1"));
    let failed = shop.install("sodium").await.unwrap_err();
    assert_eq!(
        failed.sentence(),
        "Modrinth sent a damaged file for Wires. Nothing was installed. Try again."
    );
    assert_eq!(shop.files(), ["own.jar"]);
    assert_eq!(names_in(&shop.paths.cache_partial()), [""; 0]);
}

/// A folder in a file's place can't be replaced.
#[tokio::test]
async fn when_a_later_file_cant_go_in_the_earlier_ones_come_out() {
    let shop = Shop::new(|shelf| {
        three_mods(shelf);
        shelf.change("V-sodium-0.6", |one| {
            let all = one["dependencies"].as_array_mut().unwrap();
            all.extend([required("Indium"), required("Maps")]);
        });
        shelf.put("Indium", "1", &[]);
        shelf.put("Maps", "1", &[]);
    })
    .await;
    shop.has("indium-1.jar.disabled", &jar("Indium", "1"));
    shop.has("maps-1.jar.disabled", &jar("Maps", "1"));
    let before = [
        "indium-1.jar.disabled",
        "lamps-1.jar",
        "maps-1.jar.disabled",
    ];
    fs::create_dir(shop.folder().join("lamps-1.jar")).unwrap();
    shop.install("sodium").await.unwrap_err();
    assert_eq!(shop.files(), before);

    // Every file goes in, one mod is switched on, and the next can't be.
    fs::remove_dir(shop.folder().join("lamps-1.jar")).unwrap();
    fs::create_dir(shop.folder().join("maps-1.jar")).unwrap();
    let failed = shop.install("sodium").await.unwrap_err();
    let taken = "maps-1.jar already exists next to maps-1.jar.disabled. Remove one of them first.";
    assert_eq!(failed.sentence(), taken);
    assert_eq!(
        shop.files(),
        ["indium-1.jar.disabled", "maps-1.jar", "maps-1.jar.disabled"]
    );
}

#[tokio::test]
async fn a_cancelled_install_leaves_no_file() {
    let shop = Shop::new(|shelf| {
        three_mods(shelf);
        let late = shelf.files[&served("wires-1.jar")].clone();
        let late = late.set_delay(Duration::from_secs(600));
        shelf.files.insert(served("wires-1.jar"), late);
    })
    .await;
    let plan = shop.plan("sodium").await.unwrap();
    let job = shop
        .installer
        .run_install(plan, shop.options(), &Handle::current());
    let mut progress = job.progress.clone();
    let two_of_three = progress.wait_for(|progress| {
        (progress.stage, progress.files_done, progress.files_total) == (Stage::Downloading, 2, 3)
    });
    two_of_three.await.unwrap();
    job.cancel.cancel();
    assert_eq!(job.wait().await.unwrap_err().kind(), ErrorKind::Cancelled);
    assert_eq!(shop.files(), [""; 0]);
    assert_eq!(names_in(&shop.paths.cache_partial()), [""; 0]);
}

/// Nothing is downloaded for it, so only the last part of an install can stop.
#[tokio::test]
async fn a_cancel_leaves_a_mod_switched_off() {
    let shop = Shop::new(|shelf| {
        shelf.put("Indium", "1", &[]);
    })
    .await;
    shop.has("indium-1.jar.disabled", &jar("Indium", "1"));
    let plan = shop.plan("indium").await.unwrap();
    assert_eq!((plan.add.len(), plan.switch_on.len()), (0, 1));
    let job = shop
        .installer
        .run_install(plan, shop.options(), &Handle::current());
    // This test has one thread, so the job hasn't begun.
    job.cancel.cancel();
    assert_eq!(job.wait().await.unwrap_err().kind(), ErrorKind::Cancelled);
    assert_eq!(shop.files(), ["indium-1.jar.disabled"]);
}

/// Whenever the cancel comes, it is all of the mods or none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_cancel_leaves_all_or_nothing() {
    let shop = Shop::new(three_mods).await;
    for pause in 0..12 {
        let plan = shop.plan("sodium").await.unwrap();
        let job = shop
            .installer
            .run_install(plan, shop.options(), &Handle::current());
        let mut progress = job.progress.clone();
        let _ = progress.wait_for(|progress| progress.files_done == 3).await;
        for _ in 0..pause * 20 {
            tokio::task::yield_now().await;
        }
        job.cancel.cancel();
        match job.wait().await {
            Ok(done) => {
                assert_eq!(done.added, shop.files_in_order(&done.added));
                for file in &done.added {
                    let removed = shop.mods.remove(&shop.installation, file);
                    removed.await.unwrap();
                }
            }
            Err(err) => assert_eq!(err.kind(), ErrorKind::Cancelled),
        }
        assert_eq!(shop.files(), [""; 0]);
    }
}

impl Shop {
    /// The three of them, when they are all there.
    fn files_in_order(&self, wanted: &[String]) -> Vec<String> {
        let mut sorted = wanted.to_vec();
        sorted.sort();
        assert_eq!(self.files(), sorted);
        assert_eq!(wanted.len(), 3);
        wanted.to_vec()
    }
}

/// Every file comes from the files cache, though the two installations share nothing else.
#[tokio::test]
async fn a_second_installation_downloads_nothing() {
    let mut shop = Shop::new(three_mods).await;
    shop.install("sodium").await.unwrap();
    assert_eq!(shop.requests("cdn.modrinth.com").await.len(), 3);
    let fabric = Some((LoaderKind::Fabric, "1"));
    let second = shop
        .store
        .create_with_loader("Second", "1.21.1", fabric, None);
    shop.installation = second.await.unwrap();
    assert_eq!(accepted_loaders(&shop.installation), ["fabric"]);
    let done = shop.install("sodium").await.unwrap();
    assert_eq!(done.added.len(), 3);
    assert_eq!(shop.files().len(), 3);
    assert_eq!(shop.requests("cdn.modrinth.com").await.len(), 3);
}

#[tokio::test]
#[ignore = "asks Modrinth"]
async fn live_modrinth_search() {
    let folder = tempfile::tempdir().unwrap();
    let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
    let options = ClientOptions::default();
    let client = Client::new(Endpoints::live().unwrap(), &user_agent(None), options).unwrap();
    let search = find("sodium", &["fabric"], "1.21.1");
    let page = Modrinth::new(client, &paths).search(&search).await.unwrap();
    let titles: Vec<&str> = page.hits.iter().map(|hit| &*hit.title).collect();
    let is_there = page.hits.iter().any(|hit| hit.slug == "sodium");
    assert!(is_there, "{} hits: {titles:?}", page.total_hits);
}

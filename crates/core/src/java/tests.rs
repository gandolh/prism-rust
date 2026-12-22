use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use lzma_rust2::{LzmaOptions, LzmaWriter};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use tokio::runtime::Handle;
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::index::{RuntimeIndex, choose};
use super::manifest::parse;
use super::{HELD_WARNING, JavaRuntime, Rename, Runtime, ensure, repair};
use crate::build_info::user_agent;
use crate::endpoints::Endpoints;
use crate::error::{Error, ErrorKind};
use crate::fs::rename_retry;
use crate::meta::version::Version;
use crate::net::client::{Client, ClientOptions};
use crate::net::download::Hash;
use crate::paths::DataPaths;
use crate::platform::{Arch, Os, Platform};
use crate::task::{JobEvent, JobHandle, spawn_job};

const INDEX: &str = include_str!("../../tests/fixtures/java_runtime/index.json");
const LINUX_EPSILON: &[u8] =
    include_bytes!("../../tests/fixtures/java_runtime/linux/java-runtime-epsilon.json");
const LINUX_LEGACY: &[u8] =
    include_bytes!("../../tests/fixtures/java_runtime/linux/jre-legacy.json");
const WINDOWS_EPSILON: &[u8] =
    include_bytes!("../../tests/fixtures/java_runtime/windows-x64/java-runtime-epsilon.json");

const INDEX_URL: &str = "/launchermeta.mojang.com/v1/products/java-runtime/\
                         2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";

fn host(os: Os, arch: Arch) -> Platform {
    Platform { os, arch }
}

/// Tests install Linux runtimes wherever they run: the layout is the runtime's, not the computer's.
fn linux() -> Platform {
    host(Os::Linux, Arch::X86_64)
}

#[test]
fn each_computer_gets_the_runtime_mojang_lists_for_it_or_the_x86_64_one() {
    let index: RuntimeIndex = serde_json::from_str(INDEX).unwrap();
    let chosen = |component, os, arch| {
        choose(&index, component, host(os, arch))
            .unwrap()
            .map(|choice| {
                (
                    choice.platform_key,
                    choice.runtime_platform.arch,
                    choice.runtime_platform.os,
                )
            })
    };
    use Arch::{Aarch64, X86, X86_64};
    use Os::{Linux, MacOs, Windows};
    for (component, os, arch, wanted) in [
        ("java-runtime-epsilon", Linux, Aarch64, None),
        ("jre-legacy", Linux, Aarch64, None),
        (
            "jre-legacy",
            MacOs,
            Aarch64,
            Some(("mac-os", X86_64, MacOs)),
        ),
        (
            "java-runtime-epsilon",
            MacOs,
            Aarch64,
            Some(("mac-os-arm64", Aarch64, MacOs)),
        ),
        (
            "java-runtime-delta",
            Windows,
            Aarch64,
            Some(("windows-arm64", Aarch64, Windows)),
        ),
        (
            "jre-legacy",
            Windows,
            Aarch64,
            Some(("windows-x64", X86_64, Windows)),
        ),
        ("java-runtime-epsilon", Windows, X86, None),
        ("java-runtime-delta", Windows, X86, None),
        (
            "java-runtime-gamma",
            Windows,
            X86,
            Some(("windows-x86", X86, Windows)),
        ),
        ("jre-legacy", Linux, X86, Some(("linux-i386", X86, Linux))),
        ("java-runtime-alpha", Linux, X86, None),
        ("minecraft-java-exe", Windows, X86_64, None),
        ("a-runtime-of-tomorrow", Linux, X86_64, None),
    ] {
        assert_eq!(
            chosen(component, os, arch),
            wanted,
            "{component} {os:?} {arch:?}"
        );
    }

    let choice = choose(&index, "java-runtime-epsilon", linux())
        .unwrap()
        .unwrap();
    assert_eq!(choice.version_name, "25.0.5.1-1");
    assert_eq!(choice.manifest.size, 88_648);
    assert_eq!(
        choice.manifest.sha1.to_string(),
        "1542ae0944a9b62cf4333cb1b70df183f8296953"
    );
}

#[test]
fn a_platform_with_another_shape_is_skipped() {
    let index = json!({"gamecore": "soon", "linux": {"x": [{
        "manifest": {"sha1": "1542ae0944a9b62cf4333cb1b70df183f8296953", "size": 1,
                     "url": "https://piston-meta.mojang.com/m.json"},
        "version": {"name": "1"}}]}});
    let index: RuntimeIndex = serde_json::from_value(index).unwrap();
    assert!(choose(&index, "x", linux()).unwrap().is_some());
}

#[test]
fn the_recorded_file_lists_are_read_whole() {
    for bytes in [LINUX_EPSILON, LINUX_LEGACY, WINDOWS_EPSILON] {
        let listed: Value = serde_json::from_slice(bytes).unwrap();
        let manifest = parse(bytes).unwrap();
        let read = manifest.files.len() + manifest.directories.len() + manifest.links.len();
        assert_eq!(read, listed["files"].as_object().unwrap().len());
        assert!(manifest.files.iter().any(|file| file.lzma.is_some()));
    }
    let manifest = parse(LINUX_EPSILON).unwrap();
    let java = manifest
        .files
        .iter()
        .find(|file| file.path == "bin/java")
        .unwrap();
    assert!(java.executable);
    assert_eq!(java.raw.size, 12_328);
    assert_eq!(java.lzma.as_ref().unwrap().size, 2_678);
}

fn manifest_of(entries: &[(&str, Value)]) -> Vec<u8> {
    let files: serde_json::Map<String, Value> = entries
        .iter()
        .map(|(path, entry)| ((*path).to_owned(), entry.clone()))
        .collect();
    json!({ "files": files }).to_string().into_bytes()
}

fn link(target: &str) -> Value {
    json!({"type": "link", "target": target})
}

#[test]
fn a_path_or_a_link_that_leaves_the_folder_is_refused() {
    let file = json!({"type": "file", "downloads": {"raw":
        {"sha1": "1542ae0944a9b62cf4333cb1b70df183f8296953", "size": 1,
         "url": "https://piston-data.mojang.com/x"}}});
    let folder = json!({"type": "directory"});
    for path in [
        "../x",
        "/x",
        "a/../../x",
        "a//x",
        "a\\..\\x",
        "C:/x",
        ".lzma/x",
        "",
    ] {
        for entry in [&file, &folder, &link("y")] {
            let err = parse(&manifest_of(&[(path, entry.clone())])).unwrap_err();
            assert_eq!(err.kind(), ErrorKind::Corrupted, "{path:?}");
        }
    }
    for entries in [
        vec![("a/l", link("../../x"))],
        vec![("a/l", link("/etc/passwd"))],
        vec![("a/l", link(".."))],
        // Through `p/q/l`, which leads to `t`, the `..`s would end outside.
        vec![("p/q/l", link("../../t")), ("m", link("p/q/l/../../x"))],
        // Written through a link, a file would land somewhere else.
        vec![("l", link("t")), ("l/x", file.clone())],
    ] {
        let err = parse(&manifest_of(&entries)).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Corrupted, "{entries:?}");
    }
    let fine = manifest_of(&[
        ("legal/b/LICENSE", link("../a/LICENSE")),
        ("lib/l.so", link("./server/../l.so.1")),
    ]);
    let resolved: Vec<String> = parse(&fine)
        .unwrap()
        .links
        .into_iter()
        .map(|link| link.resolved)
        .collect();
    assert_eq!(resolved, ["legal/a/LICENSE", "lib/l.so.1"]);
}

fn sha1_of(bytes: &[u8]) -> String {
    let digest: [u8; 20] = Sha1::digest(bytes).into();
    Hash::Sha1(digest).to_string()
}

/// "LZMA alone" with the unknown-size marker, as Mojang packs its files.
fn packed(bytes: &[u8]) -> Vec<u8> {
    let mut writer =
        LzmaWriter::new_use_header(Vec::new(), &LzmaOptions::with_preset(1), None).unwrap();
    writer.write_all(bytes).unwrap();
    writer.finish().unwrap()
}

/// A file of a synthetic runtime, and what the server sends for its packed form.
#[derive(Clone)]
struct Item {
    path: &'static str,
    body: Vec<u8>,
    executable: bool,
    /// The bytes served for the packed download, when the file has one.
    packed: Option<Vec<u8>>,
    /// The bytes whose SHA-1 and size the list gives for the packed download.
    listed: Option<Vec<u8>>,
    delay: Duration,
}

fn raw(path: &'static str, body: &str) -> Item {
    Item {
        path,
        body: body.repeat(50).into_bytes(),
        executable: false,
        packed: None,
        listed: None,
        delay: Duration::ZERO,
    }
}

fn lzma(path: &'static str, body: &str) -> Item {
    let mut item = raw(path, body);
    item.packed = Some(packed(&item.body));
    item.listed = item.packed.clone();
    item
}

fn small_runtime(release: &str) -> Vec<Item> {
    let mut java = lzma("bin/java", &format!("java {release} "));
    java.executable = true;
    vec![
        java,
        lzma("lib/packed.bin", "packed "),
        raw("lib/raw.txt", "raw "),
        raw("legal/a/LICENSE", "license "),
    ]
}

struct Served {
    server: MockServer,
    folder: tempfile::TempDir,
}

impl Served {
    async fn new() -> Self {
        let served = Self {
            server: MockServer::start().await,
            folder: tempfile::tempdir().unwrap(),
        };
        served.paths().ensure().unwrap();
        served
    }

    fn paths(&self) -> DataPaths {
        DataPaths::current(Some(self.folder.path().join("data"))).unwrap()
    }

    fn client(&self) -> Client {
        let endpoints = Endpoints::mock(&self.server.uri()).unwrap();
        let options = ClientOptions {
            retry_delays: vec![Duration::from_millis(1); 3],
            ..ClientOptions::default()
        };
        Client::new(endpoints, &user_agent(None), options).unwrap()
    }

    fn base(&self) -> PathBuf {
        self.paths().runtimes().join("jre-legacy")
    }

    async fn serve(&self, url: String, body: Vec<u8>, delay: Duration) {
        Mock::given(path(url))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_bytes(body)
                    .set_delay(delay),
            )
            .mount(&self.server)
            .await;
    }

    /// Puts a Linux `jre-legacy` of this version on the server, in place of what was there. It has
    /// a folder and a link besides the items.
    async fn publish(&self, release: &str, items: &[Item]) {
        self.server.reset().await;
        let mut entries = vec![
            ("empty", json!({"type": "directory"})),
            ("legal/b/LICENSE", link("../a/LICENSE")),
        ];
        for item in items {
            let remote = |kind: &str, listed: &[u8]| {
                json!({"url": format!("https://piston-data.mojang.com/{release}/{kind}/{}", item.path),
                       "sha1": sha1_of(listed), "size": listed.len()})
            };
            let mut downloads = json!({"raw": remote("raw", &item.body)});
            let at = |kind| format!("/piston-data.mojang.com/{release}/{kind}/{}", item.path);
            self.serve(at("raw"), item.body.clone(), item.delay).await;
            if let (Some(body), Some(listed)) = (&item.packed, &item.listed) {
                downloads["lzma"] = remote("lzma", listed);
                self.serve(at("lzma"), body.clone(), item.delay).await;
            }
            let entry =
                json!({"type": "file", "executable": item.executable, "downloads": downloads});
            entries.push((item.path, entry));
        }
        let manifest = manifest_of(&entries);
        let listed = json!({"linux": {"jre-legacy": [{
            "manifest": {"sha1": sha1_of(&manifest), "size": manifest.len(),
                         "url": format!("https://piston-meta.mojang.com/{release}.json")},
            "version": {"name": release}}]}});
        let at = format!("/piston-meta.mojang.com/{release}.json");
        self.serve(at, manifest, Duration::ZERO).await;
        let listed = listed.to_string().into_bytes();
        self.serve(INDEX_URL.to_owned(), listed, Duration::ZERO)
            .await;
    }

    async fn requested(&self) -> Vec<String> {
        let requests = self.server.received_requests().await.unwrap();
        requests
            .iter()
            .map(|request| request.url.path().to_owned())
            .collect()
    }

    fn start(&self, what: What) -> JobHandle<JavaRuntime> {
        let (client, paths) = (self.client(), self.paths());
        spawn_job(&Handle::current(), move |ctx| async move {
            // No `javaVersion`, so `jre-legacy`.
            let version = version(None);
            match what {
                What::Ensure => ensure(&version, linux(), &paths, &client, &ctx).await,
                What::Repair => repair(&version, linux(), &paths, &client, &ctx).await,
                What::Renaming(rename) => {
                    let runtime = Runtime::find(&version, linux(), &paths, &client, &ctx).await?;
                    runtime.ensure(rename).await
                }
            }
        })
    }

    /// The result and the warnings.
    async fn run(&self, what: What) -> (Result<JavaRuntime, Error>, Vec<String>) {
        let mut job = self.start(what);
        let mut warnings = Vec::new();
        while let Some(event) = job.events.recv().await {
            if let JobEvent::Warning(text) = event {
                warnings.push(text);
            }
        }
        (job.wait().await, warnings)
    }

    async fn installed(&self, what: What) -> JavaRuntime {
        let (runtime, warnings) = self.run(what).await;
        assert_eq!(warnings, Vec::<String>::new());
        runtime.unwrap()
    }
}

#[derive(Clone, Copy)]
enum What {
    Ensure,
    Repair,
    Renaming(Rename),
}

fn version(component: Option<&str>) -> Version {
    let mut version = json!({"id": "26.9", "mainClass": "Main", "libraries": []});
    if let Some(component) = component {
        version["javaVersion"] = json!({"component": component, "majorVersion": 8});
    }
    serde_json::from_value(version).unwrap()
}

/// Every name in the runtime's folders, so that a leftover shows.
fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn assert_holds(dir: &Path, items: &[Item]) {
    for item in items {
        assert_eq!(
            fs::read(dir.join(item.path)).unwrap(),
            item.body,
            "{}",
            item.path
        );
    }
}

#[tokio::test]
async fn a_runtime_is_installed_whole_and_then_left_alone() {
    let served = Served::new().await;
    let items = small_runtime("v1");
    served.publish("v1", &items).await;

    let runtime = served.installed(What::Ensure).await;
    let dir = served.base().join("linux");
    assert_eq!(runtime.dir, dir);
    assert_eq!(runtime.java, dir.join("bin").join("java"));
    assert_eq!(runtime.choice.version_name, "v1");
    assert_holds(&dir, &items);
    assert!(dir.join("empty").is_dir());
    let license = dir.join("legal/b/LICENSE");
    assert_eq!(fs::read(&license).unwrap(), items[3].body);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::read_link(&license).unwrap(), Path::new("../a/LICENSE"));
        let mode = fs::metadata(&runtime.java).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
    }
    assert_eq!(names(&served.base()), ["linux", "linux.toml"]);
    assert_eq!(names(&dir), ["bin", "empty", "legal", "lib"]);
    let marker = fs::read_to_string(served.base().join("linux.toml")).unwrap();
    assert!(marker.contains("format_version = 1"), "{marker}");
    assert!(marker.contains("version_name = \"v1\""), "{marker}");

    let before = served.requested().await.len();
    assert_eq!(served.installed(What::Ensure).await, runtime);
    // Only asking whether the index changed.
    assert_eq!(served.requested().await[before..], [INDEX_URL]);
}

#[tokio::test]
async fn a_packed_file_that_arrives_damaged_is_downloaded_raw() {
    let served = Served::new().await;
    let mut items = small_runtime("v1");
    // Not the bytes the list gives a hash for.
    items[0].packed = Some(b"static".to_vec());
    // The listed bytes, but they unpack to something else.
    let wrong = packed(&b"other ".repeat(50));
    items[1].packed = Some(wrong.clone());
    items[1].listed = Some(wrong);
    served.publish("v1", &items).await;

    let (runtime, warnings) = served.run(What::Ensure).await;
    let dir = runtime.unwrap().dir;
    assert_holds(&dir, &items);
    assert_eq!(names(&dir), ["bin", "empty", "legal", "lib"]);
    let warned = |path: &str| warnings.iter().filter(|text| text.ends_with(path)).count();
    assert_eq!(
        (warned("bin/java"), warned("lib/packed.bin")),
        (1, 1),
        "{warnings:?}"
    );
    let asked = served.requested().await;
    assert!(asked.contains(&"/piston-data.mojang.com/v1/raw/bin/java".to_owned()));
    assert!(asked.contains(&"/piston-data.mojang.com/v1/raw/lib/packed.bin".to_owned()));
}

#[tokio::test]
async fn a_cancelled_install_keeps_only_whole_files_and_the_next_one_resumes() {
    let served = Served::new().await;
    let mut items = small_runtime("v1");
    items[1].delay = Duration::from_secs(60);
    served.publish("v1", &items).await;
    let new = served.base().join("linux.new");

    let job = served.start(What::Ensure);
    let whole = new.join("lib/raw.txt");
    while !whole.is_file() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    job.cancel.cancel();
    assert_eq!(job.wait().await.unwrap_err().kind(), ErrorKind::Cancelled);
    assert_eq!(names(&served.base()), ["linux.new"]);
    assert_eq!(fs::read(&whole).unwrap(), items[2].body);
    for item in &items {
        if let Ok(found) = fs::read(new.join(item.path)) {
            assert_eq!(found, item.body, "{}", item.path);
        }
    }
    assert_eq!(names(&new.join("lib")), ["raw.txt"]);
    // What another runtime's install left goes.
    fs::write(new.join("lib/stale"), b"old").unwrap();

    items[1].delay = Duration::ZERO;
    served.publish("v1", &items).await;
    let runtime = served.installed(What::Ensure).await;
    assert_holds(&runtime.dir, &items);
    assert_eq!(names(&runtime.dir.join("lib")), ["packed.bin", "raw.txt"]);
    assert_eq!(names(&served.base()), ["linux", "linux.toml"]);
    let asked = served.requested().await;
    assert!(!asked.contains(&"/piston-data.mojang.com/v1/raw/lib/raw.txt".to_owned()));
}

fn current_is_held(from: &Path, to: &Path) -> Result<(), Error> {
    if from.ends_with("linux") {
        return Err(Error::new(ErrorKind::FileInUse, "held"));
    }
    rename_retry(from, to)
}

fn new_is_held(from: &Path, to: &Path) -> Result<(), Error> {
    if from.ends_with("linux.new") {
        return Err(Error::new(ErrorKind::NoPermission, "held"));
    }
    rename_retry(from, to)
}

#[tokio::test]
async fn a_held_runtime_stays_and_the_newer_one_takes_its_place_next_time() {
    for rename in [current_is_held as Rename, new_is_held] {
        let served = Served::new().await;
        let first = small_runtime("v1");
        served.publish("v1", &first).await;
        served.installed(What::Ensure).await;

        let second = small_runtime("v2");
        served.publish("v2", &second).await;
        let (runtime, warnings) = served.run(What::Renaming(rename)).await;
        let runtime = runtime.unwrap();
        assert_eq!(warnings, [HELD_WARNING]);
        assert_eq!(runtime.choice.version_name, "v1");
        assert_holds(&runtime.dir, &first);
        assert_holds(&served.base().join("linux.new"), &second);
        assert_eq!(
            names(&served.base()),
            ["linux", "linux.new", "linux.new.toml", "linux.toml"]
        );

        let before = served.requested().await.len();
        let runtime = served.installed(What::Ensure).await;
        assert_eq!(served.requested().await[before..], [INDEX_URL]);
        assert_eq!(runtime.choice.version_name, "v2");
        assert_holds(&runtime.dir, &second);
        let left = names(&served.base());
        assert_eq!(left, ["linux", "linux.toml", "linux.toml.bak"]);
    }
}

/// The real thing: Windows refuses to rename a folder with an open file in it, Linux doesn't mind.
#[tokio::test]
async fn an_open_file_in_the_runtime_holds_it_on_windows_only() {
    let served = Served::new().await;
    served.publish("v1", &small_runtime("v1")).await;
    let dir = served.installed(What::Ensure).await.dir;
    let second = small_runtime("v2");
    served.publish("v2", &second).await;

    let mut open = fs::File::open(dir.join("lib/raw.txt")).unwrap();
    let (runtime, warnings) = served.run(What::Ensure).await;
    let name = runtime.unwrap().choice.version_name;
    if cfg!(windows) {
        assert_eq!(
            (name.as_str(), warnings),
            ("v1", vec![HELD_WARNING.to_owned()])
        );
        let mut still = String::new();
        open.read_to_string(&mut still).unwrap();
        drop(open);
        assert_eq!(
            served.installed(What::Ensure).await.choice.version_name,
            "v2"
        );
    } else {
        assert_eq!((name.as_str(), warnings), ("v2", Vec::new()));
    }
    assert_holds(&dir, &second);
}

#[tokio::test]
async fn with_the_download_server_gone_the_installed_runtime_is_used() {
    let served = Served::new().await;
    served.publish("v1", &small_runtime("v1")).await;
    let installed = served.installed(What::Ensure).await;
    // The index, saved by now, lists a newer one, and its files can't be reached.
    let index = served.paths().meta().join("java-runtime-index.json");
    let mut listed: Value = serde_json::from_slice(&fs::read(&index).unwrap()).unwrap();
    let manifest = &mut listed["linux"]["jre-legacy"][0]["manifest"];
    manifest["sha1"] = sha1_of(b"newer").into();
    fs::write(&index, listed.to_string()).unwrap();

    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.bind(([127, 0, 0, 1], 0).into()).unwrap();
    let nobody = format!("http://{}", socket.local_addr().unwrap());
    let offline = Client::new(
        Endpoints::mock(&nobody).unwrap(),
        &user_agent(None),
        ClientOptions {
            retry_delays: vec![Duration::from_millis(1)],
            ..ClientOptions::default()
        },
    )
    .unwrap();
    let paths = served.paths();
    let job = spawn_job(&Handle::current(), move |ctx| async move {
        ensure(&version(None), linux(), &paths, &offline, &ctx).await
    });
    let runtime = job.wait().await.unwrap();
    assert_eq!(runtime.java, installed.java);
    assert_eq!(runtime.choice.version_name, "v1");
}

#[tokio::test]
async fn repair_brings_back_damaged_and_missing_files_and_links() {
    let served = Served::new().await;
    let items = small_runtime("v1");
    served.publish("v1", &items).await;
    let dir = served.installed(What::Ensure).await.dir;

    // The same size, so only a hash tells.
    for path in ["lib/raw.txt", "lib/packed.bin"] {
        let damaged = vec![b'?'; fs::read(dir.join(path)).unwrap().len()];
        fs::write(dir.join(path), damaged).unwrap();
    }
    fs::remove_file(dir.join("legal/b/LICENSE")).unwrap();
    served.installed(What::Ensure).await;
    assert_ne!(fs::read(dir.join("lib/raw.txt")).unwrap(), items[2].body);

    served.installed(What::Repair).await;
    assert_holds(&dir, &items);
    assert_eq!(
        fs::read(dir.join("legal/b/LICENSE")).unwrap(),
        items[3].body
    );
    assert_eq!(names(&dir), ["bin", "empty", "legal", "lib"]);
}

#[tokio::test]
async fn a_computer_mojang_has_nothing_for_is_told_so() {
    let served = Served::new().await;
    served.publish("v1", &small_runtime("v1")).await;
    for (host, system) in [
        (host(Os::Linux, Arch::Aarch64), "Linux on ARM"),
        (host(Os::Linux, Arch::X86), "32-bit Linux"),
        (host(Os::Windows, Arch::X86), "32-bit Windows"),
    ] {
        let (client, paths) = (served.client(), served.paths());
        let job = spawn_job(&Handle::current(), move |ctx| async move {
            ensure(&version(None), host, &paths, &client, &ctx).await
        });
        let err = job.wait().await.unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Unsupported);
        assert_eq!(
            err.sentence(),
            format!(
                "Minecraft 26.9 can't run on this computer: Mojang doesn't publish the Java it \
                 needs for {system}."
            )
        );
    }
    assert!(!served.paths().runtimes().exists());
}

/// Installs the newest and the oldest runtime from Mojang, checks every byte and starts both.
#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "downloads about 150 MB from Mojang"]
async fn live_java_runtimes() {
    let folder = tempfile::tempdir().unwrap();
    let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
    paths.ensure().unwrap();
    let client = Client::new(
        Endpoints::live().unwrap(),
        &user_agent(None),
        ClientOptions::default(),
    )
    .unwrap();

    for (id, component, prints) in [
        ("26.4.1", "java-runtime-epsilon", "version \"25"),
        ("1.16.5", "jre-legacy", "version \"1.8."),
    ] {
        let version = Version::load(id, &client, &paths).await.unwrap();
        let started = std::time::Instant::now();
        let (client, at) = (client.clone(), paths.clone());
        let job = spawn_job(&Handle::current(), move |ctx| async move {
            ensure(&version, linux(), &at, &client, &ctx).await
        });
        let progress = job.progress.clone();
        let runtime = job.wait().await.unwrap();
        let took = started.elapsed();
        assert_eq!(runtime.choice.component, component);

        let list = paths
            .meta()
            .join("java-runtime")
            .join(format!("{component}-linux.json"));
        let list: Value = serde_json::from_slice(&fs::read(list).unwrap()).unwrap();
        let (mut files, mut links, mut total) = (0, 0, 0);
        for (path, entry) in list["files"].as_object().unwrap() {
            let at = runtime.dir.join(path);
            match entry["type"].as_str().unwrap() {
                "file" => {
                    let bytes = fs::read(&at).unwrap();
                    let raw = &entry["downloads"]["raw"];
                    assert_eq!(sha1_of(&bytes), raw["sha1"].as_str().unwrap(), "{path}");
                    total += raw["size"].as_u64().unwrap();
                    files += 1;
                }
                "link" => {
                    fs::metadata(&at).unwrap_or_else(|err| panic!("{path}: {err}"));
                    links += 1;
                }
                _ => assert!(at.is_dir(), "{path}"),
            }
        }
        let downloaded = progress.borrow().bytes_done;
        writeln!(
            std::io::stderr(),
            "{component} {}: {files} files and {links} links, {downloaded} bytes downloaded, \
             {total} raw, {took:?}",
            runtime.choice.version_name
        )
        .unwrap();
        let output = std::process::Command::new(&runtime.java)
            .arg("-version")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{said}");
        assert!(said.contains(prints), "{said}");
        writeln!(std::io::stderr(), "{said}").unwrap();
    }
}

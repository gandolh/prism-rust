use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use tokio::runtime::Handle;
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::libraries::{ResolvedLibraries, resolve};
use super::{InstallOptions, InstallReport, install, plan};
use crate::build_info::user_agent;
use crate::endpoints::Endpoints;
use crate::error::{Error, ErrorKind};
use crate::meta::manifest::{VersionManifest, VersionType};
use crate::meta::merge::merge;
use crate::meta::rules::{Features, RuleContext};
use crate::meta::version::{RemoteFile, Version};
use crate::net::client::{Client, ClientOptions};
use crate::net::download::{Hash, Verify};
use crate::paths::DataPaths;
use crate::platform::{Arch, Os, Platform, os_version};
use crate::task::spawn_job;

const V1_7_10: &str = include_str!("../../tests/fixtures/versions/1.7.10.json");
const V1_12_2: &str = include_str!("../../tests/fixtures/versions/1.12.2.json");
const V1_16_5: &str = include_str!("../../tests/fixtures/versions/1.16.5.json");
const V26_4_1: &str = include_str!("../../tests/fixtures/versions/26.4.1.json");
const FORGE_26_4_1: &str =
    include_str!("../../tests/fixtures/forge/forge-26.4.1-68.0.1/version.json");

fn parse(text: &str) -> Version {
    serde_json::from_str(text).unwrap()
}

fn context(os: Os, arch: Arch, os_version: &str) -> RuleContext {
    RuleContext {
        platform: Platform { os, arch },
        os_version: os_version.to_owned(),
        features: Features::default(),
    }
}

fn windows() -> RuleContext {
    context(Os::Windows, Arch::X86_64, "10.0.19045")
}

fn linux() -> RuleContext {
    context(Os::Linux, Arch::X86_64, "6.8.0")
}

fn mac() -> RuleContext {
    context(Os::MacOs, Arch::Aarch64, "15.2")
}

fn listing(resolved: &ResolvedLibraries) -> String {
    let mut text = "classpath:\n".to_owned();
    for file in &resolved.classpath {
        text += &format!("  {}\n", file.path);
    }
    text += "natives:\n";
    for jar in &resolved.natives {
        text += &format!("  {}  exclude {:?}\n", jar.file.path, jar.exclude);
    }
    text
}

fn resolved(version: &str, context: &RuleContext) -> ResolvedLibraries {
    resolve(&parse(version), context).unwrap()
}

macro_rules! snapshots {
    ($($name:ident: $version:ident, $context:ident;)+) => {
        $(
            #[test]
            fn $name() {
                insta::assert_snapshot!(listing(&resolved($version, &$context())));
            }
        )+
    };
}

snapshots! {
    snapshot_1_16_5_on_windows: V1_16_5, windows;
    snapshot_1_16_5_on_linux: V1_16_5, linux;
    snapshot_1_16_5_on_macos_arm64: V1_16_5, mac;
    snapshot_26_4_1_on_windows: V26_4_1, windows;
    snapshot_26_4_1_on_linux: V26_4_1, linux;
    snapshot_26_4_1_on_macos_arm64: V26_4_1, mac;
}

#[test]
fn a_library_listed_twice_is_on_the_classpath_once_and_still_unpacked() {
    let libraries = resolved(V1_16_5, &linux());
    let lwjgl = "org/lwjgl/lwjgl/3.2.2/lwjgl-3.2.2.jar";
    let listed = libraries.classpath.iter().filter(|file| file.path == lwjgl);
    assert_eq!(listed.count(), 1);
    let native = "org/lwjgl/lwjgl/3.2.2/lwjgl-3.2.2-natives-linux.jar";
    assert!(libraries.natives.iter().any(|jar| jar.file.path == native));
    assert!(libraries.classpath.iter().all(|file| file.path != native));
}

#[test]
fn new_style_natives_are_on_the_classpath_for_this_architecture_only() {
    let lwjgl = |context: &RuleContext| {
        let libraries = resolved(V26_4_1, context);
        assert_eq!(libraries.natives, []);
        let prefix = "org/lwjgl/lwjgl/3.4.3-mojang/lwjgl-3.4.3-mojang-";
        libraries
            .classpath
            .iter()
            .filter_map(|file| file.path.strip_prefix(prefix).map(str::to_owned))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        lwjgl(&mac()),
        ["natives-macos.jar", "natives-macos-arm64.jar"]
    );
    assert_eq!(lwjgl(&windows()), ["natives-windows.jar"]);
}

/// The names of the unpacked jars.
fn unpacked(libraries: &ResolvedLibraries) -> Vec<&str> {
    let paths = libraries.natives.iter().map(|jar| jar.file.path.as_str());
    paths
        .map(|path| path.rsplit('/').next().unwrap())
        .collect::<Vec<_>>()
}

fn is_on_classpath(libraries: &ResolvedLibraries, name: &str) -> bool {
    let end = format!("/{name}");
    let mut paths = libraries.classpath.iter().map(|file| &file.path);
    paths.any(|path| path.ends_with(&end))
}

/// The names are read off Mojang's file by hand.
#[test]
fn natives_of_1_7_10_are_unpacked_and_stay_off_the_classpath() {
    let mac = context(Os::MacOs, Arch::X86_64, "15.2");
    let windows_32 = context(Os::Windows, Arch::X86, "10.0.19045");
    for (context, natives) in [
        (
            windows(),
            [
                "lwjgl-platform-2.9.1-natives-windows.jar",
                "jinput-platform-2.0.5-natives-windows.jar",
                "twitch-platform-5.16-natives-windows-64.jar",
                "twitch-external-platform-4.5-natives-windows-64.jar",
            ]
            .as_slice(),
        ),
        (
            windows_32,
            &[
                "lwjgl-platform-2.9.1-natives-windows.jar",
                "jinput-platform-2.0.5-natives-windows.jar",
                "twitch-platform-5.16-natives-windows-32.jar",
                "twitch-external-platform-4.5-natives-windows-32.jar",
            ],
        ),
        (
            linux(),
            &[
                "lwjgl-platform-2.9.1-natives-linux.jar",
                "jinput-platform-2.0.5-natives-linux.jar",
            ],
        ),
        (
            mac,
            &[
                "lwjgl-platform-2.9.1-natives-osx.jar",
                "jinput-platform-2.0.5-natives-osx.jar",
                "twitch-platform-5.16-natives-osx.jar",
            ],
        ),
    ] {
        let libraries = resolved(V1_7_10, &context);
        assert_eq!(unpacked(&libraries), natives, "{context:?}");
        for jar in &libraries.natives {
            assert_eq!(jar.exclude, ["META-INF/"]);
        }
        // All of the file's 33 libraries but the four above, on every system.
        assert_eq!(libraries.classpath.len(), 29, "{context:?}");
        for path in libraries.classpath.iter().map(|file| &file.path) {
            assert!(!path.contains("-platform") && !path.contains("natives"));
        }
        assert!(is_on_classpath(&libraries, "lwjgl-2.9.1.jar"));
    }
}

#[test]
fn only_macos_gets_the_older_lwjgl_of_1_12_2() {
    let old = "2.9.2-nightly-20140822";
    let new = "2.9.4-nightly-20150209";
    let mac = context(Os::MacOs, Arch::X86_64, "15.2");
    for (context, wanted, other, natives) in [
        (mac, old, new, "osx"),
        (windows(), new, old, "windows"),
        (linux(), new, old, "linux"),
    ] {
        let libraries = resolved(V1_12_2, &context);
        for name in ["lwjgl", "lwjgl_util"] {
            let has = |version| is_on_classpath(&libraries, &format!("{name}-{version}.jar"));
            assert!(has(wanted) && !has(other), "{name} {context:?}");
        }
        assert_eq!(
            unpacked(&libraries)[0],
            format!("lwjgl-platform-{wanted}-natives-{natives}.jar")
        );
        let natives = unpacked(&libraries).join(" ");
        assert!(!natives.contains(other), "{natives}");
    }
}

/// Forge's own installer makes one jar of its profile, and gives it an empty address.
#[test]
fn a_jar_without_an_address_is_on_the_classpath_and_never_downloaded() {
    let version = merge(parse(FORGE_26_4_1), parse(V26_4_1));
    let folder = tempfile::tempdir().unwrap();
    let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
    let endpoints = Endpoints::mock("http://127.0.0.1:9").unwrap();
    let client = Client::new(endpoints, &user_agent(None), ClientOptions::default()).unwrap();
    let index = serde_json::from_value(json!({"objects": {}})).unwrap();
    let libraries = resolve(&version, &linux()).unwrap();
    let plan = plan::build(&version, &libraries, &index, &paths, &client).unwrap();

    let place = |name: &str| {
        let own = paths
            .libraries()
            .join("net/minecraftforge/forge/26.4.1-68.0.1");
        own.join(format!("forge-26.4.1-68.0.1-{name}.jar"))
    };
    let is_downloaded = |jar: &PathBuf| plan.items.iter().any(|item| item.dest == *jar);
    for (name, wanted) in [("client", false), ("universal", true)] {
        let jar = place(name);
        assert!(plan.classpath.contains(&jar), "{name}");
        assert_eq!(is_downloaded(&jar), wanted, "{name}");
    }
}

fn sha1_of(bytes: &[u8]) -> String {
    let digest: [u8; 20] = Sha1::digest(bytes).into();
    Hash::Sha1(digest).to_string()
}

/// A server that has the given bodies, and the JSON a version lists each one with.
struct Served {
    server: MockServer,
    folder: tempfile::TempDir,
}

impl Served {
    async fn new() -> Self {
        Self {
            server: MockServer::start().await,
            folder: tempfile::tempdir().unwrap(),
        }
    }

    async fn serve(&self, host: &str, name: &str, body: &[u8]) -> Value {
        Mock::given(path(format!("/{host}/{name}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
            .mount(&self.server)
            .await;
        json!({"url": format!("https://{host}/{name}"), "sha1": sha1_of(body), "size": body.len()})
    }

    fn paths(&self) -> DataPaths {
        let paths = DataPaths::current(Some(self.folder.path().join("data"))).unwrap();
        paths.ensure().unwrap();
        paths
    }

    async fn requests(&self) -> usize {
        self.server.received_requests().await.unwrap().len()
    }

    async fn install(&self, version: Version, verify: Verify) -> Result<InstallReport, Error> {
        let endpoints = Endpoints::mock(&self.server.uri()).unwrap();
        let client = Client::new(endpoints, &user_agent(None), ClientOptions::default()).unwrap();
        let paths = self.paths();
        let options = InstallOptions {
            concurrency: 4,
            verify,
        };
        let job = spawn_job(&Handle::current(), move |ctx| async move {
            install(&version, &linux(), &paths, &client, &options, &ctx).await
        });
        job.wait().await
    }
}

fn with(mut base: Value, key: &str, value: &str) -> Value {
    base[key] = value.into();
    base
}

const FIRST: &[u8] = b"an asset two names share";
const SECOND: &[u8] = b"another asset";

/// Two libraries (one of them only native code), a client jar, three assets with two sharing a
/// file, and a logging config.
async fn small_version(served: &Served, index_extra: &str) -> Version {
    let libraries = "libraries.minecraft.net";
    let data = "piston-data.mojang.com";
    let plain = served.serve(libraries, "a/a.jar", b"plain library").await;
    let native = served
        .serve(libraries, "b/b-natives-linux.jar", b"native code")
        .await;
    let client = served.serve(data, "client.jar", b"the game").await;
    let log = served.serve(data, "log.xml", b"<Configuration/>").await;
    let resources = "resources.download.minecraft.net";
    for body in [FIRST, SECOND] {
        let hash = sha1_of(body);
        let name = format!("{}/{hash}", &hash[..2]);
        served.serve(resources, &name, body).await;
    }
    let object = |body: &[u8]| json!({"hash": sha1_of(body), "size": body.len()});
    let mut index = json!({"objects": {
        "lang/one": object(FIRST), "lang/two": object(FIRST), "lang/three": object(SECOND)}});
    if !index_extra.is_empty() {
        index[index_extra] = true.into();
    }
    let index = served
        .serve(
            "piston-meta.mojang.com",
            "7.json",
            index.to_string().as_bytes(),
        )
        .await;

    let version = json!({
        "id": "26.9",
        "mainClass": "Main",
        "arguments": {},
        "libraries": [
            {"name": "a:a:1", "downloads": {"artifact": with(plain, "path", "a/a.jar")}},
            {"name": "b:b:1", "natives": {"linux": "natives-linux"},
             "extract": {"exclude": ["META-INF/"]},
             "downloads": {"classifiers":
                {"natives-linux": with(native, "path", "b/b-natives-linux.jar")}}}
        ],
        "downloads": {"client": client},
        "assetIndex": with(index, "id", "7"),
        "logging": {"client": {"argument": "-Dlog=${path}", "file": with(log, "id", "log.xml")}}
    });
    parse(&version.to_string())
}

fn read(root: &Path, file: &str) -> Vec<u8> {
    fs::read(root.join(file)).unwrap()
}

#[tokio::test]
async fn everything_lands_in_the_official_layout_and_a_second_run_asks_for_nothing() {
    let served = Served::new().await;
    let version = small_version(&served, "").await;
    let root = served.paths().root;

    let report = served
        .install(version.clone(), Verify::Quick)
        .await
        .unwrap();
    assert_eq!(read(&root, "versions/26.9/26.9.jar"), b"the game");
    assert_eq!(read(&root, "libraries/a/a.jar"), b"plain library");
    assert_eq!(
        read(&root, "libraries/b/b-natives-linux.jar"),
        b"native code"
    );
    assert_eq!(
        read(&root, "assets/log_configs/log.xml"),
        b"<Configuration/>"
    );
    assert!(root.join("assets/indexes/7.json").is_file());
    for body in [FIRST, SECOND] {
        let hash = sha1_of(body);
        let object = format!("assets/objects/{}/{hash}", &hash[..2]);
        assert_eq!(read(&root, &object), body);
    }
    // The index, the jar, two libraries, two objects and the log config.
    assert_eq!(report.files_checked, 7);
    assert_eq!(report.files_downloaded, 7);
    assert_eq!(served.requests().await, 7);

    let classpath: Vec<PathBuf> = vec![
        root.join("libraries").join("a").join("a.jar"),
        root.join("versions").join("26.9").join("26.9.jar"),
    ];
    assert_eq!(report.classpath, classpath);
    let [native] = report.natives.as_slice() else {
        panic!("{:?}", report.natives);
    };
    assert_eq!(
        native.path,
        root.join("libraries").join("b").join("b-natives-linux.jar")
    );
    assert_eq!(native.exclude, ["META-INF/"]);
    let log = root.join("assets").join("log_configs").join("log.xml");
    assert_eq!(
        report.log_argument,
        Some(format!("-Dlog={}", log.display()))
    );

    let again = served.install(version, Verify::Quick).await.unwrap();
    assert_eq!(again.files_checked, 7);
    assert_eq!(again.files_downloaded, 0);
    assert_eq!(again.bytes_downloaded, 0);
    assert_eq!(served.requests().await, 7);
}

#[tokio::test]
async fn repair_replaces_a_damaged_file_that_quick_trusts_by_its_size() {
    let served = Served::new().await;
    let version = small_version(&served, "").await;
    let root = served.paths().root;
    served
        .install(version.clone(), Verify::Quick)
        .await
        .unwrap();

    let jar = root.join("versions/26.9/26.9.jar");
    let checked = fs::metadata(&jar).unwrap().modified().unwrap();
    let mut file = fs::OpenOptions::new().write(true).open(&jar).unwrap();
    file.write_all(b"thE").unwrap();
    file.set_modified(checked).unwrap();
    drop(file);

    let quick = served
        .install(version.clone(), Verify::Quick)
        .await
        .unwrap();
    assert_eq!(quick.files_downloaded, 0);
    let full = served.install(version, Verify::Full).await.unwrap();
    assert_eq!(full.files_downloaded, 1);
    assert_eq!(fs::read(&jar).unwrap(), b"the game");
}

#[tokio::test]
async fn a_version_from_before_1_7_10_is_refused_before_anything_downloads() {
    let served = Served::new().await;
    let version = small_version(&served, "").await;
    let of = |kind, time: &str| Version {
        kind: Some(kind),
        release_time: Some(time.to_owned()),
        ..version.clone()
    };
    for (kind, time) in [
        // 1.7.10-pre4, 1.7.2 and b1.7.3. No beta plays, whatever its time.
        (VersionType::Snapshot, "2014-05-14T16:29:23+00:00"),
        (VersionType::Release, "2013-10-25T13:00:00+00:00"),
        (VersionType::OldBeta, "2026-07-07T22:00:00+00:00"),
    ] {
        let version = of(kind, time);
        let err = served.install(version, Verify::Quick).await.unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Unsupported);
        assert_eq!(
            err.sentence(),
            "Prism Rust plays Minecraft 1.7.10 and newer."
        );
    }
    assert_eq!(served.requests().await, 0);

    // 1.7.10 itself, and Forge's file on top of it, with the time Forge gives it.
    let oldest = of(VersionType::Release, "2014-05-14T17:29:23+00:00");
    served.install(oldest, Verify::Quick).await.unwrap();
    let forge = Version {
        inherits_from: Some("1.7.10".to_owned()),
        ..of(VersionType::Release, "1960-01-01T00:00:00-0700")
    };
    served.install(forge, Verify::Quick).await.unwrap();
}

#[tokio::test]
async fn asset_layouts_from_before_1_7_3_are_refused() {
    for layout in ["virtual", "map_to_resources"] {
        let served = Served::new().await;
        let version = small_version(&served, layout).await;
        let err = served.install(version, Verify::Quick).await.unwrap_err();
        assert_eq!(
            err.sentence(),
            "Minecraft 26.9 comes in a later update of Prism Rust.",
            "{layout}"
        );
        // Only the index, which says so.
        assert_eq!(served.requests().await, 1, "{layout}");
    }
}

/// Reads the file again and compares it with what Mojang lists, without the download engine.
fn rehash(path: &Path, listed: &RemoteFile) {
    let bytes = fs::read(path).unwrap();
    assert_eq!(listed.size, Some(bytes.len() as u64), "{}", path.display());
    assert_eq!(
        listed.sha1.map(|hash| hash.to_string()),
        Some(sha1_of(&bytes)),
        "{}",
        path.display()
    );
}

fn rehash_all(version: &Version, context: &RuleContext, paths: &DataPaths) -> u64 {
    let id = &version.id;
    let jar = paths.versions().join(id).join(format!("{id}.jar"));
    rehash(&jar, version.downloads.client.as_ref().unwrap());
    let libraries = resolve(version, context).unwrap();
    let natives = libraries.natives.iter().map(|jar| &jar.file);
    let mut files = 1;
    for library in libraries.classpath.iter().chain(natives) {
        let listed = RemoteFile {
            path: None,
            url: library.url.clone(),
            sha1: library.sha1,
            size: library.size,
        };
        rehash(&paths.libraries().join(&library.path), &listed);
        files += 1;
    }
    let index = version.asset_index.as_ref().unwrap();
    let file = paths
        .assets()
        .join("indexes")
        .join(format!("{}.json", index.id));
    rehash(&file, &index.file);
    files += 1;
    let listed: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    let mut seen = std::collections::HashSet::new();
    for object in listed["objects"].as_object().unwrap().values() {
        let hash = object["hash"].as_str().unwrap();
        if !seen.insert(hash.to_owned()) {
            continue;
        }
        let bytes = fs::read(paths.assets().join("objects").join(&hash[..2]).join(hash)).unwrap();
        assert_eq!(object["size"].as_u64(), Some(bytes.len() as u64), "{hash}");
        assert_eq!(sha1_of(&bytes), hash);
        files += 1;
    }
    let log = &version.logging.client.as_ref().unwrap().file;
    rehash(&paths.assets().join("log_configs").join(&log.id), &log.file);
    files + 1
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "downloads about a gigabyte from Mojang"]
async fn live_install_vanilla() {
    let started = std::time::Instant::now();
    let folder = tempfile::tempdir().unwrap();
    let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
    paths.ensure().unwrap();
    let client = Client::new(
        Endpoints::live().unwrap(),
        &user_agent(None),
        ClientOptions::default(),
    )
    .unwrap();
    let context = context(
        Platform::current().unwrap().os,
        Platform::current().unwrap().arch,
        &os_version(),
    );
    let manifest = VersionManifest::load(&client, &paths).await.unwrap();

    let mut downloaded = 0;
    for id in [manifest.latest.release.as_str(), "1.16.5"] {
        let version = Version::load(id, &client, &paths).await.unwrap();
        let options = InstallOptions {
            concurrency: 6,
            verify: Verify::Quick,
        };
        let job = {
            let (version, context, paths, client) = (
                version.clone(),
                context.clone(),
                paths.clone(),
                client.clone(),
            );
            spawn_job(&Handle::current(), move |ctx| async move {
                install(&version, &context, &paths, &client, &options, &ctx).await
            })
        };
        let report = job.wait().await.unwrap();
        downloaded += report.bytes_downloaded;
        let files = rehash_all(&version, &context, &paths);
        // Every file of this version, and no other, was part of the install.
        assert_eq!(files, report.files_checked, "{id}");
        writeln!(
            std::io::stderr(),
            "{id}: {files} files rehashed, {} bytes downloaded",
            report.bytes_downloaded
        )
        .unwrap();
    }
    writeln!(
        std::io::stderr(),
        "live install: {} MB in {} s",
        downloaded / 1_000_000,
        started.elapsed().as_secs()
    )
    .unwrap();
}

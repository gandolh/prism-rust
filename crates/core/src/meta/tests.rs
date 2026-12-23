//! Mojang's own files, recorded by `cargo xtask fixtures`.

use super::manifest::{ManifestEntry, VersionManifest, VersionSupport, VersionType};
use super::merge::merge;
use super::rules::{Features, RuleContext};
use super::version::{Arg, Version};
use crate::net::client::Client;
use crate::paths::DataPaths;
use crate::platform::{Arch, Os, Platform};

macro_rules! recorded {
    ($($id:literal,)+) => {
        [$(($id, include_str!(concat!("../../tests/fixtures/versions/", $id, ".json")))),+]
    };
}

const VERSIONS: [(&str, &str); 10] = recorded![
    "1.7.10",
    "1.12.2",
    "1.13",
    "1.14 Pre-Release 1",
    "1.16.5",
    "1.18.2",
    "1.19",
    "1.20.1",
    "1.21.1",
    "26.4.1",
];

fn version(id: &str) -> Version {
    let (_, text) = VERSIONS.iter().find(|(name, _)| *name == id).unwrap();
    serde_json::from_str(text).unwrap()
}

fn manifest() -> VersionManifest {
    let text = include_str!("../../tests/fixtures/version_manifest_v2.json");
    serde_json::from_str(text).unwrap()
}

fn on(os: Os, arch: Arch, os_version: &str) -> RuleContext {
    RuleContext {
        platform: Platform { os, arch },
        os_version: os_version.to_owned(),
        features: Features::default(),
    }
}

fn windows(os_version: &str) -> RuleContext {
    on(Os::Windows, Arch::X86_64, os_version)
}

fn linux() -> RuleContext {
    on(Os::Linux, Arch::X86_64, "6.8.0-49-generic")
}

fn mac() -> RuleContext {
    on(Os::MacOs, Arch::Aarch64, "15.2")
}

fn values<'a>(args: &'a [Arg], context: &RuleContext) -> Vec<&'a str> {
    let values = args.iter().flat_map(|arg| arg.values(context));
    values.map(String::as_str).collect()
}

/// Nothing here names the newest version or the exact count: both change with every recording.
#[test]
fn mojangs_list_parses_whole_and_in_order() {
    let manifest = manifest();
    assert!(manifest.versions.len() >= 936);
    manifest.find(&manifest.latest.release).unwrap();
    manifest.find(&manifest.latest.snapshot).unwrap();

    let entry = manifest.find("17w43a").unwrap();
    assert_eq!(entry.kind, VersionType::Snapshot);
    assert_eq!(entry.release_time, "2017-10-25T14:43:50+00:00");
    assert!(entry.time > entry.release_time, "changed since: {entry:?}");
    assert_eq!(
        entry.url.as_str(),
        format!(
            "https://piston-meta.mojang.com/v1/packages/{}/17w43a.json",
            entry.sha1
        )
    );
    let oldest = manifest.versions.last().unwrap();
    assert_eq!(oldest.id, "rd-132211");
    assert_eq!(oldest.kind, VersionType::OldAlpha);

    // `support` and later comparisons read times as text, which needs them all in UTC.
    let times = manifest.versions.iter().map(|entry| &entry.release_time);
    assert!(
        times
            .clone()
            .all(|time| time.len() == 25 && time.ends_with("+00:00"))
    );
    assert!(times.is_sorted_by(|newer, older| newer >= older));
}

#[test]
fn everything_from_1_7_10_on_is_playable() {
    let manifest = manifest();
    for (id, support) in [
        ("26.4.1", VersionSupport::Playable),
        ("26.4.1-rc-4", VersionSupport::Playable),
        ("1.14 Pre-Release 1", VersionSupport::Playable),
        ("17w43a", VersionSupport::Playable),
        ("1.12.2", VersionSupport::Playable),
        ("14w20a", VersionSupport::Playable),
        ("1.7.10", VersionSupport::Playable),
        ("1.7.10-pre4", VersionSupport::Never),
        ("14w19a", VersionSupport::Never),
        ("1.7.2", VersionSupport::Never),
        ("1.6.4", VersionSupport::Never),
        ("b1.7.3", VersionSupport::Never),
        ("rd-132211", VersionSupport::Never),
    ] {
        assert_eq!(manifest.find(id).unwrap().support(), support, "{id}");
    }

    let playable = |entry: &&ManifestEntry| {
        entry.kind == VersionType::Release && entry.support() == VersionSupport::Playable
    };
    let releases: Vec<&str> = (manifest.versions.iter().filter(playable))
        .map(|entry| entry.id.as_str())
        .collect();
    // Counted in the list by hand. The ones before them change with every recording.
    let first_old = releases.iter().position(|id| *id == "1.12.2").unwrap();
    assert_eq!(releases[first_old - 1], "1.13");
    assert_eq!(releases.len() - first_old, 25);
    assert_eq!(releases.last(), Some(&"1.7.10"));
}

#[test]
fn every_recorded_version_parses() {
    for (id, is_modern, libraries, java) in [
        ("1.7.10", false, 33, "jre-legacy"),
        ("1.12.2", false, 39, "jre-legacy"),
        ("1.13", true, 45, "jre-legacy"),
        ("1.14 Pre-Release 1", true, 42, "jre-legacy"),
        ("1.16.5", true, 57, "jre-legacy"),
        ("1.18.2", true, 60, "java-runtime-beta"),
        ("1.19", true, 88, "java-runtime-gamma"),
        ("1.20.1", true, 88, "java-runtime-gamma"),
        ("1.21.1", true, 97, "java-runtime-delta"),
        ("26.4.1", true, 115, "java-runtime-epsilon"),
    ] {
        let version = version(id);
        assert_eq!(version.id, id);
        assert_eq!(version.main_class, "net.minecraft.client.main.Main", "{id}");
        assert_eq!(version.is_modern(), is_modern, "{id}");
        assert_eq!(version.minecraft_arguments.is_some(), !is_modern, "{id}");
        assert_eq!(version.libraries.len(), libraries, "{id}");
        assert_eq!(version.java_version.unwrap().component, java, "{id}");
        assert!(version.logging.client.is_some(), "{id}");
        let index = version.asset_index.unwrap();
        assert_eq!(version.assets, Some(index.id), "{id}");

        let mut files = vec![version.downloads.client.unwrap(), index.file];
        for library in version.libraries {
            let downloads = library.downloads.unwrap();
            files.extend(downloads.artifact);
            files.extend(downloads.classifiers.into_values());
        }
        for file in files {
            let whole = file.url.is_some() && file.sha1.is_some() && file.size.is_some();
            assert!(whole, "{id}: {file:?}");
        }
    }
}

#[test]
fn a_version_file_says_where_everything_is() {
    let new = version("26.4.1");
    let index = new.asset_index.unwrap();
    assert_eq!(index.id, "36");
    assert_eq!(index.total_size, Some(485_393_412));
    assert_eq!(index.file.size, Some(626_816));
    assert_eq!(
        index.file.sha1.unwrap().to_string(),
        "0ce67b61b37acccf33b9851b92095c2b8343f9a9"
    );
    let log = new.logging.client.unwrap();
    assert_eq!(log.argument, "-Dlog4j.configurationFile=${path}");
    assert_eq!(log.file.id, "client-1.21.2.xml");
    assert_eq!(log.file.file.size, Some(1073));

    // The only Twitch entry with a different file for 32-bit Windows, and no jar for the classpath.
    let old = version("1.7.10");
    let mut libraries = old.libraries.iter();
    let twitch = libraries
        .find(|library| library.name == "tv.twitch:twitch-platform:5.16")
        .unwrap();
    assert_eq!(twitch.natives["windows"], "natives-windows-${arch}");
    assert_eq!(twitch.extract.exclude, ["META-INF/"]);
    let downloads = twitch.downloads.as_ref().unwrap();
    assert_eq!(downloads.artifact, None);
    assert!(downloads.classifiers.contains_key("natives-windows-32"));
    assert!(!twitch.applies(&linux()));
    assert!(twitch.applies(&windows("10.0.19045")));
}

#[test]
fn the_garbage_collector_follows_the_system_and_its_build() {
    let arguments = version("26.4.1").arguments.unwrap();
    let everywhere = [
        "-XX:ErgoHeapSizeLimit=4G",
        "-XX:MaxRAMPercentage=25",
        "-XX:+UseCompactObjectHeaders",
        "-XX:+AlwaysPreTouch",
        "-XX:+UseStringDeduplication",
    ];
    let zgc = ["-XX:+UseZGC"].as_slice();
    let g1 = [
        "-XX:+UnlockExperimentalVMOptions",
        "-XX:+UseG1GC",
        "-XX:G1NewSizePercent=20",
        "-XX:G1ReservePercent=20",
        "-XX:MaxGCPauseMillis=50",
        "-XX:G1HeapRegionSize=32M",
    ]
    .as_slice();
    for (context, collector) in [
        (linux(), zgc),
        (mac(), zgc),
        (windows("10.0.17134"), zgc),
        (windows("10.0.22631"), zgc),
        (windows("10.0.17133"), g1),
        (windows("6.1.7601"), g1),
    ] {
        assert_eq!(
            values(&arguments.default_user_jvm, &context),
            [everywhere.as_slice(), collector].concat(),
            "{context:?}"
        );
    }
}

#[test]
fn java_and_game_arguments_follow_the_context() {
    let arguments = version("1.13").arguments.unwrap();
    let on_windows_10 = values(&arguments.jvm, &windows("10.0.19045"));
    assert_eq!(
        on_windows_10[..3],
        [
            "-XX:HeapDumpPath=MojangTricksIntelDriversForPerformance_javaw.exe_minecraft.exe.heapdump",
            "-Dos.name=Windows 10",
            "-Dos.version=10.0"
        ]
    );
    let on_windows_7 = values(&arguments.jvm, &windows("6.1.7601"));
    assert_eq!(on_windows_7.len(), on_windows_10.len() - 2);
    assert!(!on_windows_10.contains(&"-Xss1M"));
    let on_32_bit = on(Os::Windows, Arch::X86, "10.0.19045");
    assert!(values(&arguments.jvm, &on_32_bit).contains(&"-Xss1M"));
    assert_eq!(values(&arguments.jvm, &mac())[0], "-XstartOnFirstThread");

    let plain = values(&arguments.game, &linux());
    let sized = RuleContext {
        features: Features::from([("has_custom_resolution", true)]),
        ..linux()
    };
    let size = [
        "--width",
        "${resolution_width}",
        "--height",
        "${resolution_height}",
    ];
    assert_eq!(
        values(&arguments.game, &sized),
        [plain.as_slice(), &size].concat()
    );
}

/// The vanilla file lists each LWJGL version twice, once more for its native code. A game that lost
/// that entry couldn't open its window.
#[test]
fn a_loader_on_top_keeps_both_of_a_vanilla_librarys_entries() {
    let loader = r#"{"id": "loader", "inheritsFrom": "1.16.5", "mainClass": "Loader",
        "libraries": [{"name": "org.apache.logging.log4j:log4j-core:2.17.1"}]}"#;
    let merged = merge(serde_json::from_str(loader).unwrap(), version("1.16.5"));
    let named = |start: &str| -> Vec<&str> {
        let names = merged.libraries.iter().map(|library| library.name.as_str());
        names.filter(|name| name.starts_with(start)).collect()
    };
    assert_eq!(merged.libraries.len(), 57);
    assert_eq!(
        named("org.apache.logging.log4j:log4j-core:"),
        ["org.apache.logging.log4j:log4j-core:2.17.1"]
    );
    assert_eq!(
        named("org.lwjgl:lwjgl:"),
        [
            "org.lwjgl:lwjgl:3.2.1",
            "org.lwjgl:lwjgl:3.2.2",
            "org.lwjgl:lwjgl:3.2.1",
            "org.lwjgl:lwjgl:3.2.2"
        ]
    );
}

/// `counts` are for Windows, Linux and macOS, counted in the file without this code.
fn snapshot_applying_libraries(id: &str, counts: [usize; 3]) {
    let version = version(id);
    let contexts = [
        ("windows_x86_64", windows("10.0.19045")),
        ("linux_x86_64", linux()),
        ("macos_aarch64", mac()),
    ];
    for ((name, context), count) in contexts.into_iter().zip(counts) {
        let applying = version
            .libraries
            .iter()
            .filter(|library| library.applies(&context));
        let names: Vec<&str> = applying.map(|library| library.name.as_str()).collect();
        assert_eq!(names.len(), count, "{id} on {name}");
        insta::assert_snapshot!(format!("libraries_{id}_{name}"), names.join("\n"));
    }
}

#[test]
fn snapshot_libraries_of_1_16_5() {
    snapshot_applying_libraries("1.16.5", [41, 41, 43]);
}

#[test]
fn snapshot_libraries_of_26_4_1() {
    snapshot_applying_libraries("26.4.1", [75, 67, 81]);
}

/// A job's future moves between threads. Compiling is the whole test.
#[test]
fn a_job_can_load_a_version() {
    fn moves<T: Send>(_: T) {}
    let _load = |client: Client, paths: DataPaths| {
        moves(async move { Version::load("26.4.1", &client, &paths).await });
    };
}

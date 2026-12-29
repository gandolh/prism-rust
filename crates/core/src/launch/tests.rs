use std::path::PathBuf;

use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use tokio::runtime::Handle;
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::args::{JoinTarget, Launch, LaunchCommand, build};
use super::{LaunchProfile, PlayRequest, Source, classpath, offline, play};
use crate::build_info::{BuildInfo, user_agent};
use crate::endpoints::Endpoints;
use crate::error::{Error, ErrorKind};
use crate::install::{libraries, plan};
use crate::java::java_executable;
use crate::meta::merge::merge;
use crate::meta::rules::{Features, RuleContext};
use crate::meta::version::Version;
use crate::net::client::{Client, ClientOptions};
use crate::net::download::Hash;
use crate::paths::DataPaths;
use crate::platform::{Arch, Os, Platform};

const V1_7_10: &str = include_str!("../../tests/fixtures/versions/1.7.10.json");
const V1_12_2: &str = include_str!("../../tests/fixtures/versions/1.12.2.json");
const V1_13: &str = include_str!("../../tests/fixtures/versions/1.13.json");
const V1_13_2: &str = include_str!("../../tests/fixtures/versions/1.13.2.json");
const V1_14_4: &str = include_str!("../../tests/fixtures/versions/1.14.4.json");
const V1_16_5: &str = include_str!("../../tests/fixtures/versions/1.16.5.json");
const V1_19_4: &str = include_str!("../../tests/fixtures/versions/1.19.4.json");
const V1_20_1: &str = include_str!("../../tests/fixtures/versions/1.20.1.json");
const V1_21_1: &str = include_str!("../../tests/fixtures/versions/1.21.1.json");
const V26_4_1: &str = include_str!("../../tests/fixtures/versions/26.4.1.json");

const FABRIC_1_20_1: &str = include_str!("../../tests/fixtures/loader/fabric/profile-1.20.1.json");
const FABRIC_26_4_1: &str = include_str!("../../tests/fixtures/loader/fabric/profile-26.4.1.json");
const QUILT_1_20_1: &str = include_str!("../../tests/fixtures/loader/quilt/profile-1.20.1.json");
const QUILT_26_4_1: &str = include_str!("../../tests/fixtures/loader/quilt/profile-26.4.1.json");
/// The installer's own list, which holds the version file in the oldest ones.
const FORGE_1_7_10: &str = include_str!(
    "../../tests/fixtures/forge/forge-1.7.10-10.13.4.1614-1.7.10/install_profile.json"
);
const FORGE_1_12_2: &str =
    include_str!("../../tests/fixtures/forge/forge-1.12.2-14.23.5.2847/install_profile.json");
const LATE_FORGE_1_12_2: &str =
    include_str!("../../tests/fixtures/forge/forge-1.12.2-14.23.5.2859/version.json");
const FORGE_1_13_2: &str =
    include_str!("../../tests/fixtures/forge/forge-1.13.2-25.0.223/version.json");
const FORGE_1_14_4: &str =
    include_str!("../../tests/fixtures/forge/forge-1.14.4-28.2.26/version.json");
const FORGE_1_16_5: &str =
    include_str!("../../tests/fixtures/forge/forge-1.16.5-36.2.34/version.json");
const FORGE_1_20_1: &str =
    include_str!("../../tests/fixtures/forge/forge-1.20.1-47.4.32/version.json");
const FORGE_26_4_1: &str =
    include_str!("../../tests/fixtures/forge/forge-26.4.1-68.0.1/version.json");
const NEOFORGE_21_1_268: &str =
    include_str!("../../tests/fixtures/forge/neoforge-21.1.268/version.json");

fn client(server: &str) -> Client {
    let endpoints = Endpoints::mock(server).unwrap();
    Client::new(endpoints, &user_agent(None), ClientOptions::default()).unwrap()
}

/// Where the game and its files are in these tests. A made-up computer: nothing is read or written.
struct Computer {
    rule_ctx: RuleContext,
    root: String,
    join: Option<JoinTarget>,
}

fn computer(os: Os, os_version: &str, root: &str) -> Computer {
    let platform = Platform {
        os,
        arch: Arch::X86_64,
    };
    Computer {
        rule_ctx: RuleContext {
            platform,
            os_version: os_version.to_owned(),
            features: Features::default(),
        },
        root: root.to_owned(),
        join: None,
    }
}

fn linux() -> Computer {
    computer(Os::Linux, "6.8.0", "/data")
}

fn windows() -> Computer {
    computer(Os::Windows, "10.0.19045", "C:/Data")
}

fn windows_7() -> Computer {
    computer(Os::Windows, "6.1.7601", "C:/Data")
}

fn mac() -> Computer {
    computer(Os::MacOs, "15.2", "/data")
}

/// The command of a whole start, from Mojang's file, as `play` builds it.
fn command(
    version: &str,
    computer: &Computer,
    memory_mb: Option<u32>,
) -> Result<LaunchCommand, Error> {
    command_of(&parsed(version), computer, memory_mb)
}

fn parsed(version: &str) -> Version {
    serde_json::from_str(version).unwrap()
}

/// [`command`] with a loader's profile on top of the game.
fn modded(profile: &str, game: &str, computer: &Computer) -> LaunchCommand {
    command_of(&merge(parsed(profile), parsed(game)), computer, None).unwrap()
}

/// The version file inside one of the oldest installers' lists.
fn version_info(profile: &str) -> String {
    let mut profile: Value = serde_json::from_str(profile).unwrap();
    profile["versionInfo"].take().to_string()
}

fn command_of(
    version: &Version,
    computer: &Computer,
    memory_mb: Option<u32>,
) -> Result<LaunchCommand, Error> {
    command_logging_to(version, computer, memory_mb, None)
}

/// [`command_of`] with this in place of the version's own argument for its log.
fn command_logging_to(
    version: &Version,
    computer: &Computer,
    memory_mb: Option<u32>,
    log: Option<&str>,
) -> Result<LaunchCommand, Error> {
    let paths = DataPaths {
        root: PathBuf::from(&computer.root),
        cache: PathBuf::from(&computer.root),
        portable: false,
    };
    let libraries = libraries::resolve(version, &computer.rule_ctx).unwrap();
    let index = serde_json::from_value(json!({"objects": {}})).unwrap();
    let client = client("http://127.0.0.1:9");
    let mut plan = plan::build(version, &libraries, &index, &paths, &client).unwrap();
    classpath::rename_game_jar(version, &computer.rule_ctx, &paths, &mut plan.classpath);
    build(&Launch {
        version,
        rule_ctx: &computer.rule_ctx,
        paths: &paths,
        game_dir: &paths.root.join("My Games"),
        java: &java_executable(&paths.root.join("java"), computer.rule_ctx.platform.os),
        player: &offline::player("Steve").unwrap(),
        memory_mb,
        automatic_mb: 4096,
        classpath: &plan.classpath,
        log_argument: log.or(plan.log_argument.as_deref()),
        join: computer.join.as_ref(),
    })
}

/// One argument a line, and one jar. The launcher's own version is left out: it changes.
fn listing(command: &LaunchCommand, separator: char) -> String {
    let version = format!("launcher.version={}", BuildInfo::current().version);
    let words = command.redacted().join("\n");
    words
        .replace(&version, "launcher.version=<version>")
        .replace(&format!(".jar{separator}"), &format!(".jar{separator}\n  "))
}

macro_rules! snapshots {
    ($($name:ident: $version:ident, $computer:ident, $separator:literal;)+) => {
        $(
            #[test]
            fn $name() {
                let command = command($version, &$computer(), None).unwrap();
                insta::assert_snapshot!(listing(&command, $separator));
            }
        )+
    };
}

snapshots! {
    snapshot_1_7_10_on_linux: V1_7_10, linux, ':';
    snapshot_1_7_10_on_macos: V1_7_10, mac, ':';
    snapshot_1_7_10_on_windows_10: V1_7_10, windows, ';';
    snapshot_1_7_10_on_windows_7: V1_7_10, windows_7, ';';
    snapshot_1_12_2_on_linux: V1_12_2, linux, ':';
    snapshot_1_12_2_on_macos: V1_12_2, mac, ':';
    snapshot_1_12_2_on_windows_10: V1_12_2, windows, ';';
    snapshot_1_12_2_on_windows_7: V1_12_2, windows_7, ';';
    snapshot_1_16_5_on_linux: V1_16_5, linux, ':';
    snapshot_1_16_5_on_windows: V1_16_5, windows, ';';
    snapshot_26_4_1_on_linux: V26_4_1, linux, ':';
    snapshot_26_4_1_on_windows: V26_4_1, windows, ';';
}

#[test]
fn snapshot_fabric_1_20_1_on_linux() {
    let command = modded(FABRIC_1_20_1, V1_20_1, &linux());
    insta::assert_snapshot!(listing(&command, ':'));
}

#[test]
fn snapshot_fabric_1_20_1_on_windows() {
    let command = modded(FABRIC_1_20_1, V1_20_1, &windows());
    insta::assert_snapshot!(listing(&command, ';'));
}

#[test]
fn snapshot_forge_1_7_10_on_linux() {
    let command = modded(&version_info(FORGE_1_7_10), V1_7_10, &linux());
    insta::assert_snapshot!(listing(&command, ':'));
}

#[test]
fn snapshot_forge_1_7_10_on_windows() {
    let command = modded(&version_info(FORGE_1_7_10), V1_7_10, &windows());
    insta::assert_snapshot!(listing(&command, ';'));
}

#[test]
fn snapshot_forge_1_12_2_on_linux() {
    let command = modded(&version_info(FORGE_1_12_2), V1_12_2, &linux());
    insta::assert_snapshot!(listing(&command, ':'));
}

#[test]
fn snapshot_forge_1_12_2_on_windows() {
    let command = modded(&version_info(FORGE_1_12_2), V1_12_2, &windows());
    insta::assert_snapshot!(listing(&command, ';'));
}

#[test]
fn snapshot_late_forge_1_12_2_on_linux() {
    let command = modded(LATE_FORGE_1_12_2, V1_12_2, &linux());
    insta::assert_snapshot!(listing(&command, ':'));
}

#[test]
fn snapshot_late_forge_1_12_2_on_windows() {
    let command = modded(LATE_FORGE_1_12_2, V1_12_2, &windows());
    insta::assert_snapshot!(listing(&command, ';'));
}

#[test]
fn snapshot_forge_1_16_5_on_linux() {
    let command = modded(FORGE_1_16_5, V1_16_5, &linux());
    insta::assert_snapshot!(listing(&command, ':'));
}

#[test]
fn snapshot_forge_1_16_5_on_windows() {
    let command = modded(FORGE_1_16_5, V1_16_5, &windows());
    insta::assert_snapshot!(listing(&command, ';'));
}

#[test]
fn snapshot_forge_1_20_1_on_linux() {
    let command = modded(FORGE_1_20_1, V1_20_1, &linux());
    insta::assert_snapshot!(listing(&command, ':'));
}

#[test]
fn snapshot_forge_1_20_1_on_windows() {
    let command = modded(FORGE_1_20_1, V1_20_1, &windows());
    insta::assert_snapshot!(listing(&command, ';'));
}

#[test]
fn snapshot_neoforge_21_1_268_on_linux() {
    let command = modded(NEOFORGE_21_1_268, V1_21_1, &linux());
    insta::assert_snapshot!(listing(&command, ':'));
}

#[test]
fn snapshot_neoforge_21_1_268_on_windows() {
    let command = modded(NEOFORGE_21_1_268, V1_21_1, &windows());
    insta::assert_snapshot!(listing(&command, ';'));
}

/// `group/artifact` and the classifier of a jar in the libraries folder, without its version.
fn without_version(jar: &str) -> String {
    let parts: Vec<&str> = jar.split('/').collect();
    let [group @ .., artifact, version, file] = parts.as_slice() else {
        panic!("{jar}");
    };
    let classifier = file
        .strip_prefix(&format!("{artifact}-{version}"))
        .unwrap_or_else(|| panic!("{jar}"));
    format!("{}/{artifact}{classifier}", group.join("/"))
}

#[test]
fn a_game_joins_a_server_the_way_its_version_can() {
    let join = Some(JoinTarget {
        host: "localhost".to_owned(),
        port: 25570,
    });
    let joining = Computer { join, ..linux() };
    let last = |command: LaunchCommand| {
        let args = command.args;
        args[args.len() - 4..].join(" ")
    };
    // 1.20 brought Quick Play, and a loader's file doesn't take it away.
    let quick = "--quickPlayMultiplayer localhost:25570";
    let new = command(V1_20_1, &joining, None).unwrap();
    for command in [&new, &modded(FABRIC_1_20_1, V1_20_1, &joining)] {
        assert_eq!(
            after(command, "--quickPlayMultiplayer"),
            Some("localhost:25570")
        );
        assert!(!has(command, "--server") && !has(command, "--port"));
        assert!(!has(command, "--quickPlaySingleplayer") && !has(command, "--quickPlayRealms"));
        assert!(!has(command, "--demo") && !has(command, "--width"));
    }
    assert!(last(new).ends_with(quick));
    for version in [V1_19_4, V1_12_2] {
        let old = command(version, &joining, None).unwrap();
        assert!(!has(&old, "--quickPlayMultiplayer"));
        assert_eq!(last(old), "--server localhost --port 25570");
    }
    for version in [V1_20_1, V1_19_4] {
        let alone = command(version, &linux(), None).unwrap();
        for flag in ["--quickPlayMultiplayer", "--server", "--port"] {
            assert!(!has(&alone, flag), "{flag}");
        }
    }
}

#[test]
fn a_loader_starts_in_the_games_place_with_every_library_once() {
    let emulated = "-DFabricMcEmu= net.minecraft.client.main.Main ";
    let fabric = "net.fabricmc.loader.impl.launch.knot.KnotClient";
    let quilt = "org.quiltmc.loader.impl.launch.knot.KnotClient";
    for (profile, id, game, version, main_class, has_intermediary) in [
        (
            FABRIC_1_20_1,
            "fabric-loader-0.20.1-1.20.1",
            V1_20_1,
            "1.20.1",
            fabric,
            true,
        ),
        (
            FABRIC_26_4_1,
            "fabric-loader-0.20.1-26.4.1",
            V26_4_1,
            "26.4.1",
            fabric,
            false,
        ),
        (
            QUILT_1_20_1,
            "quilt-loader-0.30.1-1.20.1",
            V1_20_1,
            "1.20.1",
            quilt,
            true,
        ),
        (
            QUILT_26_4_1,
            "quilt-loader-0.30.1-26.4.1",
            V26_4_1,
            "26.4.1",
            quilt,
            false,
        ),
    ] {
        for (computer, separator) in [(linux(), ':'), (windows(), ';')] {
            let command = modded(profile, game, &computer);
            assert!(has(&command, main_class), "{id}");
            assert!(!has(&command, "net.minecraft.client.main.Main"), "{id}");
            assert_eq!(has(&command, emulated), main_class == fabric, "{id}");
            assert_eq!(after(&command, "--version"), Some(id));
            assert_eq!(after(&command, "--username"), Some("Steve"));

            let classpath = after(&command, "-cp").unwrap();
            let mut jars: Vec<&str> = classpath.split(separator).collect();
            // The game's own, which every loader shares.
            let root = &computer.root;
            let game_jar = format!("{root}/versions/{version}/{version}.jar");
            assert_eq!(jars.pop().map(|jar| jar.replace('\\', "/")), Some(game_jar));
            let mut names: Vec<String> = jars
                .iter()
                .map(|jar| jar.replace('\\', "/"))
                .map(|jar| {
                    without_version(jar.strip_prefix(&format!("{root}/libraries/")).unwrap())
                })
                .collect();
            names.sort();
            let twice: Vec<_> = names.windows(2).filter(|two| two[0] == two[1]).collect();
            assert!(twice.is_empty(), "{twice:?}");
            let intermediary = names.iter().any(|name| name.contains("/intermediary"));
            assert_eq!(intermediary, has_intermediary, "{id}");
        }
    }
}

/// The jars after a flag, with `/` between the folders.
fn jars_after(command: &LaunchCommand, flag: &str, separator: char) -> Vec<String> {
    let jars = after(command, flag).unwrap().split(separator);
    jars.map(|jar| jar.replace('\\', "/")).collect()
}

/// FML looks for its own jars under `libraryDirectory`, and Java for the first ones on `-p`.
#[test]
fn a_forge_finds_its_modules_in_the_libraries_folder() {
    for (profile, game, count) in [(FORGE_1_20_1, V1_20_1, 8), (NEOFORGE_21_1_268, V1_21_1, 8)] {
        for (computer, separator) in [(linux(), ':'), (windows(), ';')] {
            let command = modded(profile, game, &computer);
            let left: Vec<_> = command.args.iter().filter(|a| a.contains("${")).collect();
            assert!(left.is_empty(), "{left:?}");
            let libraries = format!("{}/libraries", computer.root);
            let modules = jars_after(&command, "-p", separator);
            assert_eq!(modules.len(), count);
            for module in &modules {
                let is_one =
                    module.starts_with(&format!("{libraries}/")) && module.ends_with(".jar");
                assert!(
                    is_one && module.matches(&*libraries).count() == 1,
                    "{module}"
                );
            }
            let folder = command
                .args
                .iter()
                .find_map(|arg| arg.strip_prefix("-DlibraryDirectory="));
            assert_eq!(
                folder.map(|folder| folder.replace('\\', "/")),
                Some(libraries)
            );
        }
    }
}

/// Forge 1.20.1 and NeoForge 21.1 name in `-DignoreList` the jar to leave out. Forge 26 and Fabric
/// have no such list.
#[test]
fn the_games_own_jar_has_the_loaders_name_where_an_ignore_list_asks_for_it() {
    for (profile, game, name) in [
        (FORGE_1_20_1, V1_20_1, "1.20.1-forge-47.4.32"),
        (NEOFORGE_21_1_268, V1_21_1, "neoforge-21.1.268"),
        (FORGE_26_4_1, V26_4_1, "26.4.1"),
        (FABRIC_1_20_1, V1_20_1, "1.20.1"),
    ] {
        for (computer, separator) in [(linux(), ':'), (windows(), ';')] {
            let command = modded(profile, game, &computer);
            let jars = jars_after(&command, "-cp", separator);
            let versions = format!("{}/versions/", computer.root);
            let own: Vec<_> = jars
                .iter()
                .filter(|jar| jar.starts_with(&versions))
                .collect();
            assert_eq!(own, [&format!("{versions}{name}/{name}.jar")]);
            assert_eq!(jars.last(), Some(own[0]));
            let ignored = command
                .args
                .iter()
                .find(|arg| arg.starts_with("-DignoreList="));
            let is_ignored = ignored.is_some_and(|arg| arg.ends_with(&format!(",{name}.jar")));
            assert_eq!(is_ignored, name.contains("forge"), "{ignored:?}");
        }
    }
}

/// An ignore list that names other jars says nothing about the game's.
#[test]
fn another_ignore_list_leaves_the_games_jar_where_it_is() {
    let profile = FORGE_1_20_1.replace(",${version_name}.jar", ",${version_name}-extra.jar");
    assert_ne!(profile, FORGE_1_20_1);
    let command = modded(&profile, V1_20_1, &linux());
    let jars = jars_after(&command, "-cp", ':');
    assert_eq!(jars.last().unwrap(), "/data/versions/1.20.1/1.20.1.jar");
}

/// The game lists guava 33.8.0 and Forge 33.6.0. Two of them would stop the game at its start.
#[test]
fn a_library_of_forge_takes_the_place_of_the_games() {
    let command = modded(FORGE_26_4_1, V26_4_1, &linux());
    let jars = jars_after(&command, "-cp", ':');
    let guava: Vec<_> = jars
        .iter()
        .filter(|jar| jar.contains("/guava/guava/"))
        .collect();
    let forges = "/data/libraries/com/google/guava/guava/33.6.0-jre/guava-33.6.0-jre.jar";
    assert_eq!(guava, [forges]);
}

fn has(command: &LaunchCommand, arg: &str) -> bool {
    command.args.iter().any(|one| one == arg)
}

/// The value after a flag.
fn after<'a>(command: &'a LaunchCommand, flag: &str) -> Option<&'a str> {
    let at = command.args.iter().position(|arg| arg == flag)?;
    command.args.get(at + 1).map(String::as_str)
}

#[test]
fn what_a_system_needs_is_on_its_command_line_only() {
    let old = command(V1_16_5, &windows(), None).unwrap();
    assert!(has(&old, "-Dos.name=Windows 10"));
    assert!(has(&old, "-Dos.version=10.0"));
    let new = command(V26_4_1, &windows(), None).unwrap();
    assert!(has(&new, "-XX:+UseZGC"));
    assert!(!has(&new, "-XX:+UseG1GC"));

    for version in [V1_16_5, V26_4_1] {
        for (computer, separator) in [(linux(), ':'), (windows(), ';')] {
            let command = command(version, &computer, None).unwrap();
            for arg in ["-XstartOnFirstThread", "--clientId", "--xuid", "--demo", ""] {
                assert!(!has(&command, arg), "{arg:?}");
            }
            assert!(!command.args.iter().any(|arg| arg.contains("${")));
            assert_eq!(after(&command, "--versionType"), Some("release"));
            let on_windows = computer.rule_ctx.platform.os == Os::Windows;
            assert_eq!(
                has(&command, "-Dos.version=10.0"),
                on_windows && version == V1_16_5
            );

            // The game folder's name has a space in it.
            let root = PathBuf::from(&computer.root);
            let game_dir = root.join("My Games");
            assert_eq!(after(&command, "--gameDir"), game_dir.to_str());
            assert_eq!(command.cwd, game_dir);
            let natives = game_dir.join("natives");
            let natives = format!("-Djava.library.path={}", natives.display());
            assert!(command.args.iter().any(|arg| arg.starts_with(&natives)));

            let classpath = after(&command, "-cp").unwrap();
            let last = classpath.rsplit(separator).next().unwrap();
            let id = after(&command, "--version").unwrap();
            let jar = root.join("versions").join(id).join(format!("{id}.jar"));
            assert_eq!(Some(last), jar.to_str());
        }
    }
}

/// Mojang's 1.13 lists its Java arguments, and the versions before it are started with the same ones.
#[test]
fn versions_without_java_arguments_get_the_ones_of_1_13() {
    let windows_32 = || {
        let mut computer = windows();
        computer.rule_ctx.platform.arch = Arch::X86;
        computer
    };
    /// Up to the classpath, which is the version's own.
    fn java_arguments(command: &LaunchCommand) -> &[String] {
        let end = command.args.iter().position(|arg| arg == "-cp").unwrap();
        &command.args[..=end]
    }
    for (computer, count) in [
        (linux(), 4),
        (windows(), 7),
        (windows_7(), 5),
        (windows_32(), 8),
    ] {
        let newer = command(V1_13, &computer, None).unwrap();
        for old in [V1_7_10, V1_12_2] {
            let old = command(old, &computer, None).unwrap();
            assert_eq!(java_arguments(&old), java_arguments(&newer));
            assert_eq!(java_arguments(&old).len(), count);
        }
    }
    let newer = command(V1_13, &mac(), None).unwrap();
    assert_eq!(newer.args[0], "-XstartOnFirstThread");
    let old = command(V1_12_2, &mac(), None).unwrap();
    assert_eq!(java_arguments(&old), &java_arguments(&newer)[1..]);
}

#[test]
fn an_old_versions_values_with_spaces_stay_one_argument() {
    for (version, last) in [
        (V1_7_10, ["--userType", "offline"]),
        (V1_12_2, ["--versionType", "release"]),
    ] {
        let command = command(version, &windows(), Some(3000)).unwrap();
        assert_eq!(sizes(&command), ["-Xmx3000M"]);
        let game_dir = PathBuf::from("C:/Data").join("My Games");
        assert_eq!(after(&command, "--gameDir"), game_dir.to_str());
        assert_eq!(after(&command, "--username"), Some("Steve"));
        assert_eq!(command.args[command.args.len() - 2..], last);
        assert!(!command.args.iter().any(|arg| arg.contains("${")));
    }
    let oldest = command(V1_7_10, &windows(), None).unwrap();
    assert_eq!(after(&oldest, "--userProperties"), Some("{}"));
}

fn sizes(command: &LaunchCommand) -> Vec<&str> {
    let args = command.args.iter().map(String::as_str);
    args.filter(|arg| arg.starts_with("-Xm")).collect()
}

#[test]
fn memory_is_what_was_asked_or_the_versions_own_or_the_automatic_size() {
    for (version, asked, size, own_default) in [
        (V26_4_1, None, None, true),
        (V26_4_1, Some(3000), Some("-Xmx3000M"), true),
        (V1_16_5, None, Some("-Xmx4096M"), false),
        (V1_16_5, Some(64), Some("-Xmx64M"), false),
        (V1_7_10, None, Some("-Xmx4096M"), false),
    ] {
        let command = command(version, &linux(), asked).unwrap();
        assert_eq!(sizes(&command), size.into_iter().collect::<Vec<_>>());
        assert_eq!(has(&command, "-XX:ErgoHeapSizeLimit=4G"), own_default);
        assert_eq!(has(&command, "-XX:+UseZGC"), own_default);
    }
}

/// Everything before the main class, for "Use the default" and for a set size.
#[test]
fn snapshot_java_arguments_by_memory() {
    let mut listed = String::new();
    for (name, version) in [("26.4.1", V26_4_1), ("1.16.5", V1_16_5)] {
        for (memory, asked) in [("the default", None), ("3072 MB", Some(3072))] {
            let mut command = command(version, &linux(), asked).unwrap();
            let main = command.args.iter().position(|arg| arg.contains(".main."));
            command.args.truncate(main.unwrap());
            listed += &format!("# {name}, {memory}\n{}\n\n", listing(&command, ':'));
        }
    }
    insta::assert_snapshot!(listed);
}

#[test]
fn the_access_token_is_never_in_what_is_logged() {
    let mut command = command(V26_4_1, &linux(), None).unwrap();
    let at = command.args.iter().position(|arg| arg == "--accessToken");
    command.args[at.unwrap() + 1] = "a-real-token".to_owned();
    let logged = format!("{:?} {command:?}", command.redacted());
    assert!(!logged.contains("a-real-token"));
    assert_eq!(
        logged
            .matches(r#""--accessToken", "<ACCESS TOKEN>""#)
            .count(),
        2
    );
}

/// What Windows counts: the program in quotes, then each argument after a space, in quotes when it
/// has a space itself. None here has a quote in it.
fn characters(command: &LaunchCommand) -> usize {
    let program = command.program.to_str().unwrap().chars().count() + 2;
    let args = command.args.iter().map(|arg| {
        let quotes = if arg.contains(' ') { 2 } else { 0 };
        1 + quotes + arg.chars().count()
    });
    program + args.sum::<usize>()
}

#[test]
fn over_30_000_characters_java_reads_its_own_arguments_from_a_file() {
    let version = merge(parsed(FORGE_1_20_1), parsed(V1_20_1));
    let start = |computer: &Computer, log: &str| {
        command_logging_to(&version, computer, None, Some(log)).unwrap()
    };
    let short = characters(&start(&windows(), "-"));
    // The argument for the log makes up the rest.
    let filled = |length: usize| "-".repeat(length - short + 1);
    let longest = start(&windows(), &filled(30_000));
    assert_eq!((characters(&longest), longest.args_in_file), (30_000, 0));
    let longer = start(&windows(), &filled(30_001));
    assert_eq!(characters(&longer), 30_001);

    // The game's own hold the access token, so they stay on the command line.
    let (in_file, others) = longer.args.split_at(longer.args_in_file);
    assert!(in_file.last() == Some(&filled(30_001)));
    assert_eq!(others[0], "cpw.mods.bootstraplauncher.BootstrapLauncher");
    assert!(others.contains(&"--accessToken".to_owned()));
    assert_eq!(start(&linux(), &filled(40_000)).args_in_file, 0);
}

/// Java reads the file in the letters of Windows' own language, and `é` isn't the same in all of them.
#[test]
fn a_path_with_other_letters_never_goes_through_a_file() {
    let long = |letters: usize| {
        let root = format!("C:/José/{}", "d".repeat(letters));
        command(V26_4_1, &computer(Os::Windows, "10.0.19045", &root), None)
    };
    let mut lengths = (1..400).map_while(|letters| long(letters).ok());
    let longest = lengths.by_ref().last().unwrap();
    assert!((31_800..=32_000).contains(&characters(&longest)));
    assert_eq!(longest.args_in_file, 0);
    assert_eq!(long(400).unwrap_err().kind(), ErrorKind::Invalid);
}

/// A user's name on Windows has 20 letters at most. The Java of 1.16.5 reads no file.
#[test]
fn forge_is_far_from_what_windows_takes() {
    let root = format!("C:/Users/{}/AppData/Local/PrismRust", "n".repeat(20));
    let computer = computer(Os::Windows, "10.0.19045", &root);
    for (profile, game) in [(FORGE_1_16_5, V1_16_5), (FORGE_1_20_1, V1_20_1)] {
        let command = modded(profile, game, &computer);
        let length = characters(&command);
        assert!((5_000..20_000).contains(&length), "{length}");
        assert_eq!(command.args_in_file, 0);
    }
}

/// They have no ignore list, so nothing asks for the game's jar under another name.
#[test]
fn forge_before_1_17_starts_on_java_8_with_the_games_own_jar_on_the_classpath() {
    for (profile, game, version) in [
        (FORGE_1_13_2, V1_13_2, "1.13.2"),
        (FORGE_1_14_4, V1_14_4, "1.14.4"),
        (FORGE_1_16_5, V1_16_5, "1.16.5"),
    ] {
        let merged = merge(parsed(profile), parsed(game));
        let java = merged.java_version.map(|java| java.component);
        assert_eq!(java.as_deref(), Some("jre-legacy"), "{version}");

        let command = modded(profile, game, &linux());
        let ignores = |arg: &String| arg.contains("ignoreList");
        assert!(!command.args.iter().any(ignores) && !has(&command, "-p"));
        let jars = after(&command, "-cp").unwrap();
        let own = format!(":/data/versions/{version}/{version}.jar");
        assert!(jars.ends_with(&own), "{version}");
        assert!(has(&command, "cpw.mods.modlauncher.Launcher"));
        assert_eq!(after(&command, "--launchTarget"), Some("fmlclient"));
        assert_eq!(after(&command, "--fml.mcVersion"), Some(version));
    }
}

/// Its arguments take the place of the game's: a second `--username` would stop the game.
#[test]
fn old_forge_starts_through_launchwrapper_on_java_8_with_one_of_each_argument() {
    let jar = |version: &str| format!("/data/libraries/net/minecraftforge/forge/{version}");
    for (profile, game, own_jar, games_jar, tweaker) in [
        (
            version_info(FORGE_1_7_10),
            V1_7_10,
            jar("1.7.10-10.13.4.1614-1.7.10/forge-1.7.10-10.13.4.1614-1.7.10.jar"),
            "/data/versions/1.7.10/1.7.10.jar",
            "cpw.mods.fml.common.launcher.FMLTweaker",
        ),
        (
            version_info(FORGE_1_12_2),
            V1_12_2,
            jar("1.12.2-14.23.5.2847/forge-1.12.2-14.23.5.2847.jar"),
            "/data/versions/1.12.2/1.12.2.jar",
            "net.minecraftforge.fml.common.launcher.FMLTweaker",
        ),
        (
            LATE_FORGE_1_12_2.to_owned(),
            V1_12_2,
            jar("1.12.2-14.23.5.2859/forge-1.12.2-14.23.5.2859.jar"),
            "/data/versions/1.12.2/1.12.2.jar",
            "net.minecraftforge.fml.common.launcher.FMLTweaker",
        ),
    ] {
        let merged = merge(parsed(&profile), parsed(game));
        let java = merged.java_version.map(|java| java.component);
        assert_eq!(java.as_deref(), Some("jre-legacy"), "{own_jar}");

        let command = modded(&profile, game, &linux());
        let count = |wanted: &str| command.args.iter().filter(|arg| *arg == wanted).count();
        for once in [
            "net.minecraft.launchwrapper.Launch",
            "--username",
            "--gameDir",
            "--tweakClass",
        ] {
            assert_eq!(count(once), 1, "{once} for {own_jar}");
        }
        assert_eq!(count("net.minecraft.client.main.Main"), 0);
        assert_eq!(after(&command, "--tweakClass"), Some(tweaker));
        let jars = jars_after(&command, "-cp", ':');
        assert_eq!(jars.first(), Some(&own_jar));
        assert_eq!(jars.last().map(String::as_str), Some(games_jar));
    }
}

#[test]
fn windows_refuses_a_command_line_that_is_too_long_for_it() {
    // Mojang's classpath for a Java that reads no files, with a data folder of that many letters in
    // front of every jar.
    let long = |os, letters: usize| {
        let computer = computer(os, "10.0.19045", &"d".repeat(letters));
        command(V1_16_5, &computer, None)
    };
    long(Os::Windows, 200).unwrap();
    long(Os::Linux, 800).unwrap();
    let err = long(Os::Windows, 800).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Invalid);
    assert_eq!(
        err.sentence(),
        "This installation's command line is too long for Windows."
    );
}

#[cfg(windows)]
#[test]
fn java_gets_paths_without_the_long_path_prefix() {
    use std::path::Path;
    assert_eq!(
        super::for_java(Path::new(r"\\?\C:\Data")),
        Path::new(r"C:\Data")
    );
}

/// The requests a refused start made, of a list with one version, 1.7.10-pre4.
async fn refused(version_id: &str, name: &str, sentence: &str) -> Vec<String> {
    let server = MockServer::start().await;
    let folder = tempfile::tempdir().unwrap();
    let paths = DataPaths::current(Some(folder.path().join("data"))).unwrap();
    paths.ensure().unwrap();
    let id = "1.7.10-pre4";
    let time = "2014-05-14T16:29:23+00:00";
    let mut version: Value = serde_json::from_str(V1_7_10).unwrap();
    for (key, value) in [("id", id), ("type", "snapshot"), ("releaseTime", time)] {
        version[key] = value.into();
    }
    let version = version.to_string();
    let version = version.as_bytes();
    let list = json!({
        "latest": {"release": id, "snapshot": id},
        "versions": [{"id": id, "type": "snapshot", "time": time, "releaseTime": time,
                      "url": format!("https://piston-meta.mojang.com/v1/{id}.json"),
                      "sha1": Hash::Sha1(Sha1::digest(version).into()).to_string()}]
    });
    let list = serde_json::to_vec(&list).unwrap();
    for (place, body) in [
        ("mc/game/version_manifest_v2.json", list.as_slice()),
        ("v1/1.7.10-pre4.json", version),
    ] {
        Mock::given(path(format!("/piston-meta.mojang.com/{place}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
            .mount(&server)
            .await;
    }

    let request = PlayRequest {
        source: Source::Version(version_id.to_owned()),
        game_dir: folder.path().join("game"),
        profile: LaunchProfile::Offline {
            name: name.to_owned(),
        },
        memory_mb: None,
        join: None,
    };
    let job = play(request, &paths, &client(&server.uri()), &Handle::current());
    assert_eq!(job.wait().await.unwrap_err().sentence(), sentence);
    assert!(!folder.path().join("game").exists());
    let requests = server.received_requests().await.unwrap();
    let name = |request: &wiremock::Request| {
        let path = request.url.path();
        path.rsplit('/').next().unwrap().to_owned()
    };
    requests.iter().map(name).collect()
}

#[tokio::test]
async fn a_start_that_cant_be_costs_no_download() {
    let sentence = "A player name has 3 to 16 letters, digits or underscores.";
    let nothing: [&str; 0] = [];
    assert_eq!(refused("1.7.10-pre4", "no-way", sentence).await, nothing);
    // Not even its Java.
    let sentence = "Prism Rust plays Minecraft 1.7.10 and newer.";
    let requests = refused("1.7.10-pre4", "Steve", sentence).await;
    assert_eq!(requests, ["version_manifest_v2.json", "1.7.10-pre4.json"]);
}

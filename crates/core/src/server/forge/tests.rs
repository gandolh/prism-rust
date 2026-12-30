//! What is known before a program runs, from the lists of real installers, and the file with the
//! launcher's own lines. Whole installs are in `tests/server_forge.rs`.

use super::super::log4j_args;
use super::*;
use crate::loader::forge::Maker;
use crate::net::download::Hash;

macro_rules! fixture {
    ($name:literal) => {
        (
            include_str!(concat!(
                "../../../tests/fixtures/forge/",
                $name,
                "/install_profile.json"
            )),
            include_str!(concat!(
                "../../../tests/fixtures/forge/",
                $name,
                "/version.json"
            )),
        )
    };
}

const FORGE_1_17_1: (&str, &str) = fixture!("forge-1.17.1-37.1.1");
const FORGE_1_20_1: (&str, &str) = fixture!("forge-1.20.1-47.4.32");
const FORGE_26_4_1: (&str, &str) = fixture!("forge-26.4.1-68.0.1");
const NEOFORGE_1_20_1: (&str, &str) = fixture!("neoforge-1.20.1-47.1.106");
const NEOFORGE_21_1: (&str, &str) = fixture!("neoforge-21.1.268");
const NEOFORGE_26_3: (&str, &str) = fixture!("neoforge-26.3.0.119");

fn planned((lists, version): (&str, &str), os: Os) -> Result<Plan, Error> {
    let installer = Installer {
        maker: Maker::Forge,
        file: PathBuf::from("installer.jar"),
        sha1: Hash::from_hex(&"0".repeat(40)).unwrap(),
        profile: serde_json::from_str(lists).unwrap(),
        version: serde_json::from_str(version).unwrap(),
        version_text: Vec::new(),
    };
    let profile: ServerProfile = serde_json::from_str(lists).unwrap();
    let folder = Path::new("My Data").join("servers").join("1a2b3c4d");
    plan(&installer, &profile, &folder, os)
}

/// The same installer with its list changed.
fn planned_with(change: impl FnOnce(&mut serde_json::Value)) -> Result<Plan, Error> {
    let mut lists = serde_json::from_str(FORGE_1_20_1.0).unwrap();
    change(&mut lists);
    planned((&lists.to_string(), FORGE_1_20_1.1), Os::Linux)
}

#[test]
fn a_start_names_the_argument_file_that_the_installer_writes() {
    for (lists, own, game_jar) in [
        (
            FORGE_1_17_1,
            "net/minecraftforge/forge/1.17.1-37.1.1",
            "1.17.1/server-1.17.1.jar",
        ),
        (
            FORGE_1_20_1,
            "net/minecraftforge/forge/1.20.1-47.4.32",
            "1.20.1/server-1.20.1.jar",
        ),
        (
            FORGE_26_4_1,
            "net/minecraftforge/forge/26.4.1-68.0.1",
            "26.4.1/server-26.4.1-bundled.jar",
        ),
        (
            NEOFORGE_1_20_1,
            "net/neoforged/forge/1.20.1-47.1.106",
            "1.20.1/server-1.20.1.jar",
        ),
        (
            NEOFORGE_21_1,
            "net/neoforged/neoforge/21.1.268",
            "1.21.1/server-1.21.1.jar",
        ),
        (
            NEOFORGE_26_3,
            "net/neoforged/neoforge/26.3.0.119",
            "26.3/server-26.3.jar",
        ),
    ] {
        for (os, name) in [
            (Os::Linux, "unix_args.txt"),
            (Os::MacOs, "unix_args.txt"),
            (Os::Windows, "win_args.txt"),
        ] {
            let plan = planned(lists, os).unwrap();
            let args = [
                "@user_jvm_args.txt".to_owned(),
                format!("@libraries/{own}/{name}"),
                "nogui".to_owned(),
            ];
            assert_eq!(plan.start, Start::ArgumentFiles(args.to_vec()));
            assert_eq!(
                plan.game_jar,
                format!("libraries/net/minecraft/server/{game_jar}")
            );
        }
    }
}

#[test]
fn only_forge_26_brings_a_jar_for_the_folder_itself() {
    let shim = "forge-26.4.1-68.0.1-shim.jar";
    let entry = format!("maven/net/minecraftforge/forge/26.4.1-68.0.1/{shim}");
    let plan = planned(FORGE_26_4_1, Os::Linux).unwrap();
    assert_eq!(plan.own_jar, Some((entry, shim.to_owned())));
    for lists in [FORGE_1_20_1, NEOFORGE_1_20_1, NEOFORGE_21_1] {
        assert_eq!(planned(lists, Os::Linux).unwrap().own_jar, None);
    }
}

#[test]
fn an_installer_that_writes_no_argument_file_is_damaged() {
    let without = |plan: Result<Plan, Error>| {
        let err = plan.unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Corrupted, "{err}");
        assert!(err.to_string().contains("data/unix_args.txt"), "{err}");
    };
    // The program is the first in the list.
    without(planned_with(|lists| {
        lists["processors"].as_array_mut().unwrap().remove(0);
    }));
    // It is there, and says nothing of that file.
    without(planned_with(|lists| {
        let args = lists["processors"][0]["args"].as_array_mut().unwrap();
        let from = args.iter().position(|arg| arg == "data/unix_args.txt");
        args[from.unwrap()] = "data/other.txt".into();
    }));
}

#[test]
fn an_installer_that_writes_outside_the_folder_or_to_the_players_files_is_refused() {
    for to in [
        "{ROOT}/../run.sh",
        "/etc/run.sh",
        "{ROOT}",
        "{ROOT}/eula.txt",
        "{ROOT}/server.toml",
        "{ROOT}/world/level.dat",
        "{ROOT}/World/level.dat",
        "{NOTHING}/run.sh",
    ] {
        let refused = planned_with(|lists| {
            let args = lists["processors"][0]["args"].as_array_mut().unwrap();
            let own = args.iter().position(|arg| arg == "{ROOT}/run.sh").unwrap();
            args[own] = to.into();
        });
        assert_eq!(refused.unwrap_err().kind(), ErrorKind::Corrupted, "{to}");
        let refused = planned_with(|lists| lists["serverJarPath"] = to.into());
        assert_eq!(refused.unwrap_err().kind(), ErrorKind::Corrupted, "{to}");
    }
}

#[test]
fn the_games_jar_has_its_old_place_when_the_installer_names_none() {
    let plan = planned_with(|lists| {
        lists.as_object_mut().unwrap().remove("serverJarPath");
    });
    assert_eq!(plan.unwrap().game_jar, "minecraft_server.1.20.1.jar");
}

#[test]
fn the_launchers_lines_come_last_and_all_others_stay() {
    let args = |memory: &str| [format!("-Xms{memory}M"), format!("-Xmx{memory}M")];
    let installers = "# Xmx and Xms set the maximum and minimum RAM usage.\n# -Xmx4G\n";
    let first = with_own_lines(installers.as_bytes(), &args("4096"));
    let block = "# prism-rust begin\n-Xms4096M\n-Xmx4096M\n# prism-rust end\n";
    assert_eq!(
        String::from_utf8(first.clone()).unwrap(),
        format!("{installers}{block}")
    );
    assert_eq!(with_own_lines(&first, &args("4096")), first);

    let block = "# prism-rust begin\n-Xms2048M\n-Xmx2048M\n# prism-rust end\n";
    let after = |text: &[u8]| with_own_lines(text, &args("2048"));
    // The player wrote before and after ours, with Windows' line ends and in an old encoding.
    let mut edited = b"-Dname=Z\xfcrich\r\n".to_vec();
    edited.extend_from_slice(&first[installers.len()..]);
    edited.extend_from_slice(b"-Xmx9G");
    let mut wanted = b"-Dname=Z\xfcrich\r\n-Xmx9G\n".to_vec();
    wanted.extend_from_slice(block.as_bytes());
    assert_eq!(after(&edited), wanted);

    // Whoever took one of the two lines away may have written the rest.
    let half = "# prism-rust begin\n-Xmx1M\n-Dmine=1\n";
    let wanted = format!("-Xmx1M\n-Dmine=1\n{block}");
    assert_eq!(after(half.as_bytes()), wanted.as_bytes());
    let half = "-Dmine=1\n# prism-rust end\n";
    assert_eq!(
        after(half.as_bytes()),
        format!("-Dmine=1\n{block}").as_bytes()
    );
    assert_eq!(after(b""), block.as_bytes());
}

#[test]
fn a_start_writes_the_log4j_fix_of_its_version_into_javas_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(USER_ARGS);
    fs::write(&file, "# -Xmx4G\n").unwrap();
    let flag = "-Dlog4j2.formatMsgNoLookups=true\n";
    for (version, released, fix) in [
        ("1.17.1", "2021-07-06T12:01:34+00:00", flag),
        ("1.18", "2021-11-30T09:16:29+00:00", flag),
        ("1.18.1", "2021-12-10T08:23:00+00:00", ""),
        ("1.20.1", "2023-06-12T13:25:51+00:00", ""),
        ("26.4.1", "2026-12-17T14:36:40+00:00", ""),
    ] {
        let args = start_args("libraries/a/unix_args.txt");
        let runs = Runs {
            java: PathBuf::from("java"),
            log4j: log4j_args(version, released).argument(),
            start: Start::ArgumentFiles(args.clone()),
            game_jar: "server.jar".to_owned(),
        };
        let command = runs.start(&["-Xmx1M".to_owned()], dir.path()).unwrap();
        // The memory and the fix are in the file, and nowhere else.
        assert_eq!(command.args, args);
        assert_eq!(command.cwd, dir.path());
        let written = fs::read_to_string(&file).unwrap();
        let wanted = format!("# -Xmx4G\n# prism-rust begin\n-Xmx1M\n{fix}# prism-rust end\n");
        assert_eq!(written, wanted, "{version}");
    }
}

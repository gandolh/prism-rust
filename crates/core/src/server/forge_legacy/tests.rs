//! What a server's start and libraries are, from the lists of real installers. Whole installs are in
//! `tests/server_forge.rs`.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::super::{Runs, log4j_args};
use super::*;

macro_rules! lists {
    ($name:literal) => {
        include_str!(concat!(
            "../../../tests/fixtures/forge/",
            $name,
            "/install_profile.json"
        ))
    };
}

const FORGE_1_7_10: &str = lists!("forge-1.7.10-10.13.4.1614-1.7.10");
const FORGE_1_12_2: &str = lists!("forge-1.12.2-14.23.5.2847");
const LATE_1_12_2: &str = lists!("forge-1.12.2-14.23.5.2859");
const FORGE_1_16_5: &str = lists!("forge-1.16.5-36.2.34");

const GAME_1_7_10: &str = include_str!("../../../tests/fixtures/versions/1.7.10.json");
const GAME_1_12_2: &str = include_str!("../../../tests/fixtures/versions/1.12.2.json");
const GAME_1_16_5: &str = include_str!("../../../tests/fixtures/versions/1.16.5.json");

/// What Java is told for a server of the game in `game` with the installer's lists.
fn told(lists: &str, game: &str) -> (String, String) {
    let game: Value = serde_json::from_str(game).unwrap();
    let id = game["id"].as_str().unwrap();
    let plan = plan(&read(lists.as_bytes()).unwrap(), id).unwrap();
    let released = game["releaseTime"].as_str().unwrap();
    let runs = Runs {
        java: PathBuf::from("java"),
        log4j: log4j_args(id, released).argument(),
        start: plan.start,
        game_jar: plan.game_jar.clone(),
    };
    let memory = ["-Xms4096M".to_owned(), "-Xmx4096M".to_owned()];
    let command = runs.start(&memory, Path::new("server")).unwrap();
    (command.args.join(" "), plan.game_jar)
}

#[test]
fn an_old_server_starts_forges_jar_with_mojangs_log4j_file() {
    for (lists, game, log4j, jar, game_jar) in [
        (
            FORGE_1_16_5,
            GAME_1_16_5,
            "112-116",
            "forge-1.16.5-36.2.34.jar",
            "minecraft_server.1.16.5.jar",
        ),
        (
            LATE_1_12_2,
            GAME_1_12_2,
            "112-116",
            "forge-1.12.2-14.23.5.2859.jar",
            "minecraft_server.1.12.2.jar",
        ),
        (
            FORGE_1_12_2,
            GAME_1_12_2,
            "112-116",
            "forge-1.12.2-14.23.5.2847-universal.jar",
            "minecraft_server.1.12.2.jar",
        ),
        (
            FORGE_1_7_10,
            GAME_1_7_10,
            "17-111",
            "forge-1.7.10-10.13.4.1614-1.7.10-universal.jar",
            "minecraft_server.1.7.10.jar",
        ),
    ] {
        let args = format!(
            "-Xms4096M -Xmx4096M -Dlog4j.configurationFile=log4j2_{log4j}.xml -jar {jar} nogui"
        );
        assert_eq!(told(lists, game), (args, game_jar.to_owned()), "{jar}");
    }
}

fn needed(lists: &str) -> BTreeSet<String> {
    let lists: Value = serde_json::from_str(lists).unwrap();
    server_libraries(lists["versionInfo"].to_string().as_bytes()).unwrap()
}

#[test]
fn an_old_server_takes_the_libraries_that_are_marked_for_it() {
    let scala = [
        "com.typesafe.akka:akka-actor_2.11:2.3.3",
        "com.typesafe:config:1.2.1",
        "org.scala-lang:scala-actors-migration_2.11:1.1.0",
        "org.scala-lang:scala-compiler:2.11.1",
        "org.scala-lang.plugins:scala-continuations-library_2.11:1.0.2",
        "org.scala-lang.plugins:scala-continuations-plugin_2.11.1:1.0.2",
        "org.scala-lang:scala-library:2.11.1",
        "org.scala-lang:scala-parser-combinators_2.11:1.0.1",
        "org.scala-lang:scala-reflect:2.11.1",
        "org.scala-lang:scala-swing_2.11:1.0.1",
        "org.scala-lang:scala-xml_2.11:1.0.2",
        "lzma:lzma:0.0.1",
        "net.minecraft:launchwrapper:1.12",
    ];
    let wanted = |more: &[&str]| -> BTreeSet<String> {
        let all = scala.iter().chain(more);
        all.map(|name| (*name).to_owned()).collect()
    };
    let of_1_7_10 = [
        "org.ow2.asm:asm-all:5.0.3",
        "net.sf.jopt-simple:jopt-simple:4.5",
        "com.google.guava:guava:17.0",
        "org.apache.commons:commons-lang3:3.3.2",
    ];
    assert_eq!(needed(FORGE_1_7_10), wanted(&of_1_7_10));
    // A player's game doesn't ask for jline and jna.
    let of_1_12_2 = [
        "org.ow2.asm:asm-all:5.2",
        "org.jline:jline:3.5.1",
        "net.java.dev.jna:jna:4.4.0",
        "net.sf.jopt-simple:jopt-simple:5.0.3",
        "java3d:vecmath:1.5.2",
        "net.sf.trove4j:trove4j:3.0.3",
        "org.apache.maven:maven-artifact:3.5.3",
    ];
    assert_eq!(needed(FORGE_1_12_2), wanted(&of_1_12_2));
}

#[test]
fn an_installer_that_would_write_outside_its_jar_is_refused() {
    for name in ["../forge.jar", "world/forge.jar", "eula.txt"] {
        let mut lists: Value = serde_json::from_str(FORGE_1_7_10).unwrap();
        lists["install"]["filePath"] = name.into();
        let lists = read(lists.to_string().as_bytes()).unwrap();
        let refused = plan(&lists, "1.7.10").unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::Corrupted, "{name}");
    }
}

//! What is known before a program runs, and what the marker says afterwards. The runs themselves are in
//! `tests/forge.rs`.

use std::time::{Duration, SystemTime};

use tempfile::TempDir;
use tokio::runtime::Handle;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::super::{Maker, installer};
use super::*;
use crate::endpoints::Endpoints;
use crate::net::client::ClientOptions;
use crate::task::spawn_job;

macro_rules! fixture {
    ($name:literal) => {
        (
            include_str!(concat!(
                "../../../../tests/fixtures/forge/",
                $name,
                "/install_profile.json"
            )),
            include_str!(concat!(
                "../../../../tests/fixtures/forge/",
                $name,
                "/version.json"
            )),
        )
    };
}

const FORGE_1_13_2: (&str, &str) = fixture!("forge-1.13.2-25.0.223");
const FORGE_1_14_4: (&str, &str) = fixture!("forge-1.14.4-28.2.26");
const FORGE_1_16_5: (&str, &str) = fixture!("forge-1.16.5-36.2.34");
const FORGE_1_20_1: (&str, &str) = fixture!("forge-1.20.1-47.4.32");
const FORGE_26_4_1: (&str, &str) = fixture!("forge-26.4.1-68.0.1");
const NEOFORGE_21_1: (&str, &str) = fixture!("neoforge-21.1.268");
const NEOFORGE_26_3: (&str, &str) = fixture!("neoforge-26.3.0.119");

fn jar(file: &Path, entries: &[(&str, &str)]) {
    make_parent(file).unwrap();
    let mut zip = ZipWriter::new(File::create(file).unwrap());
    for (name, text) in entries {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

/// An installer with these lists in a data folder, and a jar for each of its processors' libraries.
fn setup(folder: &TempDir, (profile, version): (&str, &str), side: Side) -> Arc<Setup> {
    let root = folder.path().join("My Data");
    let file = root.join("installer.jar");
    jar(
        &file,
        &[
            ("install_profile.json", profile),
            ("version.json", version),
            ("data/client.lzma", "the client's changes"),
            ("data/server.lzma", "the server's changes"),
        ],
    );
    let sha1 = sha1_of(&file).unwrap();
    let installer = installer::read(Maker::Forge, file, sha1).unwrap();
    for library in &installer.profile.libraries {
        let path = artifact_path(&library.name).unwrap();
        if path.ends_with(".jar") {
            let manifest = format!("Main-Class: main.of.{}\r\n", library.name.replace(':', "."));
            let file = inside(&root.join("libraries"), &path);
            jar(&file, &[("META-INF/MANIFEST.MF", &manifest)]);
        }
    }
    Arc::new(Setup {
        installer: Arc::new(installer),
        side,
        java: root.join("java"),
        minecraft_jar: root.join("versions").join("game.jar"),
        marker: root.join("versions").join("marker.toml"),
        log: root.join("logs").join("setup.log"),
        libraries: Sources::default(),
        stage: Stage::InstallingLoader("Forge"),
        root,
    })
}

#[test]
fn a_token_is_a_value_or_the_text_in_quotes() {
    let values = BTreeMap::from([
        ("SIDE".to_owned(), "client".to_owned()),
        ("ROOT".to_owned(), "C:\\My Data".to_owned()),
        ("odd}key".to_owned(), "found".to_owned()),
    ]);
    for (text, out) in [
        ("--task", "--task"),
        ("{SIDE}", "client"),
        // What a value holds isn't looked at again.
        ("{ROOT}/libraries/", "C:\\My Data/libraries/"),
        ("a{SIDE}b{SIDE}", "aclientbclient"),
        ("'some {SIDE} text'", "some {SIDE} text"),
        (r"\{SIDE\}", "{SIDE}"),
        (r"'it\'s'", "it's"),
        (r"{odd\}key}", "found"),
        ("[a:b:1] here", "[a:b:1] here"),
        ("", ""),
    ] {
        assert_eq!(replace_tokens(text, &values).unwrap(), out, "{text}");
    }
    for bad in ["{NOPE}", "{SIDE", "'open", "end\\", "{SIDE\\", "{}"] {
        let err = replace_tokens(bad, &values).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Corrupted, "{bad}");
    }
}

#[test]
fn an_argument_in_brackets_is_a_file_in_the_libraries_folder() {
    let libraries = Path::new("data").join("libraries");
    let resolved = |text| resolve(text, &BTreeMap::new(), &libraries);
    let zip = ["de", "oceanlabs", "mcp", "mcp_config", "1.20.1"];
    let zip = zip.iter().fold(libraries.clone(), |at, part| at.join(part));
    assert_eq!(
        resolved("[de.oceanlabs.mcp:mcp_config:1.20.1@zip]").unwrap(),
        zip.join("mcp_config-1.20.1.zip").to_str().unwrap()
    );
    assert_eq!(
        resolved("[a:..:1]").unwrap_err().kind(),
        ErrorKind::Corrupted
    );
}

#[test]
fn the_main_class_may_be_on_two_lines_and_is_the_jars_own() {
    for (manifest, class) in [
        (
            "Manifest-Version: 1.0\r\nMain-Class: net.minecraftforge.binarypatcher.Con\r\n soleTool\r\n\r\n",
            Some("net.minecraftforge.binarypatcher.ConsoleTool"),
        ),
        ("main-class: a.Main\nClass-Path: b.jar\n", Some("a.Main")),
        ("Class-Path: b.jar\n\nName: x\nMain-Class: a.Main\n", None),
        ("Main-Class: \n", None),
        ("", None),
    ] {
        assert_eq!(main_class_in(manifest).as_deref(), class, "{manifest:?}");
    }
}

#[test]
fn each_side_has_its_own_processors() {
    for (lists, client, server) in [
        (FORGE_1_13_2, 5, 5),
        (FORGE_1_14_4, 4, 4),
        (FORGE_1_16_5, 4, 4),
        (FORGE_1_20_1, 6, 9),
        (FORGE_26_4_1, 1, 4),
        (NEOFORGE_21_1, 6, 9),
        (NEOFORGE_26_3, 1, 2),
    ] {
        let folder = tempfile::tempdir().unwrap();
        for (side, count) in [(Side::Client, client), (Side::Server, server)] {
            let steps = setup(&folder, lists, side).plan().unwrap().steps;
            assert_eq!(steps.len(), count);
        }
    }
}

/// The last two of Forge's for 1.20.1, whose command is the longest way from the list to a program.
#[test]
fn a_step_is_a_command_with_every_value_filled_in() {
    let folder = tempfile::tempdir().unwrap();
    let setup = setup(&folder, FORGE_1_20_1, Side::Client);
    let plan = setup.plan().unwrap();
    let libraries = setup.root.join("libraries");
    let at = |path: &str| inside(&libraries, path);
    let game = "net/minecraft/client/1.20.1-20230612.114412/client-1.20.1-20230612.114412";
    let game = |ending: &str| at(&format!("{game}-{ending}"));
    let mappings = at(
        "de/oceanlabs/mcp/mcp_config/1.20.1-20230612.114412/mcp_config-1.20.1-20230612.114412-mappings-merged.txt",
    );

    let split = &plan.steps[3];
    assert_eq!(split.name, "net.minecraftforge:jarsplitter:1.1.4");
    let classpath = [
        at("net/minecraftforge/jarsplitter/1.1.4/jarsplitter-1.1.4.jar"),
        at("net/sf/jopt-simple/jopt-simple/5.0.4/jopt-simple-5.0.4.jar"),
        at("net/minecraftforge/srgutils/0.4.3/srgutils-0.4.3.jar"),
    ];
    let expected: [OsString; 11] = [
        "-cp".into(),
        std::env::join_paths(&classpath).unwrap(),
        "main.of.net.minecraftforge.jarsplitter.1.1.4".into(),
        "--input".into(),
        setup.minecraft_jar.clone().into(),
        "--slim".into(),
        game("slim.jar").into(),
        "--extra".into(),
        game("extra.jar").into(),
        "--srg".into(),
        mappings.clone().into(),
    ];
    assert_eq!(split.args, expected);
    let sha1 = |text| Hash::from_hex(text).unwrap();
    let extra = sha1("8c5a95cbce940cfdb304376ae9fea47968d02587");
    let slim = sha1("de86b035d2da0f78940796bb95c39a932ed84834");
    assert_eq!(
        split.outputs,
        [(game("extra.jar"), extra), (game("slim.jar"), slim)]
    );

    let patch = &plan.steps[5].args;
    let changes = PathBuf::from(patch.last().unwrap());
    assert_eq!(fs::read(&changes).unwrap(), b"the client's changes");
    assert!(changes.starts_with(&setup.root));

    // Not `client-...-unpacked.jar`: only a server's processors make one.
    let names: Vec<PathBuf> = plan.made.keys().cloned().collect();
    let mut expected = vec![
        at(
            "de/oceanlabs/mcp/mcp_config/1.20.1-20230612.114412/mcp_config-1.20.1-20230612.114412-mappings.txt",
        ),
        mappings,
        game("extra.jar"),
        game("mappings.txt"),
        game("slim.jar"),
        game("srg.jar"),
        at("net/minecraftforge/forge/1.20.1-47.4.32/forge-1.20.1-47.4.32-client.jar"),
    ];
    expected.sort();
    assert_eq!(names, expected);
    drop(plan);
    assert!(!changes.exists(), "the temporary folder is gone");
}

#[test]
fn forge_1_16_5s_four_programs_make_the_players_files_one_after_the_other() {
    let folder = tempfile::tempdir().unwrap();
    let setup = setup(&folder, FORGE_1_16_5, Side::Client);
    let plan = setup.plan().unwrap();
    let names: Vec<_> = plan.steps.iter().map(|step| &*step.name).collect();
    assert_eq!(
        names,
        [
            "net.minecraftforge:installertools:1.2.6",
            "net.minecraftforge:jarsplitter:1.1.4",
            "net.md-5:SpecialSource:1.8.5",
            "net.minecraftforge:binarypatcher:1.0.12",
        ]
    );
    let at = |path: &str| inside(&setup.root.join("libraries"), path);
    let game = "net/minecraft/client/1.16.5-20210115.111550/client-1.16.5-20210115.111550";
    let game = |ending: &str| at(&format!("{game}-{ending}.jar"));
    let names =
        "de/oceanlabs/mcp/mcp_config/1.16.5-20210115.111550/mcp_config-1.16.5-20210115.111550";
    let mappings = at(&format!("{names}-mappings.txt"));
    let patched = at("net/minecraftforge/forge/1.16.5-36.2.34/forge-1.16.5-36.2.34-client.jar");
    // After `-cp`, the classpath and the main class.
    let args = |step: usize| plan.steps[step].args[3..].to_vec();
    assert_eq!(
        args(0),
        [
            "--task".into(),
            "MCP_DATA".into(),
            "--input".into(),
            at(&format!("{names}.zip")).into(),
            "--output".into(),
            mappings.clone().into(),
            "--key".into(),
            OsString::from("mappings"),
        ]
    );
    assert_eq!(
        args(2),
        [
            "--in-jar".into(),
            game("slim").into(),
            "--out-jar".into(),
            game("srg").into(),
            "--srg-in".into(),
            OsString::from(mappings.clone()),
        ]
    );
    let changes = PathBuf::from(plan.steps[3].args.last().unwrap());
    assert_eq!(fs::read(changes).unwrap(), b"the client's changes");
    let sha1 = |text| Hash::from_hex(text);
    assert_eq!(
        plan.made,
        BTreeMap::from([
            (mappings, None),
            (
                game("slim"),
                sha1("045d6edac8fe1b004e159c49704b5b729f551079")
            ),
            (
                game("extra"),
                sha1("4aef4168f94d97bc73bf510213b2518942f931d1")
            ),
            (game("srg"), None),
            (patched, sha1("f0b1ece7b16290e61d1cd76b67b94ae499ecdd9a")),
        ])
    );
}

#[test]
fn a_server_gets_its_own_values() {
    let folder = tempfile::tempdir().unwrap();
    let setup = setup(&folder, FORGE_26_4_1, Side::Server);
    let plan = setup.plan().unwrap();
    let libraries = setup.root.join("libraries");
    let unpacked = inside(
        &libraries,
        "net/minecraft/server/26.4.1/server-26.4.1-unpacked.jar",
    );
    let patched = "net/minecraftforge/forge/26.4.1-68.0.1/forge-26.4.1-68.0.1-server.jar";
    assert_eq!(
        plan.made.keys().collect::<Vec<_>>(),
        [&unpacked, &inside(&libraries, patched)]
    );
    let changes = plan.steps[3].args.iter().find(|arg| {
        let file = Path::new(arg);
        file.extension().is_some_and(|ending| ending == "lzma")
    });
    assert_eq!(fs::read(changes.unwrap()).unwrap(), b"the server's changes");
}

#[test]
fn a_missing_jar_is_noticed_before_anything_runs() {
    let folder = tempfile::tempdir().unwrap();
    let setup = setup(&folder, FORGE_1_20_1, Side::Client);
    let needed = "net/minecraftforge/srgutils/0.4.3/srgutils-0.4.3.jar";
    fs::remove_file(inside(&setup.root.join("libraries"), needed)).unwrap();
    let err = setup.plan().err().unwrap();
    assert_eq!(err.kind(), ErrorKind::Corrupted);
    assert!(err.to_string().contains("srgutils-0.4.3.jar"), "{err}");
}

/// A finished run whose one file is `made.jar`.
fn finished(folder: &TempDir) -> (Arc<Setup>, PathBuf) {
    let setup = setup(folder, NEOFORGE_26_3, Side::Client);
    let file = setup.root.join("libraries").join("a").join("made.jar");
    make_parent(&file).unwrap();
    fs::write(&file, "right").unwrap();
    let plan = Plan {
        steps: Vec::new(),
        made: BTreeMap::from([(file.clone(), None)]),
        _temp: tempfile::tempdir().unwrap(),
    };
    setup.write_marker(&plan).unwrap();
    (setup, file)
}

fn change_time(file: &Path) {
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    let opened = OpenOptions::new().write(true).open(file).unwrap();
    opened.set_modified(time).unwrap();
}

#[test]
fn the_marker_holds_what_was_made() {
    let folder = tempfile::tempdir().unwrap();
    let (setup, file) = finished(&folder);
    let marker: Marker = toml::from_str(&fs::read_to_string(&setup.marker).unwrap()).unwrap();
    assert_eq!(
        marker,
        Marker {
            format_version: 1,
            installer: setup.installer.sha1.to_string(),
            side: "client".to_owned(),
            files: vec![Made {
                path: "a/made.jar".to_owned(),
                size: 5,
                mtime: mtime(&fs::metadata(&file).unwrap()),
                // Of the word "right".
                sha1: "d27a1f11771200949714b1af99f048a416f5d6f4".to_owned(),
            }],
        }
    );
    assert!(setup.holds(Verify::Quick).unwrap());
    assert!(setup.holds(Verify::Full).unwrap());
}

#[test]
fn the_marker_is_wrong_once_anything_it_names_has_changed() {
    type Change = fn(&Setup, &Path);
    let edit = |setup: &Setup, from: &str, to: &str| {
        let text = fs::read_to_string(&setup.marker).unwrap();
        assert!(text.contains(from), "{text}");
        fs::write(&setup.marker, text.replace(from, to)).unwrap();
    };
    let changes: [(&str, Change); 5] = [
        ("no marker", |setup, _| {
            fs::remove_file(&setup.marker).unwrap()
        }),
        ("a damaged marker", |setup, _| {
            fs::write(&setup.marker, "installer = ").unwrap();
        }),
        ("no file", |_, file| fs::remove_file(file).unwrap()),
        ("another size", |_, file| fs::write(file, "longer").unwrap()),
        ("other bytes", |_, file| {
            fs::write(file, "wrong").unwrap();
            change_time(file);
        }),
    ];
    for (what, change) in changes {
        let folder = tempfile::tempdir().unwrap();
        let (setup, file) = finished(&folder);
        change(&setup, &file);
        assert!(!setup.holds(Verify::Quick).unwrap(), "{what}");
    }

    let folder = tempfile::tempdir().unwrap();
    let (setup, _) = finished(&folder);
    let installer = setup.installer.sha1.to_string();
    edit(&setup, &installer, &"0".repeat(40));
    assert!(!setup.holds(Verify::Quick).unwrap(), "another installer");
    edit(&setup, &"0".repeat(40), &installer);
    assert!(setup.holds(Verify::Quick).unwrap());
    edit(&setup, "\"client\"", "\"server\"");
    assert!(!setup.holds(Verify::Quick).unwrap(), "another side");
}

/// Forge and NeoForge for 1.20.1 write some of the same files, and neither may send the other back
/// to its processors at every start.
#[test]
fn a_file_made_again_with_the_same_bytes_is_still_right() {
    let folder = tempfile::tempdir().unwrap();
    let (setup, file) = finished(&folder);
    change_time(&file);
    assert!(setup.holds(Verify::Quick).unwrap());
    let text = fs::read_to_string(&setup.marker).unwrap();
    assert!(text.contains("mtime = 1000000000000000000"), "{text}");
}

#[test]
fn a_repair_reads_the_files_whatever_their_time_says() {
    let folder = tempfile::tempdir().unwrap();
    let (setup, file) = finished(&folder);
    change_time(&file);
    assert!(setup.holds(Verify::Quick).unwrap());
    fs::write(&file, "wrong").unwrap();
    change_time(&file);
    assert!(setup.holds(Verify::Quick).unwrap(), "nothing shows it");
    assert!(!setup.holds(Verify::Full).unwrap());
}

/// While another installer's processors run, a file that both make is missing for a while.
#[tokio::test]
async fn whoever_waited_for_a_turn_looks_again() {
    let folder = tempfile::tempdir().unwrap();
    let (setup, file) = finished(&folder);
    fs::remove_file(&file).unwrap();
    let turn = TURN.lock().await;
    let endpoints = Endpoints::mock("http://127.0.0.1:9").unwrap();
    let client = Client::new(endpoints, "test", ClientOptions::default()).unwrap();
    let job = spawn_job(&Handle::current(), move |ctx| async move {
        // There is no Java to run: starting over would fail.
        let setup = Arc::into_inner(setup).unwrap();
        setup.run(Verify::Quick, &client, &ctx).await
    });
    // On this one thread the job runs when the test waits, and stops at the turn.
    tokio::time::sleep(Duration::from_millis(300)).await;
    fs::write(&file, "right").unwrap();
    drop(turn);
    let done = tokio::time::timeout(Duration::from_secs(60), job.wait()).await;
    done.unwrap().unwrap();
}

/// A program that writes over a file changes it for a game that has it open.
#[test]
fn an_old_file_is_deleted_before_a_run_unless_it_is_known_to_be_right() {
    let folder = tempfile::tempdir().unwrap();
    let (setup, file) = finished(&folder);
    let sha1 = sha1_of(&file).unwrap();
    let plan = |sha1| Plan {
        steps: Vec::new(),
        made: BTreeMap::from([(file.clone(), sha1)]),
        _temp: tempfile::tempdir().unwrap(),
    };
    setup.clear(&plan(Some(sha1))).unwrap();
    assert!(file.exists());
    setup.clear(&plan(None)).unwrap();
    assert!(!file.exists());
    assert!(file.parent().unwrap().is_dir());
}

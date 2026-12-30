//! Hand-written logs in the shapes that the loaders print, and jars made here. No server of
//! Minecraft's ran for any of them.

use std::fs;
use std::io::{Cursor, Write as _};
use std::path::Path;

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::*;

macro_rules! log {
    ($name:literal) => {
        include_str!(concat!(
            "../../../tests/fixtures/server/crash/",
            $name,
            ".txt"
        ))
    };
}

fn installed(file: &str, id: &str, name: &str) -> ModInfo {
    ModInfo {
        file_name: file.to_owned(),
        mod_id: Some(id.to_owned()),
        name: name.to_owned(),
        version: None,
        made_for: Vec::new(),
        fit: crate::mods::Fit::CantTell,
        enabled: true,
    }
}

/// The library comes first, so that nothing is blamed for being first.
fn mods() -> [ModInfo; 2] {
    [
        installed("lib-1.0.jar", "lib", "Lib"),
        installed("shiny-1.0.jar", "shiny", "Shiny Things"),
    ]
}

fn lines(text: &str) -> Vec<String> {
    text.lines().map(str::to_owned).collect()
}

fn blamed_for(log: &str) -> Option<(String, Pattern)> {
    let cause = explain_crash(&lines(log), "", &mods())?;
    Some((cause.file, cause.pattern))
}

fn shiny(pattern: Pattern) -> Option<(String, Pattern)> {
    Some(("shiny-1.0.jar".to_owned(), pattern))
}

#[test]
fn each_shape_of_fabrics_log_names_the_mod() {
    for (log, pattern) in [
        (log!("fabric-entrypoint"), Pattern::ClientEntrypoint),
        (log!("fabric-class"), Pattern::ClientClass),
        (log!("fabric-environment"), Pattern::WrongSide),
        (log!("fabric-requires"), Pattern::Requirement),
        (log!("fabric-mixin"), Pattern::Mixin),
        (log!("fabric-mixin-by-id"), Pattern::Mixin),
    ] {
        assert_eq!(blamed_for(log), shiny(pattern), "{log}");
    }
}

#[test]
fn each_shape_of_quilts_log_names_the_mod() {
    for (log, pattern) in [
        (log!("quilt-requires"), Pattern::Requirement),
        (log!("quilt-entrypoint"), Pattern::ClientEntrypoint),
        (log!("quilt-class"), Pattern::ClientClass),
    ] {
        assert_eq!(blamed_for(log), shiny(pattern), "{log}");
    }
}

#[test]
fn each_shape_of_forges_log_names_the_mod() {
    for (log, pattern) in [
        (log!("forge-dist"), Pattern::WrongSide),
        (log!("forge-frames"), Pattern::WrongSide),
        (log!("forge-class"), Pattern::ClientClass),
    ] {
        assert_eq!(blamed_for(log), shiny(pattern), "{log}");
    }
}

#[test]
fn each_shape_of_neoforges_log_names_the_mod() {
    for (log, pattern) in [
        (log!("neoforge-dist"), Pattern::WrongSide),
        (log!("neoforge-class"), Pattern::ClientClass),
    ] {
        assert_eq!(blamed_for(log), shiny(pattern), "{log}");
    }
}

#[test]
fn a_crash_report_names_the_mod_when_the_console_does_not() {
    let cause = explain_crash(&[], log!("forge-report"), &mods()).unwrap();
    assert_eq!(cause.file, "shiny-1.0.jar");
    let said = LoadCrash::Named(cause).sentence();
    let wanted = "Shiny Things (shiny-1.0.jar) is made for the game window, not for a server.";
    assert_eq!(said, wanted);
}

/// A warning with a client class in it is what many mods print on a server that goes on.
#[test]
fn a_log_that_blames_no_mod_names_none() {
    assert_eq!(blamed_for(log!("nothing")), None);
    assert_eq!(blamed_for(log!("missing-library")), None);
}

#[test]
fn a_mod_that_is_switched_off_is_not_blamed() {
    let mut mods = mods();
    mods[1].file_name = "shiny-1.0.jar.disabled".to_owned();
    mods[1].enabled = false;
    let log = lines(log!("fabric-entrypoint"));
    assert_eq!(explain_crash(&log, "", &mods), None);
}

#[test]
fn of_two_files_that_fit_a_line_the_longer_name_is_meant() {
    let mods = [
        installed("Things.jar", "a", "A"),
        installed("Shiny Things.jar", "b", "B"),
    ];
    let log = lines("Mixin apply failed mods/Shiny Things.jar");
    assert_eq!(explain_crash(&log, "", &mods).unwrap().mod_name, "B");
}

fn jar(path: &Path, file: &str, text: &str) {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file(file, SimpleFileOptions::default()).unwrap();
    zip.write_all(text.as_bytes()).unwrap();
    fs::write(path, zip.finish().unwrap().into_inner()).unwrap();
}

#[test]
fn an_id_in_the_log_leads_to_the_jar_through_each_kind_of_metadata() {
    let toml = "modLoader = \"javafml\"\n[[mods]]\nmodId = \"shiny\"\ndisplayName = \"Shiny\"\n";
    for (loader, file, text) in [
        (
            "fabric",
            "fabric.mod.json",
            r#"{"id": "shiny", "name": "Shiny"}"#,
        ),
        (
            "quilt",
            "quilt.mod.json",
            r#"{"quilt_loader": {"id": "shiny", "metadata": {"name": "Shiny"}}}"#,
        ),
        ("forge", "META-INF/mods.toml", toml),
        ("neoforge", "META-INF/neoforge.mods.toml", toml),
        (
            "forge",
            "mcmod.info",
            r#"[{"modid": "shiny", "name": "Shiny"}]"#,
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("renamed.jar");
        jar(&path, file, text);
        let mods = [ModInfo::read(&path, &[loader]).unwrap()];
        let log = lines("[main/ERROR]: Failed to create mod instance. ModID: shiny, class a.B");
        let log = [
            log,
            lines("java.lang.NoClassDefFoundError: net/minecraft/client/A"),
        ]
        .concat();
        let cause = explain_crash(&log, "", &mods).unwrap();
        assert_eq!(
            (&*cause.mod_name, &*cause.file),
            ("Shiny", "renamed.jar"),
            "{file}"
        );
    }
}

/// A script stands in for the server.
#[cfg(unix)]
mod of_a_server {
    use std::path::PathBuf;

    use super::*;
    use crate::loader::LoaderKind;
    use crate::paths::DataPaths;
    use crate::server::{
        DEFAULT_PORT, Ended, NewServer, Server, ServerCommand, ServerStore, spawn,
    };

    const BLAMES: &str = "echo \"[main/ERROR]: Could not execute entrypoint stage 'client' due to \
                          errors, provided by 'shiny' at 'a.B'!\"";
    const READY: &str = "echo 'Done (0.5s)! For help, type \"help\"'";

    async fn run(loader: bool, script: &str) -> (tempfile::TempDir, ServerStore, String, Ended) {
        let dir = tempfile::tempdir().unwrap();
        let store = ServerStore::new(&DataPaths::current(Some(dir.path().to_owned())).unwrap());
        let new = Server::new(NewServer {
            name: "Stub".to_owned(),
            minecraft: "1.21.1".to_owned(),
            loader: loader.then(|| (LoaderKind::Fabric, "0.16.10".to_owned())),
            memory_mb: None,
            port: DEFAULT_PORT,
            operator: None,
        });
        let made = store.create(new.unwrap(), |_, _| async { Ok(()) }).await;
        let made = made.unwrap();
        let folder = store.folder(&made.id);
        fs::create_dir_all(folder.join("mods")).unwrap();
        jar(
            &folder.join("mods/shiny-1.0.jar"),
            "fabric.mod.json",
            r#"{"id": "shiny", "name": "Shiny Things"}"#,
        );
        let command = ServerCommand {
            program: PathBuf::from("/bin/sh"),
            args: vec!["-c".to_owned(), script.to_owned()],
            cwd: folder,
        };
        let ended = spawn(&command, &made, &store).unwrap().wait().await;
        (dir, store, made.id, ended)
    }

    #[tokio::test]
    async fn a_server_that_fails_early_names_its_mod_which_can_be_switched_off() {
        for script in [
            format!("{BLAMES}; exit 1"),
            format!("{READY}; {BLAMES}; exit 1"),
        ] {
            let (_dir, store, id, ended) = run(true, &script).await;
            let Some(LoadCrash::Named(cause)) = ended.crash else {
                panic!("{script}: {:?}", ended.crash);
            };
            assert_eq!(cause.mod_name, "Shiny Things");
            store.switch_mod(&id, &cause.file, false).await.unwrap();
            let mods = store.folder(&id).join("mods");
            assert!(mods.join("shiny-1.0.jar.disabled").is_file());
            assert!(!mods.join("shiny-1.0.jar").exists());
        }
    }

    #[tokio::test]
    async fn a_crash_report_of_this_start_is_read() {
        let report = "mkdir crash-reports; printf '%s\\n' '-- MOD shiny --' \
                      'java.lang.NoClassDefFoundError: net/minecraft/client/A' \
                      > crash-reports/crash-2026-12-30_10.00.00-fml.txt; exit 1";
        let (_dir, _, _, ended) = run(true, report).await;
        assert!(
            matches!(ended.crash, Some(LoadCrash::Named(_))),
            "{:?}",
            ended.crash
        );
    }

    #[tokio::test]
    async fn a_log_without_a_mod_says_so() {
        let (_dir, _, _, ended) = run(true, "echo 'no idea'; exit 1").await;
        assert_eq!(ended.crash, Some(LoadCrash::Unnamed));
    }

    #[tokio::test]
    async fn a_server_without_a_loader_or_without_an_error_is_not_read_for_a_mod() {
        for (loader, script) in [
            (false, format!("{BLAMES}; exit 1")),
            (true, format!("{BLAMES}; exit 0")),
        ] {
            let (_dir, _, _, ended) = run(loader, &script).await;
            assert_eq!(ended.crash, None, "{loader} {script}");
        }
    }
}

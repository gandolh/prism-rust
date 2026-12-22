//! Runs the built `prism-rust-cli`.

use std::fs;
use std::io;
use std::path::Path;
use std::process::Command;

use prism_rust_core::lock::DataLock;
use prism_rust_core::paths::DataPaths;

const EXE: &str = env!("CARGO_BIN_EXE_prism-rust-cli");

struct Ran {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

// Clippy lets a `#[test]` unwrap, but not a helper outside one: helpers here return their errors.
fn run(command: &mut Command) -> io::Result<Ran> {
    let output = command.output()?;
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).replace('\r', "");
    Ok(Ran {
        code: output.status.code(),
        stdout: text(&output.stdout),
        stderr: text(&output.stderr),
    })
}

fn paths_in(folder: &Path) -> io::Result<Ran> {
    run(Command::new(EXE).arg("--data-dir").arg(folder).arg("paths"))
}

fn printed(root: &Path, cache: &Path, portable: &str) -> String {
    format!(
        "Data folder:   {}\nCache folder:  {}\nPortable mode: {portable}\n",
        root.display(),
        cache.display()
    )
}

#[cfg(target_os = "linux")]
#[test]
fn the_default_folders_are_the_xdg_ones() {
    let home = tempfile::tempdir().unwrap();
    let ran = run(Command::new(EXE)
        .arg("paths")
        .env("XDG_DATA_HOME", home.path().join("data"))
        .env("XDG_CACHE_HOME", home.path().join("cache")))
    .unwrap();
    let root = home.path().join("data/prism-rust");
    let cache = home.path().join("cache/prism-rust");
    assert_eq!(ran.stdout, printed(&root, &cache, "off"));
    assert_eq!(ran.stderr, "");
    assert_eq!(ran.code, Some(0));
    assert_eq!(fs::read_dir(root.join("logs")).unwrap().count(), 1);
    assert!(cache.is_dir());
}

#[test]
fn portable_txt_beside_the_exe_moves_the_data_there_unless_the_flag_says_otherwise() {
    // A hard link, not a copy: running a file that was just written can fail on Linux.
    let folder = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let exe = folder.path().join(Path::new(EXE).file_name().unwrap());
    fs::hard_link(EXE, &exe).unwrap();
    fs::write(folder.path().join("portable.txt"), "").unwrap();

    let ran = run(Command::new(&exe).arg("paths")).unwrap();
    assert_eq!(
        ran.stdout,
        printed(folder.path(), &folder.path().join("cache"), "on")
    );

    let flagged = tempfile::tempdir().unwrap();
    let ran = run(Command::new(&exe)
        .args(["paths", "--data-dir"])
        .arg(flagged.path()))
    .unwrap();
    assert_eq!(
        ran.stdout,
        printed(flagged.path(), &flagged.path().join("cache"), "off")
    );
}

/// Reading a folder as a file is `Other` here, and "access denied" on Windows.
#[cfg(unix)]
#[test]
fn a_failed_command_says_what_happened_then_the_details_then_the_log_folder() {
    let folder = tempfile::tempdir().unwrap();
    let settings = folder.path().join("settings.toml");
    fs::create_dir(&settings).unwrap();

    let ran = paths_in(folder.path()).unwrap();
    let lines: Vec<&str> = ran.stderr.lines().collect();
    assert_eq!(lines.len(), 3, "{}", ran.stderr);
    assert_eq!(
        lines[0],
        "Something went wrong. Copy the details below when you report it."
    );
    let details = format!("Details: {}: ", settings.display());
    assert!(lines[1].starts_with(&details), "{}", ran.stderr);
    assert!(lines[1].len() > details.len(), "the cause is missing");
    let logs = folder.path().join("logs");
    assert_eq!(lines[2], format!("Log folder: {}", logs.display()));
    assert_eq!(ran.code, Some(1));
}

#[test]
fn settings_warnings_wait_for_the_copy_that_holds_the_data_folder() {
    let folder = tempfile::tempdir().unwrap();
    let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
    let broken = folder.path().join("settings.toml.broken");
    fs::write(paths.settings_file(), "not toml").unwrap();

    let held = DataLock::acquire(&paths).unwrap();
    let ran = paths_in(folder.path()).unwrap();
    assert_eq!((ran.code, ran.stderr.as_str()), (Some(0), ""));
    assert!(!broken.exists());
    drop(held);

    let ran = paths_in(folder.path()).unwrap();
    assert_eq!(ran.code, Some(0));
    assert!(
        ran.stderr.contains(
            "settings.toml couldn't be read, so default settings are used. \
             The old file was kept as settings.toml.broken."
        ),
        "{}",
        ran.stderr
    );
    assert_eq!(fs::read_to_string(&broken).unwrap(), "not toml");
}

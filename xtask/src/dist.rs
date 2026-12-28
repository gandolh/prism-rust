//! `cargo xtask dist`: builds what a player downloads, one archive for Windows and one for Linux, and
//! stops. Nothing is sent anywhere.

use std::collections::HashMap;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{Cursor, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, bail, ensure};
use flate2::Compression;
use flate2::write::GzEncoder;
use sha2::{Digest, Sha256};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::{root, win};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const SUMS: &str = "SHA256SUMS";
const LINUX: &str = "x86_64-unknown-linux-gnu";
/// `DEV_OFFLINE_MARKER` in the app, which only a build with `dev-offline` holds. Its other words are in
/// every build: a `.slint` file compiles whatever the feature.
const DEV_OFFLINE_MARKER: &[u8] = b"prism-rust-dev-offline-profile";

const CLIENT_ID: &str = "PRISM_RUST_MSA_CLIENT_ID";
const CURSEFORGE_KEY: &str = "PRISM_RUST_CURSEFORGE_API_KEY";
const CONTACT: &str = "PRISM_RUST_UA_CONTACT";

const DESKTOP_ENTRY: &str = "\
[Desktop Entry]
Type=Application
Name=Prism Rust
Comment=A launcher for Minecraft: Java Edition
Exec=prism-rust
Icon=prism-rust
Terminal=false
Categories=Game;
";

const NOT_PRISM: &str = "\
Prism Rust isn't Prism Launcher, and it isn't affiliated with or endorsed by it. It isn't an official
Minecraft product, and it isn't approved by or associated with Mojang or Microsoft.
";

const FREE: &str = "\
Free software under the GPL-3.0-only licence: LICENSE has its text, and THIRD-PARTY-NOTICES.txt the
licences of the libraries and the font in it.
";

/// The paragraph about Windows is one line: a window of any width wraps it.
const ON_WINDOWS: &str = "\
How to start it

Put this folder where you want it and open prism-rust.exe. Nothing is installed.

Windows may say it protected your PC: choose More info, then Run anyway. If Smart App Control blocks \
Prism Rust instead, this build can't run on your computer while Smart App Control is on: Windows has \
no exception for one app.

Where its data goes

%LOCALAPPDATA%\\PrismRust holds your installations, with their worlds and mods, and everything that was
downloaded. It stays when you delete this folder. To keep it all beside the program instead, make an
empty file named portable.txt next to prism-rust.exe before the first start.
";

const ON_LINUX: &str = "\
How to start it

Run ./prism-rust from this folder. To have it in your desktop's menu, copy three files:

  prism-rust          to ~/.local/bin/
  prism-rust.desktop  to ~/.local/share/applications/
  prism-rust.png      to ~/.local/share/icons/hicolor/256x256/apps/

Where its data goes

~/.local/share/prism-rust holds your installations, with their worlds and mods, and
~/.cache/prism-rust what can be downloaded again. $XDG_DATA_HOME and $XDG_CACHE_HOME move them. To keep
it all beside the program instead, make an empty file named portable.txt next to it before the first
start.
";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum System {
    Windows,
    Linux,
}

/// A file in an archive.
struct Item {
    name: &'static str,
    bytes: Vec<u8>,
    is_program: bool,
}

pub fn run(args: &[OsString]) -> anyhow::Result<()> {
    let systems = systems(args)?;
    let set = env::vars_os().filter_map(|(name, value)| Some((name.into_string().ok()?, value)));
    for line in check_environment(&set.collect())? {
        println!("{line}");
    }
    ensure!(
        has_cargo_about(),
        "cargo-about is missing. Install it with: cargo install --locked cargo-about --features cli"
    );

    let root = root()?;
    let home = env::home_dir().context("no home folder")?.into_os_string();
    let dist = root.join("dist");
    fs::create_dir_all(&dist).with_context(|| dist.display().to_string())?;
    for system in &systems {
        let archive = dist.join(system.archive());
        // Whatever goes wrong now, no old archive passes for a new one.
        if archive.exists() {
            fs::remove_file(&archive).with_context(|| archive.display().to_string())?;
        }
        let program = system.build(&home)?;
        let bytes = fs::read(&program).with_context(|| program.display().to_string())?;
        ensure!(
            !holds(&bytes, DEV_OFFLINE_MARKER),
            "{} is a development build: it plays without an account",
            program.display()
        );
        ensure!(
            !holds(&bytes, home.as_encoded_bytes()),
            "{} holds the path of your home folder, and everybody who downloads it could read that",
            program.display()
        );
        let items = system.items(&root, bytes, notices(&root, system.target())?)?;
        fs::write(&archive, system.pack(&items)?).with_context(|| archive.display().to_string())?;
    }

    let mut sums = String::new();
    for name in [System::Windows, System::Linux].map(System::archive) {
        let archive = dist.join(&name);
        if archive.exists() {
            let bytes = fs::read(&archive).with_context(|| archive.display().to_string())?;
            sums += &sum_line(&bytes, &name);
            println!("dist/{name}: {} bytes", bytes.len());
        }
    }
    fs::write(dist.join(SUMS), sums).context(SUMS)?;
    println!("dist/{SUMS}");
    Ok(())
}

fn systems(args: &[OsString]) -> anyhow::Result<Vec<System>> {
    let mut asked = Vec::new();
    for arg in args {
        match arg.to_string_lossy().as_ref() {
            "--windows" => asked.push(System::Windows),
            "--linux" => asked.push(System::Linux),
            features if features.starts_with("--features") || features == "--all-features" => {
                bail!("dist builds what a player gets, so it takes no features")
            }
            other => bail!("dist doesn't know {other}: it takes --windows or --linux"),
        }
    }
    if asked.is_empty() {
        asked = vec![System::Windows, System::Linux];
    }
    asked.dedup();
    Ok(asked)
}

/// What the build takes from the environment, a line for each, never with its value.
fn check_environment(set: &HashMap<String, OsString>) -> anyhow::Result<Vec<String>> {
    let is_set = |name: &str| set.get(name).is_some_and(|value| !value.is_empty());
    ensure!(
        is_set(CLIENT_ID),
        "Set {CLIENT_ID} to the approved Azure client ID, then run this again."
    );
    let words = |name: &str| if is_set(name) { "set" } else { "not set" };
    let mut lines: Vec<String> = [CLIENT_ID, CURSEFORGE_KEY, CONTACT]
        .iter()
        .map(|name| format!("{name}: {}", words(name)))
        .collect();
    if !is_set(CURSEFORGE_KEY) {
        lines.push("Building without CurseForge.".to_owned());
    }
    Ok(lines)
}

fn holds(program: &[u8], words: &[u8]) -> bool {
    program.windows(words.len()).any(|bytes| bytes == words)
}

/// As `sha256sum -c` reads it.
fn sum_line(bytes: &[u8], name: &str) -> String {
    let digest = Sha256::digest(bytes);
    let digits: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{digits}  {name}\n")
}

impl System {
    fn target(self) -> &'static str {
        match self {
            Self::Windows => win::TARGET,
            Self::Linux => LINUX,
        }
    }

    /// Its name in `dist/`.
    fn archive(self) -> String {
        match self {
            Self::Windows => format!("prism-rust-{VERSION}-windows-x64.zip"),
            Self::Linux => format!("prism-rust-{VERSION}-linux-x64.tar.gz"),
        }
    }

    /// The app alone, with no features. Answers where it is.
    fn build(self, home: &OsStr) -> anyhow::Result<PathBuf> {
        let mut cargo = match self {
            Self::Windows => win::cargo_for_windows()?,
            Self::Linux => crate::cargo(),
        };
        let target = self.target();
        cargo.args(["build", "--release", "--locked", "-p", "prism-rust"]);
        cargo.args(["--target", target]);
        // A panic names its source file, and the crates' files are in the builder's home folder.
        let mut remap = OsString::from("--remap-path-prefix=");
        remap.push(home);
        remap.push("=~");
        cargo.env("CARGO_ENCODED_RUSTFLAGS", remap);
        eprintln!("==> building for {target}");
        let status = cargo.status().context("cargo couldn't be started")?;
        ensure!(status.success(), "the build for {target} failed");
        let name = match self {
            Self::Windows => win::APP,
            Self::Linux => "prism-rust",
        };
        let folder = win::target_folder()?.join(target).join("release");
        Ok(folder.join(name))
    }

    fn items(self, root: &Path, program: Vec<u8>, notices: Vec<u8>) -> anyhow::Result<Vec<Item>> {
        let file = |name, bytes| Item {
            name,
            bytes,
            is_program: false,
        };
        let read = |path: &str| fs::read(root.join(path)).with_context(|| path.to_owned());
        let (program_name, words) = match self {
            Self::Windows => (win::APP, ON_WINDOWS),
            Self::Linux => ("prism-rust", ON_LINUX),
        };
        let readme = format!(
            "Prism Rust {VERSION}\n\nA launcher for Minecraft: Java Edition.\n\n\
             {NOT_PRISM}\n{words}\n{FREE}"
        );
        let mut items = vec![
            Item {
                name: program_name,
                bytes: program,
                is_program: true,
            },
            file("LICENSE", read("LICENSE")?),
            file("THIRD-PARTY-NOTICES.txt", notices),
            file("README.txt", readme.into_bytes()),
        ];
        if self == Self::Linux {
            let picture = read("crates/app/assets/prism-rust.png")?;
            items.push(file("prism-rust.desktop", DESKTOP_ENTRY.into()));
            items.push(file("prism-rust.png", picture));
        }
        Ok(items)
    }

    /// Windows unpacks into a folder of its own; `tar` doesn't, so there everything is in one already.
    fn pack(self, items: &[Item]) -> anyhow::Result<Vec<u8>> {
        match self {
            Self::Windows => pack_zip(items),
            Self::Linux => pack_tar(items, &format!("prism-rust-{VERSION}")),
        }
    }
}

/// Every file has the format's first date, so the same files make the same archive.
fn pack_zip(items: &[Item]) -> anyhow::Result<Vec<u8>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for item in items {
        zip.start_file(item.name, SimpleFileOptions::default())?;
        zip.write_all(&item.bytes)?;
    }
    Ok(zip.finish()?.into_inner())
}

/// 1980-01-01, as in the zip. No owner's name is written.
fn pack_tar(items: &[Item], folder: &str) -> anyhow::Result<Vec<u8>> {
    const FIRST_DAY_OF_1980: u64 = 315_532_800;
    let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::best()));
    for item in items {
        let mut header = tar::Header::new_gnu();
        header.set_size(item.bytes.len() as u64);
        header.set_mode(if item.is_program { 0o755 } else { 0o644 });
        header.set_mtime(FIRST_DAY_OF_1980);
        let name = format!("{folder}/{}", item.name);
        tar.append_data(&mut header, name, item.bytes.as_slice())?;
    }
    Ok(tar.into_inner()?.finish()?)
}

/// The licences of everything the target's program is made of. One that `about.toml` doesn't accept
/// is an error.
fn notices(root: &Path, target: &str) -> anyhow::Result<Vec<u8>> {
    eprintln!("==> collecting licences for {target}");
    let output = crate::cargo()
        .args([
            "about", "generate", "--fail", "--locked", "--target", target,
        ])
        .args(["--config", "about.toml", "--manifest-path"])
        .args(["crates/app/Cargo.toml", "about.hbs"])
        .stderr(Stdio::inherit())
        .output()
        .context("cargo-about couldn't be started")?;
    ensure!(
        output.status.success(),
        "a licence is missing or isn't accepted"
    );
    let mut notices = output.stdout;
    // The font is compiled in, and cargo knows only crates.
    let font = root.join("crates/app/assets/OFL.txt");
    let licence = fs::read(&font).with_context(|| font.display().to_string())?;
    notices.extend(b"\n----\n\nUsed by: the font Noto Sans\n\n");
    notices.extend(licence);
    Ok(notices)
}

fn has_cargo_about() -> bool {
    let mut cargo = crate::cargo();
    cargo.args(["about", "--version"]);
    runs(&mut cargo)
}

fn runs(command: &mut Command) -> bool {
    let status = command.stdout(Stdio::null()).stderr(Stdio::null()).status();
    status.is_ok_and(|status| status.success())
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;

    use super::*;

    fn words(line: &str) -> Vec<OsString> {
        line.split_whitespace().map(OsString::from).collect()
    }

    fn set(names: &[(&str, &str)]) -> HashMap<String, OsString> {
        let pair = |(name, value): &(&str, &str)| ((*name).to_owned(), OsString::from(value));
        names.iter().map(pair).collect()
    }

    #[test]
    fn both_systems_are_built_unless_one_is_named_and_never_with_a_feature() {
        use System::{Linux, Windows};
        assert_eq!(systems(&[]).unwrap(), [Windows, Linux]);
        assert_eq!(systems(&words("--linux")).unwrap(), [Linux]);
        assert_eq!(systems(&words("--windows --windows")).unwrap(), [Windows]);
        for line in [
            "--features dev-offline",
            "--linux --features=dev-offline",
            "--all-features",
        ] {
            let refused = systems(&words(line)).unwrap_err().to_string();
            assert_eq!(
                refused, "dist builds what a player gets, so it takes no features",
                "{line}"
            );
        }
        assert!(systems(&words("--release")).is_err());
    }

    #[test]
    fn a_build_needs_the_client_id_and_shows_no_value() {
        for missing in [
            set(&[]),
            set(&[("PRISM_RUST_MSA_CLIENT_ID", "")]),
            set(&[("PRISM_RUST_CURSEFORGE_API_KEY", "a-key")]),
        ] {
            assert_eq!(
                check_environment(&missing).unwrap_err().to_string(),
                "Set PRISM_RUST_MSA_CLIENT_ID to the approved Azure client ID, then run this again."
            );
        }
        let id = ("PRISM_RUST_MSA_CLIENT_ID", "an-id");
        assert_eq!(
            check_environment(&set(&[id])).unwrap(),
            [
                "PRISM_RUST_MSA_CLIENT_ID: set",
                "PRISM_RUST_CURSEFORGE_API_KEY: not set",
                "PRISM_RUST_UA_CONTACT: not set",
                "Building without CurseForge.",
            ]
        );
        let key = ("PRISM_RUST_CURSEFORGE_API_KEY", "a-key");
        let contact = ("PRISM_RUST_UA_CONTACT", "https://example.org");
        assert_eq!(
            check_environment(&set(&[id, key, contact])).unwrap(),
            [
                "PRISM_RUST_MSA_CLIENT_ID: set",
                "PRISM_RUST_CURSEFORGE_API_KEY: set",
                "PRISM_RUST_UA_CONTACT: set",
            ]
        );
    }

    #[test]
    fn a_development_build_is_known_by_its_marker_alone() {
        let with = |words: &str| [b"\x7fELF\0", words.as_bytes(), b"\0\xff"].concat();
        assert!(holds(
            &with("prism-rust-dev-offline-profile"),
            DEV_OFFLINE_MARKER
        ));
        assert!(holds(b"prism-rust-dev-offline-profile", DEV_OFFLINE_MARKER));
        let other_words = with("Player name, offline_name, dev-offline");
        assert!(!holds(&other_words, DEV_OFFLINE_MARKER));
        assert!(!holds(b"", DEV_OFFLINE_MARKER));
    }

    /// A folder with the files `dist` takes from the repo.
    fn repo() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        let assets = root.path().join("crates/app/assets");
        fs::create_dir_all(&assets).unwrap();
        fs::write(root.path().join("LICENSE"), "the licence").unwrap();
        fs::write(assets.join("prism-rust.png"), "the picture").unwrap();
        root
    }

    fn packed(system: System) -> Vec<u8> {
        let items = system.items(repo().path(), b"the program".to_vec(), b"notices".to_vec());
        system.pack(&items.unwrap()).unwrap()
    }

    #[test]
    fn the_windows_zip_holds_the_program_and_its_papers() {
        let mut zip = zip::ZipArchive::new(Cursor::new(packed(System::Windows))).unwrap();
        let mut names: Vec<String> = zip
            .file_names()
            .map(|name| name.unwrap().into_owned())
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "LICENSE",
                "README.txt",
                "THIRD-PARTY-NOTICES.txt",
                "prism-rust.exe"
            ]
        );
        let mut read = |name: &str| {
            let mut text = String::new();
            zip.by_name(name)
                .unwrap()
                .read_to_string(&mut text)
                .unwrap();
            text
        };
        assert_eq!(read("prism-rust.exe"), "the program");
        assert_eq!(read("LICENSE"), "the licence");
        assert_eq!(read("THIRD-PARTY-NOTICES.txt"), "notices");
        let readme = read("README.txt");
        for words in [
            "Prism Rust isn't Prism Launcher, and it isn't affiliated with or endorsed by it.",
            "Windows may say it protected your PC: choose More info, then Run anyway. If Smart App \
             Control blocks Prism Rust instead, this build can't run on your computer while Smart App \
             Control is on: Windows has no exception for one app.",
            "%LOCALAPPDATA%\\PrismRust",
        ] {
            assert!(readme.contains(words), "{words}");
        }
    }

    #[test]
    fn the_linux_archive_holds_a_program_that_can_run_and_its_menu_entry() {
        let bytes = packed(System::Linux);
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(bytes.as_slice()));
        let mut found = Vec::new();
        for entry in tar.entries().unwrap() {
            let mut entry = entry.unwrap();
            let mut text = String::new();
            entry.read_to_string(&mut text).unwrap();
            let name = entry.path().unwrap().display().to_string();
            let name = name
                .strip_prefix(&format!("prism-rust-{VERSION}/"))
                .unwrap();
            found.push((name.to_owned(), entry.header().mode().unwrap(), text));
        }
        let names: Vec<(&str, u32)> = found.iter().map(|it| (it.0.as_str(), it.1)).collect();
        assert_eq!(
            names,
            [
                ("prism-rust", 0o755),
                ("LICENSE", 0o644),
                ("THIRD-PARTY-NOTICES.txt", 0o644),
                ("README.txt", 0o644),
                ("prism-rust.desktop", 0o644),
                ("prism-rust.png", 0o644),
            ]
        );
        assert_eq!(found[0].2, "the program");
        assert!(!found[3].2.contains("Smart App Control"));
        assert_eq!(found[5].2, "the picture");
    }

    #[test]
    fn a_sum_is_a_line_that_sha256sum_reads() {
        // `printf abc | sha256sum`
        assert_eq!(
            sum_line(b"abc", "a.zip"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  a.zip\n"
        );
    }

    /// Else a licence that the gate lets in stops the next release.
    #[test]
    fn the_notices_accept_what_cargo_deny_allows() {
        let list = |file: &str, at: fn(&toml::Table) -> &toml::Value| {
            let text = fs::read_to_string(root().unwrap().join(file)).unwrap();
            at(&text.parse().unwrap()).as_array().unwrap().clone()
        };
        assert_eq!(
            list("about.toml", |table| &table["accepted"]),
            list("deny.toml", |table| &table["licenses"]["allow"])
        );
    }
}

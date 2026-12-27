//! `cargo xtask win`: builds the two programs for Windows from WSL with llvm-mingw, and runs the
//! dev CLI or the tests on Windows itself.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::SystemTime;

use anyhow::{Context, ensure};

const TARGET: &str = "x86_64-pc-windows-gnullvm";
const RUNNER: &str = "CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_RUNNER";
const LLVM_MINGW: &str = "llvm-mingw-20261215-ucrt-ubuntu-22.04-x86_64";
const CLI: &str = "prism-rust-cli.exe";
const APP: &str = "prism-rust.exe";

pub fn run(args: &[OsString]) -> anyhow::Result<ExitCode> {
    match args.split_first() {
        Some((first, rest)) if first == "test" => test(rest),
        _ => build_and_run(args),
    }
}

fn build_and_run(args: &[OsString]) -> anyhow::Result<ExitCode> {
    let options = Options::parse(args);
    if let Some(manifest) = options.manifest_path {
        ensure!(
            options.cli_args.is_empty(),
            "what --manifest-path builds isn't started, so it takes no arguments"
        );
        return build_and_copy(Path::new(manifest), options.release);
    }
    ensure!(
        options.build_only || !options.cli_args.is_empty(),
        "say what the dev CLI should do, or --build-only"
    );
    let mut cargo = cargo_for_windows()?;
    cargo.args(["build", "--target", TARGET]);
    cargo.args(["-p", "prism-rust-cli", "-p", "prism-rust"]);
    if options.release {
        cargo.arg("--release");
    }
    if let Some(features) = options.features {
        cargo.arg("--features").arg(app_features(features)?);
    }
    let status = cargo.status().context("cargo couldn't be started")?;
    if !status.success() {
        return Ok(crate::exit_code(status));
    }

    let built = target_folder()?.join(TARGET).join(profile(options.release));
    let folder = dev_folder()?;
    for exe in [CLI, APP] {
        copy_if_changed(&built.join(exe), &folder.join(exe))?;
    }
    // The data stays in the dev folder, away from a player's own.
    let portable = folder.join("portable.txt");
    if !portable.exists() {
        fs::write(&portable, "").with_context(|| portable.display().to_string())?;
    }
    if options.build_only {
        eprintln!("==> {}", folder.display());
        return Ok(ExitCode::SUCCESS);
    }
    start(&folder.join(CLI), options.cli_args)
}

/// Builds a crate outside this workspace, one of `spikes/`, and copies its programs to the dev
/// folder. It starts none of them.
fn build_and_copy(manifest: &Path, release: bool) -> anyhow::Result<ExitCode> {
    // cargo itself runs in the repo's root.
    let manifest = std::path::absolute(manifest)?;
    let target = target_folder()?.join("spikes");
    let built = target.join(TARGET).join(profile(release));
    let mut cargo = cargo_for_windows()?;
    cargo.args(["build", "--target", TARGET, "--manifest-path"]);
    cargo.arg(&manifest).arg("--target-dir").arg(&target);
    if release {
        cargo.arg("--release");
    }
    let status = cargo.status().context("cargo couldn't be started")?;
    if !status.success() {
        return Ok(crate::exit_code(status));
    }

    let folder = dev_folder()?;
    for entry in fs::read_dir(&built).with_context(|| built.display().to_string())? {
        let exe = entry?.path();
        if exe.extension().is_some_and(|extension| extension == "exe") {
            copy_if_changed(&exe, &folder.join(exe.file_name().context("no name")?))?;
        }
    }
    eprintln!("==> {}", folder.display());
    Ok(ExitCode::SUCCESS)
}

/// `dev-offline` as `prism-rust/dev-offline`: cargo wants the package's name when it builds two.
fn app_features(list: &OsString) -> anyhow::Result<String> {
    let list = list.to_str().context("the features aren't text")?;
    let named: Vec<String> = list
        .split(',')
        .map(|feature| format!("prism-rust/{feature}"))
        .collect();
    Ok(named.join(","))
}

fn profile(release: bool) -> &'static str {
    if release { "release" } else { "debug" }
}

struct Options<'a> {
    release: bool,
    build_only: bool,
    manifest_path: Option<&'a OsString>,
    features: Option<&'a OsString>,
    cli_args: &'a [OsString],
}

impl<'a> Options<'a> {
    /// Ours come first; from the first word that isn't one, everything is the dev CLI's.
    fn parse(args: &'a [OsString]) -> Self {
        let mut options = Self {
            release: false,
            build_only: false,
            manifest_path: None,
            features: None,
            cli_args: args,
        };
        while let Some((first, rest)) = options.cli_args.split_first() {
            if first == "--release" {
                options.release = true;
            } else if first == "--build-only" {
                options.build_only = true;
            } else if first == "--manifest-path"
                && let Some((path, rest)) = rest.split_first()
            {
                options.manifest_path = Some(path);
                options.cli_args = rest;
                continue;
            } else if first == "--features"
                && let Some((list, rest)) = rest.split_first()
            {
                options.features = Some(list);
                options.cli_args = rest;
                continue;
            } else {
                break;
            }
            options.cli_args = rest;
        }
        options
    }
}

/// `cargo test` for Windows. cargo hands each test program to [`run_test_exe`].
fn test(args: &[OsString]) -> anyhow::Result<ExitCode> {
    let xtask = env::current_exe()?;
    let mut cargo = cargo_for_windows()?;
    cargo.env(RUNNER, format!("{} win-run", xtask.display()));
    cargo.args(["test", "--target", TARGET]);
    cargo.args(test_args(args));
    let status = cargo.status().context("cargo couldn't be started")?;
    Ok(crate::exit_code(status))
}

/// The core alone unless a package is named: the dev CLI's tests start it by its path in WSL. insta
/// finds the recorded snapshots by such a path too, so the tests that compare with one are skipped.
fn test_args(args: &[OsString]) -> Vec<OsString> {
    let split = args.iter().position(|arg| arg == "--");
    let (for_cargo, for_tests) = args.split_at(split.unwrap_or(args.len()));
    let mut all = Vec::new();
    if !for_cargo.iter().any(|arg| arg == "-p") {
        all.extend(["-p", "prism-rust-core"].map(OsString::from));
    }
    all.extend_from_slice(for_cargo);
    all.extend(["--", "--skip", "snapshot_"].map(OsString::from));
    all.extend(for_tests.iter().skip(1).cloned());
    all
}

/// `cargo xtask win-run <test program> <args>`, which only cargo calls.
pub fn run_test_exe(args: &[OsString]) -> anyhow::Result<ExitCode> {
    let (exe, args) = args.split_first().context("no test program")?;
    let exe = Path::new(exe);
    let folder = dev_folder()?.join("tests");
    fs::create_dir_all(&folder).with_context(|| folder.display().to_string())?;
    let copy = folder.join(name_without_hash(exe).context("no test program")?);
    copy_if_changed(exe, &copy)?;
    start(&copy, args)
}

/// cargo names a test program anew after some changes; one name keeps old ones from piling up.
fn name_without_hash(exe: &Path) -> Option<String> {
    let stem = exe.file_stem()?.to_str()?;
    let name = stem.rsplit_once('-').map_or(stem, |(name, _hash)| name);
    Some(format!("{name}.exe"))
}

/// Runs a Windows program from its own folder, with this terminal, to its end.
fn start(exe: &Path, args: &[OsString]) -> anyhow::Result<ExitCode> {
    let mut command = Command::new(exe);
    command.args(args);
    if let Some(folder) = exe.parent() {
        command.current_dir(folder);
    }
    let status = command
        .status()
        .with_context(|| format!("{} couldn't be started", exe.display()))?;
    Ok(crate::exit_code(status))
}

/// cargo with llvm-mingw's programs on its `PATH`.
fn cargo_for_windows() -> anyhow::Result<Command> {
    let folder = match env::var_os("PRISM_RUST_LLVM_MINGW") {
        Some(folder) => PathBuf::from(folder),
        None => env::home_dir()
            .context("no home folder")?
            .join(".local/share/llvm-mingw")
            .join(LLVM_MINGW),
    };
    let bin = folder.join("bin");
    ensure!(
        bin.is_dir(),
        "llvm-mingw isn't in {}. corpus/wiki/windows-builds.md says how to get it. If it is \
         somewhere else, set PRISM_RUST_LLVM_MINGW to its folder.",
        folder.display()
    );
    let path = env::var_os("PATH").unwrap_or_default();
    let path = env::join_paths(std::iter::once(bin).chain(env::split_paths(&path)))?;
    let mut cargo = crate::cargo();
    cargo.env("PATH", path);
    Ok(cargo)
}

/// cargo's `target` folder: this program is in its `debug`.
fn target_folder() -> anyhow::Result<PathBuf> {
    let exe = env::current_exe()?;
    let folder = exe.parent().and_then(Path::parent);
    Ok(folder.context("no target folder")?.to_owned())
}

/// `%LOCALAPPDATA%\PrismRustDev` as WSL sees it, made if missing. On the Windows drive because
/// Windows runs programs slowly from WSL's, and short to stay far from MAX_PATH.
fn dev_folder() -> anyhow::Result<PathBuf> {
    let folder = match env::var_os("PRISM_RUST_WIN_DIR") {
        Some(folder) => PathBuf::from(folder),
        None => {
            // cmd complains when it starts in a WSL folder.
            let local = text_from(
                Command::new("cmd.exe")
                    .args(["/d", "/c", "echo %LOCALAPPDATA%"])
                    .current_dir("/mnt/c"),
            )?;
            PathBuf::from(text_from(Command::new("wslpath").arg(local))?).join("PrismRustDev")
        }
    };
    fs::create_dir_all(&folder).with_context(|| folder.display().to_string())?;
    Ok(folder)
}

fn text_from(command: &mut Command) -> anyhow::Result<String> {
    let name = command.get_program().display().to_string();
    let output = command.output().with_context(|| name.clone())?;
    ensure!(output.status.success(), "{name}: {}", output.status);
    let text = String::from_utf8(output.stdout).with_context(|| name)?;
    Ok(text.trim_end().to_owned())
}

/// A program that is still running can't be replaced, so one that didn't change is left alone.
fn copy_if_changed(from: &Path, to: &Path) -> anyhow::Result<()> {
    let built = fs::metadata(from).with_context(|| from.display().to_string())?;
    let time = built.modified()?;
    let is_same = |old: fs::Metadata| {
        old.len() == built.len()
            && old
                .modified()
                .is_ok_and(|old| in_seconds(old) == in_seconds(time))
    };
    if fs::metadata(to).is_ok_and(is_same) {
        return Ok(());
    }
    let copy = || {
        fs::copy(from, to)?;
        fs::File::options().write(true).open(to)?.set_modified(time)
    };
    copy().with_context(|| format!("{} couldn't be replaced. Is it running?", to.display()))
}

/// WSL sets a time on the Windows drive in whole seconds.
fn in_seconds(time: SystemTime) -> Option<u64> {
    let since = time.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    Some(since.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<OsString> {
        line.split_whitespace().map(OsString::from).collect()
    }

    #[test]
    fn only_the_leading_options_are_ours() {
        let args = words("--release versions --all --build-only");
        let options = Options::parse(&args);
        assert!(options.release);
        assert!(!options.build_only);
        assert_eq!(options.manifest_path, None);
        assert_eq!(options.cli_args, words("versions --all --build-only"));
    }

    #[test]
    fn a_manifest_path_is_ours_with_the_word_after_it() {
        let args = words("--manifest-path spikes/a/Cargo.toml --release");
        let options = Options::parse(&args);
        assert_eq!(options.manifest_path, Some(&"spikes/a/Cargo.toml".into()));
        assert!(options.release);
        assert_eq!(options.cli_args, words(""));
    }

    #[test]
    fn features_are_the_apps() {
        let args = words("--build-only --features dev-offline,other versions");
        let options = Options::parse(&args);
        assert!(options.build_only);
        assert_eq!(options.cli_args, words("versions"));
        assert_eq!(
            app_features(options.features.unwrap()).unwrap(),
            "prism-rust/dev-offline,prism-rust/other"
        );
    }

    #[test]
    fn snapshots_are_skipped_whatever_the_tests_are_told() {
        assert_eq!(
            test_args(&[]),
            words("-p prism-rust-core -- --skip snapshot_")
        );
        assert_eq!(
            test_args(&words("-p prism-rust lock -- --nocapture")),
            words("-p prism-rust lock -- --skip snapshot_ --nocapture")
        );
    }

    #[test]
    fn a_test_program_keeps_one_name() {
        let name = |path| name_without_hash(Path::new(path));
        assert_eq!(
            name("deps/prism_rust_core-0a1b2c3d4e5f6071.exe").as_deref(),
            Some("prism_rust_core.exe")
        );
        assert_eq!(name("rust_out.exe").as_deref(), Some("rust_out.exe"));
    }
}

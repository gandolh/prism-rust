# Task 01: Workspace, quality gates and the data folder

**Builder:** Opus: every later brief copies what this one lays down (errors, safe writes, the gate), so these calls have to be right the first time.

**Before you start:** run `brief-board guide`.

## Context

The repo holds the README, the license and the corpus; no code. This brief lays down the Cargo workspace,
the gate every commit passes, and what every later brief leans on: the data folder, the settings file,
error kinds a player can act on, safe file writes, the one-launcher lock and the launcher's log files. At
the end `cargo xtask check` passes and `prism-rust-cli paths` prints the data folder. Read
[architecture.md](../../wiki/architecture.md), [engineering.md](../../wiki/engineering.md) (crates, data
folder, saved state, errors, quality gates, traps), [decisions.md](../../wiki/decisions.md), [glossary.md](../../wiki/glossary.md).

Prism, for concepts only: `launcher/Application.cpp` (the data path and portable mode, lines 370 to 420;
settings registered with defaults, lines 640 to 770), `launcher/FileSystem.cpp` (the `!` check near line
1090), `launcher/settings/SettingsObject.cpp` (one place registers every setting), `libraries/LocalPeer`
(Prism's single-instance check; we use a lock file).

## Decisions

- **Workspace** per architecture.md: `crates/core` (package `prism-rust-core`, library), `crates/cli`
  (package and binary `prism-rust-cli`), `crates/app` (package and binary `prism-rust`:
  `#![windows_subsystem = "windows"]` and an empty `main` until briefs 08 and 09), `xtask` (binary).
  `.cargo/config.toml` holds `[alias] xtask = "run --package xtask --"`. `.gitignore` holds `/target`.
- **Toolchain:** `rust-toolchain.toml` channel `1.100.1`, profile minimal, components rustfmt and clippy.
  Workspace: edition 2024, resolver 3, `rust-version = "1.100.1"`, `[workspace.package]` version `0.1.0`,
  license `GPL-3.0-only`, `publish = false`. No `repository` or author field (no account name in Cargo.toml).
  Profiles exactly as engineering.md's, with `[profile.dev.package."*"] opt-level = 2`.
- **Lints** per engineering.md: `[workspace.lints.rust] unsafe_code = "deny"`; clippy `all` deny at priority
  -1, `unwrap_used`, `expect_used`, `dbg_macro`, `todo` warn. Every crate has `[lints] workspace = true`.
  Core adds `#![deny(clippy::print_stdout, clippy::print_stderr)]` in `lib.rs`, since a package can't add
  lints beside `workspace = true`. `clippy.toml` sets `allow-unwrap-in-tests` and `allow-expect-in-tests`:
  tests may unwrap, code may not, and `-D warnings` turns the warns into failures. `#![forbid(unsafe_code)]`
  in core and cli.
- **deny.toml:** advisories on; licenses allowed exactly engineering.md's list; bans
  `multiple-versions = "warn"`; sources crates.io only. Install the tool with `cargo install --locked cargo-deny`;
  `cargo xtask check` prints that command when the tool is missing.
- **xtask:** `check` runs `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace`, `cargo deny check`, in order, stopping at the first failure with its exit code.
  `fast` runs the first two. An unknown subcommand prints the list. Both use plain `std::process::Command`;
  later subcommands may add dependencies (brief 03's fixtures use core's client).
- **Data folder** (`paths.rs`, `dirs` 7.0.0): Linux `$XDG_DATA_HOME/prism-rust` with caches in
  `$XDG_CACHE_HOME/prism-rust`; Windows `%LOCALAPPDATA%\PrismRust`; macOS
  `~/Library/Application Support/PrismRust`; on Windows and macOS the cache is the `cache` folder inside.
  Order: the dev CLI's `--data-dir <path>`, then a `portable.txt` beside the exe (the data folder is the
  exe's own folder, as Prism does, cache inside), then the platform default. Resolution is a pure function
  of its inputs (os, the dirs values, the exe's folder, whether `portable.txt` exists, the flag), so Linux
  tests cover all three systems.
- **Path warnings** (engineering.md traps): a data folder path over 200 characters, or one containing `!`.
- **Settings** (`settings.rs`): `settings.toml` in the data folder. `Settings { format_version: u32 (1),
  concurrent_downloads: u8 (default 6, clamped to 1..=16 with a warning), extra: toml::Table }`, `extra`
  flattened so unknown keys survive a save; `#[serde(default)]`, never `deny_unknown_fields`. No file: defaults,
  nothing written. A file that won't parse falls back to `settings.toml.bak`; if that fails too, the file is
  renamed to `settings.toml.broken` and defaults load. A `format_version` above 1 loads leniently and
  `save` refuses to overwrite it.
- **Errors** (`error.rs`): one `Error` struct (thiserror) with an `ErrorKind`, a context string and an
  optional source, built through constructors (`Error::new(kind, context)`, `Error::io(path, err)`,
  `.with_source(..)`), so later briefs add errors without editing an enum. `ErrorKind`: engineering.md's
  Offline, ServerDown, ClockWrong, DiskFull, NoPermission, FileInUse, Corrupted, GameRunning, plus
  AlreadyRunning, Unsupported (this computer or version can't), Invalid (the player's input: an unknown
  version, a bad name), Cancelled and Other. Not `#[non_exhaustive]`: `ErrorKind::sentence()` matches every
  kind with no wildcard arm, so a new kind fails to compile until it has words. `ErrorKind::from_io(&io::Error)` is
  the one place OS codes map: ENOSPC and Windows 39 and 112 to DiskFull; EACCES, EPERM and Windows 5 to
  NoPermission; Windows 32 and 33 (sharing and lock violation) to FileInUse.
- **Safe writes** (new `fs.rs`): `write_atomic(path, bytes)` writes `NamedTempFile::new_in` the same folder,
  `sync_all`, renames the old file to `<name>.bak`, then renames the temp into place. `read_with_backup`
  returns the main file, or the `.bak` when the main one is missing or the caller says it didn't parse.
  `rename_retry` and `remove_retry` retry FileInUse and NoPermission 5 times, backing off from 100 ms to 2 s.
  All synchronous; async callers use `spawn_blocking`.
- **Lock** (`lock.rs`, `fs4` 1.1.1): `DataLock::acquire(&paths)` takes a non-blocking exclusive lock on
  `prism-rust.lock` in the data folder, held until dropped; a held lock is AlreadyRunning. Every dev CLI
  command that writes the data folder takes it.
- **Log files** (new `logs.rs`; the module map has none, and the name keeps clear of brief 05's
  `crates/core/src/install/logging.rs`, which is the game's log config): `logs::init(&paths, stderr_level) -> LogGuard`, using
  `tracing-subscriber` without its `env-filter` feature (it pulls in `regex`) and `tracing-appender`'s
  non-blocking daily file `prism-rust.<date>.log` in `logs/`, 7 files kept. The file level comes from
  `PRISM_RUST_LOG` parsed as a `Targets` filter, default `info`. A panic hook logs the panic, then runs the
  default hook. Binaries call it; core never installs a subscriber by itself.
- **Dev CLI:** `clap` derive, `anyhow` at the edge, one Tokio runtime with two worker threads (the app's
  shape). Each command lives in `crates/cli/src/cmd/<name>.rs` with one line in `main.rs`, so later briefs
  add commands without editing each other's files.
- **Words, one copy:** `ErrorKind::sentence(self) -> &'static str` in `crates/core/src/error.rs` gives the
  kind's two sentences as one string, `""` for Unsupported and Invalid; `Error::sentence(&self) -> &str`
  gives their context instead. The dev CLI and the app (brief 09) print `Error::sentence()` and keep no
  copy. The CLI's own warnings live in `crates/cli/src/messages.rs`.

## Files you OWN

- `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `deny.toml`, `clippy.toml`, `.gitignore`, `.cargo/config.toml`
- `crates/core/Cargo.toml`, `crates/core/src/lib.rs`, `crates/core/src/paths.rs`, `crates/core/src/settings.rs`,
  `crates/core/src/error.rs`, `crates/core/src/fs.rs`, `crates/core/src/lock.rs`, `crates/core/src/logs.rs`, their tests
- `crates/cli/Cargo.toml`, `crates/cli/src/main.rs`, `crates/cli/src/messages.rs`, `crates/cli/src/cmd/mod.rs`,
  `crates/cli/src/cmd/paths.rs`
- `crates/app/Cargo.toml`, `crates/app/src/main.rs`, `xtask/Cargo.toml`, `xtask/src/main.rs`
- Root `CLAUDE.md`, its Commands section only
- `corpus/wiki/architecture.md` (the 01 row: add `fs.rs` and `logs.rs`), `corpus/wiki/engineering.md` (only if
  a pinned version had to change, with the reason), `corpus/.planned-roots` (drop `crates`, `xtask` and
  `.cargo` once they exist), `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

`LICENSE`, `README.md`, the other wiki pages, anything outside the repo.

## What to do

1. The workspace files, three crates and xtask per Decisions. Shared dependencies go in
   `[workspace.dependencies]` at engineering.md's versions; add only what this brief uses.
2. `paths.rs`: `DataPaths { root, cache, portable }` with one accessor per row of engineering.md's data
   folder table (`settings_file`, `installations`, `libraries`, `assets`, `versions`, `runtimes`, `servers`,
   `meta`, `cache_files`, `cache_partial`, `logs`, `lock_file`), `DataPaths::resolve(inputs)` (pure),
   `DataPaths::current(flag)`, `ensure()` (creates root, cache and logs) and `warnings()`.
3. `settings.rs`, `error.rs`, `fs.rs`, `lock.rs`, `logs.rs` per Decisions.
4. Dev CLI: global `--data-dir <path>` and `-v` (debug on stderr; default warn). `paths` prints the data
   folder, the cache folder, whether portable mode is on, and each warning. A failed command prints
   `Error::sentence()`, then `Details:` with the error chain, then the log folder, and exits 1.
5. Words. `ErrorKind::sentence()`, what happened then what to do:
   - Offline: "Prism Rust can't reach the internet." "Check your connection, then try again."
   - ServerDown: "A download server isn't answering." "Try again in a few minutes."
   - ClockWrong: "Secure connections fail because this computer's date or time is wrong." "Set the correct
     date and time, then try again."
   - DiskFull: "There isn't enough free disk space." "Free some space, then try again."
   - NoPermission: "Prism Rust isn't allowed to change a file in its folder." "An antivirus or Windows'
     Controlled folder access may be blocking it. Allow Prism Rust, then try again."
   - FileInUse: "Another program is using a file Prism Rust needs." "Close the game, or wait a moment for
     your antivirus, then try again."
   - Corrupted: "A downloaded file arrived damaged." "Try again. If it keeps happening, something on your
     network is changing downloads."
   - GameRunning: "The game is running." "Close the game first."
   - AlreadyRunning: "Prism Rust is already running." "Close the other copy, or use that one."
   - Unsupported and Invalid: `""`; the brief raising one writes its sentence as the context.
   - Cancelled: "Stopped." Other: "Something went wrong." "Copy the details below when you report it."
   - Warnings, in `crates/cli/src/messages.rs`: "The data folder's path is long (N characters). Java and
     some mods fail with long paths; a shorter folder is safer." / "The data folder's path contains '!'. Java can fail to start the game from
     such a folder; pick a folder without '!'." / "settings.toml couldn't be read, so default settings are
     used. The old file was kept as settings.toml.broken." / "settings.toml was saved by a newer Prism Rust;
     changes won't be saved."
6. Tests, no network: path resolution for each system from fake inputs, the flag over `portable.txt` over
   the default, both warnings; settings defaults, unknown keys kept across a save, the clamp, the `.bak`
   fallback, the broken-file rename, a newer `format_version` left alone; `from_io` for each mapped code
   (Unix codes under `cfg(unix)`, Windows codes under `cfg(windows)`, which run on Windows in brief 04);
   `sentence()` is empty for Unsupported and Invalid only, and `Error::sentence()` gives their context;
   `write_atomic` leaves a `.bak` and no temp file; a second `DataLock` on one folder is AlreadyRunning;
   `logs::init` writes a file in a temp logs folder.
7. Root `CLAUDE.md` Commands: `cargo xtask check`, `cargo xtask fast`, `cargo run -p prism-rust-cli -- <command>`,
   `cargo test -p prism-rust-core`, and `cargo test -- --ignored <name>` for live tests.

## Acceptance

- [x] `cargo xtask check` passes from a clean clone; rustup fetches 1.100.1 by itself.
- [x] `cargo xtask fast` fails on an `unwrap()` outside tests and on a badly formatted file: tried once
      each, then removed.
- [x] On this machine, `cargo run -p prism-rust-cli -- paths` prints the XDG data and cache folders and a
      log file appears in the data folder's `logs/`; with a `portable.txt` beside the built exe it prints the
      exe's folder; `--data-dir` wins over both. The three outputs go in the outcome note with the home
      folder replaced by `~`.
- [x] `cargo run -p prism-rust` builds and exits at once.
- [x] `bash corpus/lint.sh` passes, with no warning about `crates`, `xtask` or `.cargo`.

## Outcome (2026-12-22)

Built. `cargo xtask check` passes in the repo and in a clean clone, where rustup fetched 1.100.1 by itself
("the missing active toolchain has been auto-installed"). 31 tests: 26 in core's modules, 1 in
`crates/core/tests/logs.rs`, 4 that run the built dev CLI in `crates/cli/tests/paths.rs`. The two
`cfg(windows)` tests and the Windows code table have never been compiled; brief 04 does that.

`cargo run -p prism-rust-cli -- paths`, in the default folders, with `portable.txt` beside the exe, and with
`--data-dir` while that `portable.txt` was still there:

```text
Data folder:   ~/.local/share/prism-rust
Cache folder:  ~/.cache/prism-rust
Portable mode: off

Data folder:   <repo>/target/debug
Cache folder:  <repo>/target/debug/cache
Portable mode: on

Data folder:   <scratch>/flag-data
Cache folder:  <scratch>/flag-data/cache
Portable mode: off
```

The first run left `logs/prism-rust.2026-12-22.log` in the data folder. `cargo run -p prism-rust` exits 0 at
once. `cargo xtask fast` failed with 101 on an `unwrap()` in `lock.rs` and with 1 on a badly formatted line,
and passed with both gone.

**The public API of core:**

```rust
// error
enum ErrorKind { .. }                       // Copy, Eq, Hash; the brief's 13 kinds
ErrorKind::sentence(self) -> &'static str
ErrorKind::from_io(&io::Error) -> ErrorKind
Error::new(ErrorKind, impl Into<String>) -> Error
Error::io(impl AsRef<Path>, io::Error) -> Error
Error::with_source(self, impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Error
Error::kind(&self) -> ErrorKind
Error::sentence(&self) -> &str
// paths
struct PathInputs { os: &'static str, data_dir, cache_dir, exe_dir: Option<PathBuf>, portable_txt: bool, flag: Option<PathBuf> }
struct DataPaths { root: PathBuf, cache: PathBuf, portable: bool }
DataPaths::resolve(PathInputs) -> Result<DataPaths, Error>
DataPaths::current(flag: Option<PathBuf>) -> Result<DataPaths, Error>
DataPaths::ensure(&self) -> Result<(), Error>
DataPaths::warnings(&self) -> Vec<PathWarning>   // LongPath { chars } | ExclamationMark
settings_file, installations, libraries, assets, versions, runtimes, servers, meta,
cache_files, cache_partial, logs, lock_file: (&self) -> PathBuf
// settings
struct Settings { format_version: u32, concurrent_downloads: u8, extra: toml::Table }
Settings::load(&DataPaths) -> Result<LoadedSettings, Error>
Settings::save(&self, &DataPaths) -> Result<(), Error>
struct LoadedSettings { settings: Settings, warning: Option<SettingsWarning> }  // BrokenFileKept | NewerVersion
// fs, all blocking
write_atomic(&Path, &[u8]) -> Result<(), Error>
read_with_backup(&Path, parse: impl Fn(&[u8]) -> Result<T, E>) -> Result<Stored<T>, Error>
enum Stored<T> { Missing, Main(T), Backup(T), Damaged(Error) }
rename_retry(from: &Path, to: &Path) -> Result<(), Error>
remove_retry(&Path) -> Result<(), Error>          // a file or a whole folder
// lock, logs
DataLock::acquire(&DataPaths) -> Result<DataLock, Error>
logs::init(&DataPaths, stderr_level: tracing::level_filters::LevelFilter) -> LogGuard
```

What the signatures don't say:

- An `Error` displays as its context alone; the cause is in `source()`. anyhow's `{:#}` prints the chain.
- With `--data-dir` or `portable.txt` the cache is the `cache` folder inside, on Linux too: the lock covers one
  data folder, so two of them never share a cache. A relative `--data-dir` is made absolute.
- `write_atomic` needs its folder to exist and writes files only the owner can read (0600). A crash between
  its two renames leaves only the `.bak`, so a file that matters is read with `read_with_backup`.
- "5 times" became five tries in all, as engineering.md and brief 17 say: waits of 0.1, 0.3, 0.8 and 2 s.
  A real permission error therefore takes 3.2 s to come back, on Linux too.
- `remove_retry` on a path that isn't there is an error.
- The download count's clamp is a line in the log, not a player sentence: the brief has no words for it.
- When both settings copies are damaged, the main file goes to `.broken` and the `.bak` stays where it is.
- `logs::init` never fails. With no log file possible it logs to stderr only and says why.
- `accounts.toml` and `cache/images` have no accessor: the brief's list leaves them out.

**A new dev CLI command** is `crates/cli/src/cmd/<name>.rs` with a `pub struct Args` (`clap::Args`; its doc
comment is the help text) and `pub async fn run(Args, &cmd::Context) -> anyhow::Result<()>`, a `pub mod` line in
`crates/cli/src/cmd/mod.rs`, and one line, `Name => module,`, in `commands!` in `main.rs`. `Context { paths }` comes with
logging on and the folders made. `paths` takes the lock only to look at the settings file, and skips that
while another copy holds it, so it works beside a running game.

**Beyond the brief:** `crates/cli/tests/paths.rs`; `[graph] all-features = true` in deny.toml, so the
`dev-offline` feature's crates are checked too; `unused-allowed-license = "allow"`, because the list is longer
than today's tree. The CLI test finds the exe through a path compiled in on Linux, so it can't run on Windows
from a cross-compiled build.

**Traps:** clippy's `allow-unwrap-in-tests` covers `#[test]` functions and `#[cfg(test)]` modules, not a helper
function in `tests/*.rs`: return the error instead. `File` has its own `try_lock` since Rust 1.89 and it wins
over fs4's, so `lock.rs` calls `FileExt::try_lock(&file)`. cargo 1.100 warns about an entry in
`[workspace.dependencies]` that no crate uses.

# Task 10: Installations and Settings

**Depends on:** brief 09, in `done/`.

**Builder:** Opus: it fixes the installation file and the store that every loader, mod, modpack and server brief reads.

**Before you start:** run `brief-board guide`.

## Context

After brief 09 the app plays a version in the game folder brief 07 keeps per version,
`dev-games/<version id>/`.
The player of [overview.md](../../wiki/overview.md) keeps separate installations, each with its own
version, worlds and memory, the way Prism keeps instances and the official launcher keeps
installations. This brief adds them, the Installations screen, and the Settings screen's first real
settings. At the end the player makes "Survival 1.21" and "Old world 1.20.1", plays either from the
Play screen, and their worlds never mix.

The file format and the data folder are fixed in [architecture.md](../../wiki/architecture.md) ("Files
the launcher writes") and [engineering.md](../../wiki/engineering.md) ("Saved state", "Data folder",
the traps on names, file locks and long paths). In Prism, read `launcher/InstanceList.cpp` (scanning
the folder), `launcher/BaseInstance.cpp`, `launcher/minecraft/PackProfile.cpp` (the component list),
`launcher/settings/OverrideSetting.cpp` (an instance value over a global one) and `launcher/SysInfo.cpp`
with `launcher/minecraft/launch/EnsureAvailableMemory.cpp` (default memory, the low-memory warning).
Take the ideas; our file is TOML ([prism-reference.md](../../wiki/prism-reference.md)).

## Decisions

- `installations/<id>/installation.toml` as architecture.md shows it: `format_version = 1`, `name`,
  optional `memory_mb`, ordered `[[components]]` with Prism's uids (only `net.minecraft` until brief
  16). Parsed leniently (`#[serde(default)]`), unknown keys kept in a flattened map and written back.
- The id is 8 lowercase hex characters, the start of a v4 UUID, drawn again on a clash: short paths
  (MAX_PATH) and never the player's title, so `:`, `CON` or trailing dots stay in the file.
- The store scans folders holding `installation.toml` and skips names starting with `.` (brief 19
  stages modpacks there). Writes use brief 01's `write_atomic` (`crates/core/src/fs.rs`), which keeps
  the `.bak` copy; one owner (a `tokio::sync::Mutex` inside `InstallationStore`) serializes them; folder
  work runs in `spawn_blocking`.
- A file that won't parse, with no good `.bak`, lists as damaged: it can be opened or deleted only.
  A `format_version` newer than 1 lists the same way with its own sentence.
- `crates/core/src/installation/resolve.rs` holds `resolve_version(&Installation)`, which turns the
  components into the version JSON to launch. Today it loads the `net.minecraft` version; brief 16
  adds the loader step there. Brief 07's `launch::play` takes its version from `resolve_version`
  instead of a bare id, and `PlayRequest::from_installation` fills the game folder and the memory.
- First start with no installations at all: make "Minecraft <latest release>" once the version list
  loads, and select it. Nothing in `dev-games/` is adopted: only dev builds ever played there, and a
  test world can be copied by hand.
- Running games: a process-wide registry in `crates/core/src/launch/mod.rs`, set at spawn and cleared
  when `RunningGame::wait()` returns, with `launch::is_running(installation_id) -> bool`. One process
  is enough, since the data lock allows one launcher at a time. Delete asks it; later briefs do too.
- Play's picker lists installations (name, then version in a quieter style), sorted by name. The pick
  is saved as `selected_installation` in `settings.toml`; a missing one falls back to the first.
  The version list and "Show snapshots" move into the new-installation form.
- Editing changes the name, the version and the memory; never the id or the folder.
- Memory, in whole GB from 1 GB to the computer's total, stored as MB. An installation says "Use the
  default" (no `memory_mb`) or a size; Settings' default memory says "Automatic" (no
  `default_memory_mb`) or a size. Automatic: a version whose JSON has `default-user-jvm` gets that list
  and no `-Xmx`; any other version gets Prism's rule, 4,096 MB, or total memory / 1.5 under 6 GB. A size
  adds `-Xmx<N>M` after the version's JVM arguments: it overrides the heap flags in `default-user-jvm`
  and the rest of that list stays. This replaces brief 07's `-Xmx2G` default. The 1 GB floor is the
  form's: core and the dev CLI take any size (brief 11 runs a 64 MB heap).
- Total memory comes from `sysinfo` 0.40.5 (MIT, needs Rust 1.95), default features off, `system`
  only, read once in `spawn_blocking`: core forbids the unsafe code a Windows call needs.
- Concurrent downloads: brief 01's `concurrent_downloads` (1 to 16, default 6), which brief 02's
  engine reads. The 6 is Prism's and was never measured here; Horizon's launcher uses 16
  ([horizon-2026-12.md](../../wiki/horizon-2026-12.md)). Measure once, with a release build of the dev
  CLI: `--data-dir <empty scratch folder> install 26.4.1` with 6 and with 16 in that folder's
  `settings.toml`, two runs each, alternating, one at a time (about 2.5 GB in all). The default becomes
  16 if the slower run with 16 beats the faster run with 6 by more than 15%; otherwise 6 stays. Measure
  only while the 1-minute load is under a quarter of the cores; if it never is, keep 6 and say so.
- One bad setting doesn't reset the others. `settings.toml` is read as a `toml::Table`, then each known
  key alone: a value of the wrong type takes that key's default, a log warning names the key, and it
  doesn't go into `extra`. A file that isn't TOML, or whose `format_version` isn't a number, still goes
  the `.bak`, then `settings.toml.broken` way. A newer version's file keeps every value that still
  reads. `memory_mb` in `installation.toml` is read the same way; a bad `name` or `[[components]]` means
  a damaged installation.
- The dev CLI gets `installation list`, `installation create <name> --version <v> [--memory <MB>]`,
  `installation delete <id>` and `launch --installation <id>`. The app's `--autoplay` now takes an
  installation's name or id.
- "Open the game folder" and "Open the data folder" use the `open` crate; a missing game folder is
  created first.

## Files you OWN

- `crates/core/src/installation/` (`mod.rs`, `model.rs`, `store.rs`, `resolve.rs`, `memory.rs`), its
  tests and `crates/core/tests/fixtures/installations/`
- `crates/core/src/settings.rs`: `default_memory_mb`, `selected_installation`, reading each key alone,
  and the default of `concurrent_downloads`
- `crates/core/src/launch/mod.rs` (`PlayRequest::from_installation`, the version from
  `resolve_version`, the running-game registry and `is_running`) and the memory arguments in
  `crates/core/src/launch/args.rs`
- `crates/cli/src/`: the commands above
- `crates/app/src/screens/play.rs` (the picker), `crates/app/src/screens/installations.rs`,
  `crates/app/src/screens/settings.rs`, `crates/app/src/main.rs` (`--autoplay`), this brief's
  sentences in `crates/app/src/messages.rs`, the toolkit glue for these screens
- Root `Cargo.toml`, `crates/core/Cargo.toml`, `Cargo.lock`: `sysinfo` and the `uuid` `v4` feature;
  `deny.toml`: allowlist entries `sysinfo`'s tree needs, each named in the outcome note
- `corpus/wiki/architecture.md` (the installation module), `corpus/wiki/engineering.md` (the `sysinfo`
  row), `corpus/wiki/launching.md` (the memory rule replaces its `-Xmx2G` suggestion),
  `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

Core modules other than the ones above (`crates/core/src/meta/`, `crates/core/src/install/`,
`crates/core/src/java/`, `crates/core/src/net/`), `crates/app/src/screens/` files not named above,
`xtask/`, `LICENSE`, `README.md`.

## What to do

1. Model and store, with `InstallationStore::{list, get, create, update, delete, game_folder}` and the
   damaged state. Delete refuses while `launch::is_running` says that installation's game runs
   (`GameRunning`) and retries a locked file 5 times from 100 ms to 2 s, then fails with `FileInUse`.
2. `resolve.rs`, `memory.rs` (`total_memory_mb()`, `automatic_memory_mb(total)`), the launch job on
   an installation, the memory arguments.
3. The running-game registry, the first-start installation, the CLI commands.
4. Installations screen: a "New installation" button and one row per installation (name, version,
   memory) with Play, Edit, Open folder and Delete. The form: name (defaults to the version id),
   version (the picker and "Show snapshots" from brief 09), memory. Save writes the file; nothing
   downloads until Play.
5. Settings screen, above About: default memory, concurrent downloads, "Open the data folder". Each
   change saves at once.
6. Sentences in `messages.rs`:
   - Empty name: "Give the installation a name."
   - Delete: "Delete <name>? Its worlds, mods and settings are deleted with it. This can't be undone."
     Buttons "Delete" and "Keep".
   - A version older than the current one: "Worlds opened in a newer version may not load in an older
     one. Back up your worlds first."
   - A size leaving under 2 GB to the computer: "This leaves little memory for the rest of the
     computer. The game may stutter, or the system may stop it."
   - Damaged: "This installation's settings file is damaged." / Newer format: "A newer version of Prism
     Rust made this installation." Both: "Open its folder or delete it."
   - No installations and no version list: "No installations yet." with "New installation".
7. Tests: the file round trip with unknown keys kept; a title with `:` and `CON` written and read
   back while the folder stays the id; the scan skipping dot folders and folders without a file; the
   id clash retry (inject the id source); `.bak` loaded when the main file is cut short; damaged and
   newer-format entries; the first-start installation; `is_running` true from spawn until `wait()`
   returns, with delete refused meanwhile (a script standing in for java, as in brief 07's tests);
   Automatic memory at 4 GB, 6 GB and 16 GB of total memory and for a version with `default-user-jvm`;
   `insta` snapshots of the JVM arguments for "Use the default" and a set size; a setting of the wrong
   type beside good ones (the good ones load, a save writes the default in its place and keeps unknown
   keys); a `memory_mb` that is text. The test that keeps a broken file uses `concurrent_downloads =
   "many"`, which now loads: give it a file that isn't TOML.
8. Update the wiki pages you own.

## Acceptance

- [ ] `cargo xtask check` passes, and the tests above.
- [ ] Linux, WSLg: the dev CLI makes two installations (the latest release, and 1.20.1 with
      `--memory 3072`) and launches both; each `installations/<id>/minecraft/logs/latest.log` reaches
      the title screen by brief 07's check, and the game folders are separate.
- [ ] Windows, through `cargo xtask win`: first `cargo xtask win installation create "Old world" --version
      1.20.1 --memory 3072` (the Linux installations live in another data folder), then the dev build
      with `--autoplay "Old world"` starts it, and the game's command line read with
      `Get-CimInstance Win32_Process` holds `-Xmx3072M`.
- [ ] The outcome note gives the four download times and the load they ran under, or says why there are none.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

- Before the run: the controller tells the owner that the Windows check opens Minecraft, with sound, on
  their desktop.
- In a dev build on the Windows PC: make an installation, rename it, change its memory, play it,
  delete another, and change the default memory. Say what felt wrong.

## Outcome (2026-12-27)

**Installations are built, and no game has been started from one yet.** A player makes, edits, plays, opens and deletes
installations, each a folder of its own with its version, worlds and memory; the first start makes "Minecraft <latest
release>"; Settings has the default memory, the number of downloads and the data folder. The owner dropped the measuring on
2026-12-27: "just skip the measuring, assume that it's decent and that we should optimize as much as we can". This brief's
order took that to cover every run that opens a window or starts the game. The screens were drawn into memory by Slint's CPU
renderer and looked at there, at 1280 x 720 and at 960 x 600, in both builds.

| Acceptance | |
|---|---|
| `cargo xtask check` passes, and the brief's tests | yes |
| Linux, WSLg: the dev CLI makes two installations and launches both | the dev CLI made "Survival" (26.4.1) and "Old world" (1.20.1, 3072 MB) in a scratch data folder, each in its own folder. The launches: **not run.** In a test, a script in Java's place starts from an installation, in its own game folder, with the settings' memory |
| Windows: `installation create "Old world" --version 1.20.1 --memory 3072`, then `--autoplay "Old world"` and `-Xmx3072M` on its command line | the first command ran through `cargo xtask win` and made it. The launch: **not run.** `insta` snapshots hold the command lines with a set size, `-Xmx3072M` after the version's Java arguments |
| The four download times and the load they ran under | **not run,** so 6 stays the default, as the brief says for that case |
| The corpus lint passes | yes |

**Also not run:** a real file manager opened by "Open folder" or "Open the data folder"; the tests read what a click asks for.

**`sysinfo` needed nothing in `deny.toml`:** it brings `ntapi`, `winapi` with its two import libraries, and `objc2-io-kit`,
all MIT, Apache-2.0 or Zlib.

**Decided here, where the brief was silent:**

- A new installation becomes the picked one on Play.
- The id has to be the name of a folder in `installations/`, so an id typed into the dev CLI can't lead elsewhere.
- Delete takes `installation.toml` last. One that failed halfway is still listed and can be deleted again.
- An installation with a component this build doesn't know is refused at the start instead of opened as vanilla.
- A file the system doesn't let us read is listed with that reason, not as damaged: an antivirus scan would pass for damage.
- Play works from what is on disk and doesn't wait for Mojang's list, so installed versions start offline from the app too.
- While a game is being started, installations can't be changed or deleted.
- `last_version` in an old `settings.toml` isn't used any more. It stays in the file, as any key the launcher doesn't know.

**Files beside the brief's list:** `crates/core/src/launch/process.rs`, where `RunningGame` lives: the mark behind
`is_running` is dropped there, before `wait()` returns. `docs/getting-started.md` names the new command.

**Tests changed on purpose:** the command-line snapshots, for the memory rule (`-Xmx4096M` after the Java arguments where
`-Xmx2G` stood in front), and the Play screen's tests, whose picker now lists installations. The version picker's tests moved
to the form.

**Owner step:** open `prism-rust.exe` in the Windows dev folder (`%LOCALAPPDATA%\PrismRustDev`); "Old world" is there already.
Make an installation, rename it, change its memory, play it, delete another, change the default memory, and say what felt
wrong.

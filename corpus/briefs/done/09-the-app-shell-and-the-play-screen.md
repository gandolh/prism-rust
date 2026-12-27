# Task 09: The app shell and the Play screen

**Depends on:** briefs 07 and 08, both in `done/`.

**Builder:** Opus: the first window, its async glue and the teardown during play set the shape every later screen follows.

**Before you start:** run `brief-board guide`.

## Context

After brief 07, core's `launch::play` job downloads and starts any vanilla version from 1.13 on, and
the dev CLI is a thin caller of it. Brief 08 picked the toolkit, recorded its numbers in
[decisions.md](../../wiki/decisions.md), and left its winning sketch in `spikes/<winner>/` with the
hero image and font in `spikes/assets/`. This brief turns that sketch into the app: a sidebar, a Play
screen that drives `launch::play`, plain words when something fails, and no window while the game
runs. At the end the owner opens a dev build on the Windows PC, picks a version, presses Play and plays.

Read [overview.md](../../wiki/overview.md) (the screens), [architecture.md](../../wiki/architecture.md)
(the app crate, jobs), [engineering.md](../../wiki/engineering.md) ("Keeping the UI thread free",
"Errors a player can act on") and [ui-toolkit.md](../../wiki/ui-toolkit.md). In Prism, read
`launcher/LaunchController.cpp` (the checks before a launch and what the player is told at each
failure) and `launcher/minecraft/launch/LauncherPartLaunch.cpp` (the hand-off to the game process and
the exit result). Take the order and the failure points, not the Qt structure.

## Decisions

- Screens are behaviour first. Their state and actions are plain Rust in `crates/app/src/screens/`,
  testable without a window; drawing lives in the toolkit glue brief 08 picked.
- One Tokio runtime, `Builder::new_multi_thread().worker_threads(2).enable_all()`, built in `main`
  before the toolkit's event loop. The UI reads a job's `progress` watch at most 15 times a second.
  The Play screen's job reader also drains `events` (brief 02's rule): warnings and log lines go to the
  launcher log, `Failed` opens the error view.
- Play calls `launch::play` with the game folder brief 07's dev CLI uses by default,
  `dev-games/<version id>/` in the data folder, so the app and the CLI share worlds. Brief 10 replaces
  it with installations.
- The picker lists the manifest entries whose `support()` is `VersionSupport::Playable` (brief 03;
  brief 12 widens it and the picker follows). Releases by default; a "Show snapshots" switch adds
  snapshots. The latest release is preselected unless `settings.toml` holds `last_version`, saved when
  Play starts.
- The window is torn down (dropped, not hidden) once `RunningGame` arrives; the runtime and the event
  loop stay. When `wait()` returns, a new window opens on the Play screen with a status line.
- The `dev-offline` feature (app crate only) adds a "Player name" field to the Play screen, filled from
  `offline_name` in `settings.toml` (default `Player`), checked with brief 07's rule in
  `crates/core/src/launch/offline.rs`, and saved when Play starts. Without the feature Play starts
  nothing and shows the sign-in sentence below. The account chip shows the name and "Offline" in a dev
  build, "Not signed in" otherwise. Brief 35 replaces all three.
- Test hook, `dev-offline` builds only: `--autoplay <version>` selects that version and runs the Play
  action once the list loads, the button's own code path, so a builder can prove a launch from the
  window without clicking. Every build takes `--renderer gpu|software`, as the spike did, and
  `--version`, which prints `Prism Rust <version>` (plus ` (dev build)` with `dev-offline`) on stdout and
  exits 0 without opening a window (on Windows a script reads it through a pipe or a redirect).
- Words: an error shows core's `Error::sentence()` (brief 01; the app keeps no copy) and a "Details"
  toggle with the chain and the launcher log's path as selectable text. Brief 07's exit words and the
  app's own sentences live in `crates/app/src/messages.rs`.
- About is a section at the foot of the Settings screen, not a seventh sidebar item.
- Links open in the system browser with the `open` crate 5.4.5 (MIT), which later briefs also use for
  folders and files; its row goes in engineering.md.
- A panic hook writes `logs/panic-<time>.txt` in the data folder; with `panic = "unwind"` a panicking
  job fails and the window stays up.
- Two changes in `xtask/`, no others: `cargo xtask win` (brief 04) builds both exes but takes no cargo
  features, so add a `--features <list>` pass-through for the app if it isn't there; and `check` in
  `xtask/src/main.rs` runs clippy and the tests a second time with `-p prism-rust --features
  dev-offline`, so every later gate compiles and lints the code `cargo xtask dist` leaves out.
- The hero and Noto Sans move from `spikes/assets/` to `crates/app/assets/`, with the font's license;
  `spikes/` is deleted at the end. The Windows application manifest and icon are brief 30's.

## Files you OWN

- `crates/app/`: `Cargo.toml` (the `dev-offline` feature), `crates/app/src/main.rs`,
  `crates/app/src/messages.rs`, `crates/app/src/screens/` (`play.rs`, `installations.rs`, `mods.rs`,
  `servers.rs`, `accounts.rs`, `settings.rs`, `about.rs`), the toolkit glue, `crates/app/assets/`
- `crates/core/src/settings.rs`: the `last_version` and `offline_name` fields only
- `xtask/src/win.rs`: the `--features` pass-through, if needed; `xtask/src/main.rs`: the second `check` pass
- Root `Cargo.toml` and `Cargo.lock`: the toolkit and `open`; `deny.toml`: license allowlist entries
  the toolkit's tree needs, each GPL-3.0-compatible and named in the outcome note
- `spikes/` (deleted at the end)
- `corpus/wiki/architecture.md` (the app section), `corpus/wiki/engineering.md` (the `open` row),
  `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

Core modules beyond calling them (`crates/core/src/launch/`, `crates/core/src/meta/`,
`crates/core/src/install/`, `crates/core/src/java/`, `crates/core/src/net/`), `crates/cli/`,
`rust-toolchain.toml`, `LICENSE`, `README.md`.

## What to do

1. Port the winning sketch into `crates/app/`, keeping its renderer setup and first-frame handling.
   Window 1280 x 720, minimum 960 x 600, dark, as in the spike.
2. `main.rs`: `#![windows_subsystem = "windows"]`; `--version` answered first, then brief 01's logging,
   the data lock, the panic hook, the runtime, the other arguments, then the toolkit's loop.
3. Sidebar, 220 px: the name, Play, Installations, Mods, Servers, Accounts, Settings, the account chip.
   Screens not built yet say what comes: Installations "Installations come next: each with its own
   version, worlds and memory." Mods "Adding mods comes in a later version." Servers "Running a server
   for your friends comes in a later version." Accounts "Signing in with Microsoft comes in a later
   version." Settings "More settings come next.", then About.
4. Play screen: the hero; a bottom bar with the picker and "Show snapshots", the name field (dev
   builds), a 240 x 56 Play button, and while a job runs a progress bar, a status line ("Downloading
   the game: 1,234 / 3,912 files") and Cancel.
   - The list loads on a worker: "Loading versions..." then the picker. Failure: "Couldn't load the
     list of versions." plus the error's sentences and a Retry button.
   - Play is disabled while a job runs. Stage words come from core's progress snapshot, one exhaustive
     `match`: `Preparing` "Getting ready", `Verifying` "Checking files", `Downloading` "Downloading",
     `DownloadingGame` "Downloading the game", `DownloadingJava` "Downloading Java",
     `InstallingLoader(name)` "Installing <name>", `Starting` "Starting the game".
   - Cancel fires the token; core leaves no partial file; the status line says "Stopped."
   - The game started: log its process id, tear the window down. It exited: open the window with brief
     07's exit words. Brief 11 adds crash reasons.
5. App-only sentences in `messages.rs`:
   - Sign-in, without `dev-offline`: "You need to sign in with a Microsoft account to play." / "This
     build can't sign in yet."
   - A second copy (`AlreadyRunning`): brief 01's two sentences in a small window, then "While the
     game runs, Prism Rust waits out of sight and comes back when you close the game."; then it exits.
   - Panic: "Prism Rust hit a bug and stopped that task." / "A report was saved in the logs folder."
6. About: "Prism Rust" and the version (plus "dev build" with `dev-offline`); "Free software under the
   GNU General Public License, version 3 only. It comes with no warranty." with a link to the GPL text;
   "Prism Launcher is the reference for Prism Rust's ideas." with a link to Prism's site; then the
   README's non-affiliation paragraph and its "Not an official Minecraft product" paragraph, quoted as
   they stand when this brief starts.
7. Tests: the Play state machine without a window (idle, loading, ready, working, stopped, game
   running, exited, error) driven by fake progress and exit events; 200 progress updates a second give
   at most 15 redraws a second (Tokio's paused clock); `--autoplay` parsed only with `dev-offline`;
   `--version`'s line with and without it. If the toolkit's testing backend runs headless, one smoke
   test that the six sidebar items and Play exist.
8. Move the assets, delete `spikes/`, then update architecture.md's app section (name the glue files),
   engineering.md, status.md and log.md.

## Acceptance

- [ ] `cargo xtask check` passes.
- [ ] Its output shows the second clippy and test pass with `-p prism-rust --features dev-offline`.
- [ ] Linux, WSLg: `cargo run -p prism-rust --features dev-offline -- --autoplay <current release>`
      reaches the title screen by brief 07's check on that version's game folder, and the app's log
      shows the window torn down at spawn. Stop the game with `kill -TERM <pid>`: the log shows the
      window back with the exit words.
- [ ] Windows: the same with the dev build from `cargo xtask win --build-only --features dev-offline`,
      started from the Windows dev folder through `powershell.exe`, stopped with `taskkill /PID <pid>`.
- [ ] Measured on Windows: the app's Private Bytes 30 s after the Play screen's first frame, and while
      the game runs with the window gone. Both numbers in the outcome note.
- [ ] Without `dev-offline`, `--autoplay` is refused as unknown and Play shows the sign-in sentence.
- [ ] `spikes/` is gone; `bash corpus/lint.sh` passes.

## Owner steps

- Before the run: the controller tells the owner that the Windows check opens Minecraft, with sound, on
  their desktop.
- Open the dev build in the Windows dev folder, play once, and say how the window looks and feels.

## Outcome (2026-12-27)

**The app is built and no window of it has been opened yet.** `crates/app` is the Slint window with the sidebar, the Play
screen, the pages that say what comes, and About. The owner dropped the measuring on 2026-12-27: "just skip the measuring,
assume that it's decent and that we should optimize as much as we can". This brief's order took that to cover every run that
opens a window or starts the game. So the screens were drawn into memory by Slint's CPU renderer and looked at there, at
1280 x 720 and the Play screen at 960 x 600 too, as a development build and without `dev-offline`. The app's files, and how to
look at a screen this way, are in [architecture.md](../../wiki/architecture.md), "The app".

| Acceptance | |
|---|---|
| `cargo xtask check` passes | yes, every step of it, on the tree with the copied Slint crate |
| Its output shows the second clippy and test pass | yes: `cargo clippy -p prism-rust --features dev-offline --all-targets -- -D warnings`, then `cargo test -p prism-rust --features dev-offline` |
| Linux, WSLg: `--autoplay` to the title screen, the window gone at spawn and back after `kill -TERM` | **not run.** In tests, in memory: `--autoplay` presses Play once the list is there; the window is dropped when the game has started; a new one opens with the exit words, code 143 for that signal |
| Windows: the same with the dev build | **not run.** `cargo xtask win --build-only --features dev-offline` built it into the Windows dev folder; it wasn't started |
| Private Bytes 30 s after the first frame, and while the game runs | **not run,** no number was taken |
| Without `dev-offline`, `--autoplay` is refused as unknown and Play shows the sign-in sentence | yes: the built program ends with code 2 and `unknown argument: --autoplay` in its log; the sentence is drawn |
| `spikes/` is gone; the corpus lint passes | yes |

**Also not run:** the GPU renderer, any real event loop of the system, a click on a real link, and the program on Windows. The
event loop, the workers and the closing window were run together with Slint's test backend. No release build was made.

**When no GL context can be made,** the app starts itself once more with `--renderer software` and says so in its log. One
process can't switch, by the source of `i-slint-backend-winit` 1.19.1: `create_renderer` (`lib.rs`) takes its renderer from
`SharedBackendData::renderer_name`, fixed when the backend is made; `GlutinFemtoVGRenderer::new_suspended`
(`renderer/femtovg.rs`) succeeds without a context, which `resume` makes later, inside the event loop;
`create_inactive_windows` then ends the loop with that error; and winit refuses a second event loop in a process. Only
Windows' own check for OpenGL 2.0 comes early enough for Slint to take its CPU renderer by itself. A second start never starts
a third, and it plays an `--autoplay` version only if the first one hadn't. No real GL failure was provoked.

**Colour:** white on the sketch's green was 4.04 to 1. The app's `#23794a` gives 5.38, and the lighter `#288654` under the
mouse 4.54.

**What the optimizations cost,** none of them measured:

- Slint with five features, no Skia and no Qt style: nothing in code, and none of Skia's C++ to compile. The lockfile grows from 270
  packages to 629, most of them for other systems.
- The picture decoded on a worker: about 20 lines, and `image` named directly (Slint has it already).
- The version picker of our own: 180 lines of `.slint`. The standard ComboBox makes every row; with snapshots Mojang's list has
  more than 500, and ours makes 8.
- No polling: none. One channel takes the place of the sketch's timer.
- The release profile as it was: fat LTO and one codegen unit make a release build the slowest of all; none was made here.

**Licenses:** `deny.toml` allows one more, BSL-1.0, for `clipboard-win` and `error-code`. It is permissive and goes with
GPL-3.0-only. No advisory is ignored.

**One Slint crate is our copy.** The gate refused `zbus` 5.19.0 (RUSTSEC-2026-0724, published the day before), which
Slint's window backend needs on Linux. `vendor/i-slint-backend-winit/` is that crate, 1.19.1, without it: two edits, 43 files,
494 KB, and 30 packages fewer in the lockfile. Its `VENDORED.md` says what the app loses on Linux and when the copy goes;
[decisions.md](../../wiki/decisions.md) says what was rejected. `exclude = ["vendor"]` in the root `Cargo.toml` keeps
rustfmt, clippy and `cargo test --workspace` out of it; `cargo deny` reads its license and its dependencies as any other's.

**Different from the brief:**

- The status line, the progress bar and Cancel are in a strip over the picture's foot, not in the bottom bar: at 960 px wide
  the bar has 692 px, and the picker, the name field and Play fill it. "Show snapshots" is under the picker.
- Closing the window while a job runs cancels the job, takes the window away and quits when the job has ended. The brief
  didn't say.
- A start that fails for another reason than a second copy (no permission, a full disk) gets the same small window, with
  core's sentence.
- `offline_name` is written to `settings.toml` only once it differs from `Player`, so a player's build never writes it.

**Tests:** 250 in the workspace, and the app's 44 again as a development build. Twenty rules were broken on purpose, one at a
time, and each break failed a test.

**Owner step:** open `prism-rust.exe` in the Windows dev folder (`%LOCALAPPDATA%\PrismRustDev`), press Play, play for a few
minutes, close the game, and say how the window looks and feels. If something goes wrong, the log is in `logs` in that folder.

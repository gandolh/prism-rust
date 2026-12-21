# Task 11: When the game crashes

**Depends on:** brief 09, in `done/`.

**Builder:** Sonnet: one core module that reads files after the game exits, and one panel on a screen brief 09 built.

**Before you start:** run `brief-board guide`.

## Context

After brief 09 the window comes back when the game exits and says only brief 07's "The game stopped
with an error (exit code N). Its output is in <path>." A casual player needs to know why and what to do. This brief reads what the game left
behind, picks one plain reason, and offers the two files worth opening. There is no live log while
the game runs: the window is gone then, on purpose ([overview.md](../../wiki/overview.md)).

What a crash looks like and where its files land: [launching.md](../../wiki/launching.md) ("Logs and
crash detection"); the game's output is brief 07's `logs/launcher-output.log` in the game folder,
plain lines, capped at 10 MiB. In Prism, read `launcher/minecraft/launch/LauncherPartLaunch.cpp` (lines 172 to 190:
a non-zero exit is a crash), `launcher/LoggedProcess.cpp`, `launcher/logs/LogParser.cpp` (the
`log4j:Event` elements) and `launcher/minecraft/MinecraftInstance.cpp` line 1088 (the folders Prism
searches). Prism stops at "Game crashed."; we go one step further with the reasons below.

## Decisions

- `crates/core/src/launch/crash.rs`: `diagnose(game_folder, started_at, exit, output_file) -> Verdict`,
  a plain function run in `spawn_blocking` after the game exits. `Verdict` holds the reason, the crash
  file to open (a crash report or an `hs_err` file, if any), the output file and the exit code or
  signal. Core's launch job ends with it, and the dev CLI prints it.
- New files: the newest `crash-reports/crash-*.txt` and the newest `hs_err_pid*.log` in the game
  folder modified no earlier than 2 s before the launch started (file times can lag).
- The rules, first match wins:
  1. Exit code 0, no signal, no new crash report: `Normal`. No panel.
  2. `java.lang.OutOfMemoryError` in the output, the crash report or the `hs_err` file, or an `hs_err`
     file opening with "There is insufficient memory for the Java Runtime Environment": `OutOfMemory`.
  3. "Could not reserve enough space for" or "Invalid maximum heap size" in the output: `MemoryTooLarge`.
  4. Killed by signal 9 on Linux or macOS (most often the system's out-of-memory killer): `StoppedBySystem`.
  5. A new `hs_err` file: `JavaCrashed`, with `graphics_driver` set when its "Problematic frame" line
     names a driver module (`atio6axx`, `atig6`, `amdxc`, `nvoglv`, `libnvidia`, a name with `ig` and
     `icd`, `radeonsi`, `iris`).
  6. A crash report with a `Suspected Mod` or `Suspected Mods:` line, Forge's and NeoForge's way of
     naming the culprit: `ModCrashed` with the names on it. The exact wording is unverified: check it
     in NeoForge's source on GitHub and record what you found in launching.md.
  7. Anything else: `GameCrashed`, with `has_mods` set when the game folder's `mods/` holds a `.jar`.
- Fixtures are short, hand-written files in the shapes above (a vanilla crash report, one naming a
  suspected mod, two `hs_err` files, two output files), each opening with a comment that says so.
- Files open in the system's own viewer through the `open` crate brief 09 added.
- The real crash is a tiny heap on 1.20.1 (no `default-user-jvm`): brief 07's `launch 1.20.1 --offline
  Steve --memory 64`. If 64 MiB doesn't end in an `OutOfMemoryError`, go lower and say how low. In the
  app: an installation made with `installation create --memory 64` once brief 10 is done, or else a
  dev-only `--memory <MiB>` argument beside `--autoplay`, added here.

## Files you OWN

- `crates/core/src/launch/crash.rs` (new), its tests and `crates/core/tests/fixtures/crash/`
- `crates/core/src/launch/mod.rs`: `RunningGame::wait()` returning the `Verdict` beside `GameExit`
- `crates/cli/src/`: printing the verdict in place of brief 07's error exit words
- `crates/app/src/screens/play.rs` (the panel shown after the game exits), this brief's sentences in
  `crates/app/src/messages.rs`, the toolkit glue for the panel, `crates/app/src/main.rs` only for
  `--memory`
- `corpus/wiki/launching.md` ("Logs and crash detection": the wording found, the exit codes seen),
  `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

Other core modules, other screens, `xtask/`, `deny.toml`, `LICENSE`, `README.md`.

## What to do

1. `crash.rs` with the rules, reading at most the last 2 MiB of each file.
2. `wait()` and the dev CLI line: "The game stopped: The game ran out of memory. Crash report:
   <path>. Output: <path>." A normal close keeps brief 07's "The game closed normally." 
3. The panel on the Play screen, shown when the window comes back after anything but `Normal`: a
   heading, one sentence on what to do, and the buttons "Open crash report" (only when a crash file
   exists) and "Open game output". "Dismiss" hides it; the next Play hides it too.
4. Sentences in `messages.rs`, heading then what to do:
   - `OutOfMemory`: "The game ran out of memory." / "Give this installation more memory in
     Installations, or remove some mods." (Before brief 10: "Give the game more memory.")
   - `MemoryTooLarge`: "The computer couldn't give the game the memory it asked for." / "Lower this
     installation's memory and try again."
   - `StoppedBySystem`: "The system stopped the game, most often because the computer ran out of
     memory." / "Close other programs, or lower this installation's memory."
   - `ModCrashed`: "A mod crashed the game: <names>." / "Remove or update it, then try again."
   - `JavaCrashed` with `graphics_driver`: "Java crashed inside the graphics driver." / "Update your
     graphics driver, then try again."
   - `JavaCrashed`: "Java itself crashed." / "Try again. If it keeps happening, open the crash report."
   - `GameCrashed` with `has_mods`: "The game crashed." / "A mod may be the cause: remove the last one
     you added and try again."
   - `GameCrashed`: "The game crashed." / "Open the crash report to see why, then try again."
   - A file that won't open: "Couldn't open the file. It is here:" and the path as selectable text.
5. Tests: each rule on the fixtures, rule order (an `OutOfMemoryError` inside a report that also names
   a suspected mod gives `OutOfMemory`), a report older than the launch ignored, exit 0 with a new
   report counted as a crash, and every `Verdict` having words in `messages.rs` (an exhaustive
   `match`).

## Acceptance

- [ ] `cargo xtask check` passes, and the tests above.
- [ ] Linux, WSLg: the tiny-heap launch of 1.20.1 ends in `OutOfMemory`, printed by the dev CLI with
      the paths it found. The outcome note quotes the exit code and the line that matched, with the
      home folder in any path written as `~` and the Windows profile folder as `%LOCALAPPDATA%`.
- [ ] Windows, through `cargo xtask win`: the same launch through the dev build's `--autoplay`; the
      app's log names the verdict it showed. A normal launch, closed at the title screen with
      `taskkill /PID <pid>` without `/F` (it closes the game's window, as brief 07's `--stop-after`
      does), logs `Normal` and shows no panel.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

- Before the run: the controller tells the owner that the Windows check opens Minecraft, with sound, on
  their desktop.
- On the Windows PC, start the tiny-heap installation from a dev build, read the panel, press both buttons,
  and say whether the words help.

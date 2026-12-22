# Task 07: Launch vanilla from the dev CLI

**Depends on:** briefs 04, 05 and 06, all in `done/`.

**Builder:** Opus: arguments, processes and two operating systems meet here, and a mistake shows as a game that never opens.

**Before you start:** run `brief-board guide`.

## Context

After briefs 05 and 06 the game files and Java are on disk, and brief 04 can build and run the dev CLI on
Windows. This brief builds the command line from the version's modern `arguments` and the classpath, adds
the offline profile for development, starts the game with a clean environment and keeps its output. At the
end the owner types one command, on Linux or on Windows, and Minecraft opens to its title screen:
milestone 1 is done. Brief 09's Play button calls the same core function.

Read [launching.md](../../wiki/launching.md) (Arguments, Classpath and spawning, Logs and crash detection,
Offline development profile, Traps), [java-runtime.md](../../wiki/java-runtime.md) (the runtime's
architecture, `javaw.exe`), [engineering.md](../../wiki/engineering.md) (the traps on console windows, pipes,
zombies, the inherited environment, the token in logs, offline UUIDs and command-line length) and
[decisions.md](../../wiki/decisions.md) (offline profiles in development builds only).

Prism, for concepts only: `launcher/minecraft/launch/LauncherPartLaunch.cpp` (spawn; a non-zero exit is
"Game crashed", lines 172 to 190), `launcher/minecraft/MinecraftInstance.cpp` (`getClassPath` near line
484, `createLaunchEnvironment` near 683, `processMinecraftArgs` near 760), `launcher/java/JavaUtils.cpp`
(`CleanEnviroment`, line 78), `launcher/LoggedProcess.cpp` (reading both pipes),
`launcher/logs/LogParser.cpp` (the `log4j:Event` XML), `launcher/minecraft/auth/MinecraftAccount.cpp` (the
offline UUID, line 284).

## Decisions

- **One core job** (`crates/core/src/launch/mod.rs`): `launch::play(PlayRequest { version_id, game_dir, profile,
  memory_mb: Option<u32> }, paths, client, handle) -> JobHandle<RunningGame>`. Inside: load the version
  (03), `java::ensure` (06), `install::install` (05) with a `RuleContext` whose platform is the runtime's
  `runtime_platform` and `os_version()`, build the command, prepare natives, spawn (`Stage::Starting`).
  `RunningGame { pid, output_path, wait() -> GameExit }`. The dev CLI is a thin caller, so the app can't drift.
  `profile` is a `LaunchProfile` enum with one variant, `Offline { name }`; brief 14 adds the account one.
- **Modern `arguments` only**; a version with only `minecraftArguments` is refused as in brief 05 (brief 12
  adds the legacy format).
- **Arguments** (`crates/core/src/launch/args.rs`): evaluate rules with every feature false. Each array element (or
  each entry of a ruled `value` list) is exactly one argument, never split on whitespace: 1.16.5's Windows
  rule gives `-Dos.name=Windows 10` as one argument. Substitute inside each element; never build a shell
  string (legacy `minecraftArguments` is the only format split on spaces, brief 12). Placeholders from launching.md's table;
  `--clientId` and `--xuid` are dropped with their values; an unknown placeholder becomes empty with a
  warning. `launcher_name` is `PrismRust`, `launcher_version` the build version.
- **Order:** java, the memory options, the evaluated JVM arguments, the log config argument (05), `mainClass`,
  the game arguments. Memory: `--memory <MiB>` gives `-Xmx<MiB>M`; without it, the version's
  `default-user-jvm` evaluated with the same rules (26.1 and newer), else `-Xmx2G` (launching.md). Brief 10's
  settings replace this default.
- `LaunchCommand { program, args, cwd, env_remove }` with `redacted()`, which replaces the value after
  `--accessToken` with `<token>`; only the redacted form is ever logged.
- **Classpath** (`crates/core/src/launch/classpath.rs`): brief 05's `classpath` list, then the client jar last, joined with the
  `Platform` value's separator (`;` on Windows, `:` elsewhere). An entry holding the separator is refused
  (Invalid: "A file path contains '<sep>', which Java can't use."). Paths given to Java go through `dunce`. On
  Windows a command line over 32,000 characters is refused (Invalid: "This installation's command line is too
  long for Windows."); `@argfile` comes with the loader brief that needs it.
- **Offline profile** (`crates/core/src/launch/offline.rs`): a name has 3 to 16 of `A-Z`, `a-z`, `0-9` and `_` (Invalid: "A player
  name has 3 to 16 letters, digits or underscores."); `launch::offline::offline_uuid(name) -> Uuid` is the MD5
  of `OfflinePlayer:<name>` (`md-5`) through `uuid::Builder::from_md5_bytes`, never `Uuid::new_v3`. It fills `auth_player_name`, `auth_uuid`
  (32 hex digits), `auth_access_token` `0`, `auth_session` `-`, `user_type` `offline`, `user_properties` `{}`.
- **Game folder:** no installations exist until brief 10, so the dev CLI uses `dev-games/<version id>/` in the
  data folder (one per version: a world opened by a newer version can't go back), `--game-dir` overriding.
  Natives go in `natives/` inside the game folder: brief 05's `prepare_natives_dir` and `extract_natives`
  before the start, the folder deleted after the exit.
- **Process** (`crates/core/src/launch/process.rs`): `tokio::process::Command` on the runtime's java (`javaw.exe` on Windows),
  working directory the game folder, arguments as an array, stdin null, stdout and stderr piped. The
  environment is inherited minus Prism's list: `JAVA_TOOL_OPTIONS`, `_JAVA_OPTIONS`, `JAVA_OPTIONS`,
  `JAVA_HOME`, `JRE_HOME`, `CLASSPATH`, `JAVA_ARGS`, `CONFIGPATH`. Prism also strips its own
  `LD_LIBRARY_PATH` and `LD_PRELOAD` entries; we add none, so those stay as the player set them. On Windows,
  `creation_flags(0x08000000)` (`CREATE_NO_WINDOW`) on the spawn: harmless for `javaw.exe`, needed for any
  console child. The exit comes from waiting on the process, never from EOF (a child of the game may hold
  the pipes open).
- **Output** (`crates/core/src/launch/game_log.rs`): each pipe is read line by line on its own task. The log config makes the
  game print `log4j:Event` XML; each event becomes one plain line, `[thread/LEVEL]: message`, throwable
  included, with no time (the game's own `logs/latest.log` keeps times; no time-zone crate); other lines
  pass through. Written to `logs/launcher-output.log` in the game folder,
  rotated once to `launcher-output.log.1` at 10 MiB, so the tail is always kept. A small hand-written parser;
  no XML crate.
- **Exit words:** 0 is "The game closed normally."; anything else, or a signal, is "The game stopped with an
  error (exit code N). Its output is in <path>." (brief 11 adds the reasons). A stop the dev CLI asked for
  is never a crash: "Stopped the game after N seconds, as asked."
- **Dev CLI** `launch <version> --offline <name> [--memory <MiB>] [--game-dir <path>]`, plus a hidden
  `--stop-after <seconds>` for unattended checks, counted from the spawn (not from the command, so
  downloads don't eat into it): it asks the game to close (Unix: the `kill -TERM <pid>`
  command; Windows: `taskkill /PID <pid>` without `/F`, which closes the game's window), waits 15 s, then
  kills it. Without `--offline` (Invalid): "Signing in comes in a later update; use --offline <name> for now." It
  prints the stages, "Minecraft <id> started (pid N).", then the exit words, and exits 0 for a normal close
  or a stop it asked for, 1 otherwise. It holds the data lock until the game exits.
- **The title-screen check** (the plan left these lines open): Prism's sample log of vanilla 1.21.5 prints
  `Setting user: <name>` early, before any window, then `Backend library: LWJGL version ...`, `Reloading
  ResourceManager: vanilla`, `Sound engine started` (absent without a sound device), and last a run of
  `Created: <w>x<h>x<n> minecraft:textures/atlas/...` lines as loading ends, just before the title screen.
  The check: `logs/latest.log` holds `Setting user: <name>` and at least one `Created: ` line naming
  `minecraft:textures/atlas/`, no new file in `crash-reports/`, no `hs_err_pid*.log`, and the game was still
  running when `--stop-after` fired. The builder confirms these lines on the current release and 1.16.5 and
  writes the ones seen, per version, into launching.md under "Reaching the title screen"; briefs 09 to 12
  reuse that check.

## Files you OWN

- `crates/core/src/launch/` (`mod.rs`, `args.rs`, `classpath.rs`, `offline.rs`, `process.rs`, `game_log.rs`), their
  tests and snapshots, `crates/core/Cargo.toml`, the module line in `crates/core/src/lib.rs`
- `crates/cli/src/cmd/launch.rs` and its line in `crates/cli/src/main.rs`
- Root `Cargo.toml` (`[workspace.dependencies]` only: `uuid`, `md-5`, `dunce`), `Cargo.lock`
- `README.md`, the Status paragraph only (the dev CLI installs and starts vanilla 1.13 and newer)
- `corpus/wiki/launching.md` (the title-screen section; corrections), `corpus/wiki/engineering.md` (the data
  folder table: `dev-games`, dev CLI only), `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

The public APIs of `crates/core/src/meta/`, `crates/core/src/install/`, `crates/core/src/java/`, `crates/core/src/net/` and `task.rs` (call them); `xtask/` (brief 04's `win`
is used as is); `LICENSE`.

## What to do

1. `crates/core/src/launch/` per Decisions, then the `launch` command.
2. Tests, no network:
   - `insta` snapshots (tests named `snapshot_*`) of the whole command line for 26.4.1 and 1.16.5 from the fixtures, with Linux x86_64
     and Windows x86_64 (`10.0.19045`) contexts and a fake data folder, redacted: 1.16.5's `^10\.` JVM
     arguments appear on Windows only, 26.4.1 on Windows gets ZGC, no `--clientId` or `--xuid`, no
     `-XstartOnFirstThread` outside macOS.
   - A game folder named `My Games` stays one argument everywhere it appears, and 1.16.5's
     `-Dos.name=Windows 10` stays one argument in the Windows snapshot.
   - Offline UUIDs: `Steve` gives `5627dd98-e6be-3c21-b8a8-e92344183641`, `Alex` gives
     `36532b5e-c442-3dbb-a24c-c7e55d0f979a`; names of 2 and 17 characters and one with `-` are refused.
   - The eight variables are removed from a child's environment.
   - `game_log`: an XML event with CDATA and a throwable becomes plain lines; plain lines pass through; the
     rotation with a small cap.
   - `process` (Unix): a shell script standing in for java prints XML, starts `sleep 30 &` holding stdout,
     and exits 3: the output file holds plain lines and exit 3 is reported at once, not after 30 s.

## Acceptance

- [ ] `cargo xtask check` passes.
- [ ] Linux, under WSLg: `cargo run --release -p prism-rust-cli -- launch <current release> --offline Steve
      --stop-after 180` exits 0 (the current release is `latest.release` in Mojang's manifest; 26.4.1 on
      2026-12-21). Then `grep -E "Setting user: Steve|minecraft:textures/atlas/" <game folder>/logs/latest.log`
      shows both kinds of line and `crash-reports/` holds nothing; the lines go in the outcome note. If the
      current release can't open a window under WSLg for a graphics reason (the log names OpenGL or GLFW),
      use the newest 1.21 release here, say so, and keep the current release for Windows.
- [ ] The same check for 1.16.5 on Linux (classifier natives, Java 8).
- [ ] Windows: `cargo xtask win launch <current release> --offline Steve --stop-after 120` exits 0, and the
      same grep on that game folder's `logs/latest.log`, read through interop from the Windows dev folder,
      shows both kinds of line.
- [ ] `logs/launcher-output.log` holds plain lines and no `<log4j:Event`.
- [ ] Measured on a second run (everything installed), Linux and Windows: seconds from the command to the
      first `Created: ` line in `latest.log`, in the outcome note.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

- Before the run: the controller tells the owner that the Windows check opens Minecraft, with sound, on
  their desktop for about two minutes.
- After the controller says brief 07 is built, play once on the Windows PC. In PowerShell:
  `& "$env:LOCALAPPDATA\PrismRustDev\prism-rust-cli.exe" launch <current release> --offline <a name>`.
  Make a world, play a minute, quit, and tell the controller how it felt: how long it took to start,
  whether a console window appeared, anything odd.

## Outcome (2026-12-22)

Built. `cargo xtask check` passes with 171 tests, 21 of them new. `cargo xtask win test -p prism-rust-core` passes
with 143. Nobody has looked at the game's window yet: the checks read its log, and the owner plays next.

**The game starts.** All runs with `--offline Steve`, on 2026-12-22, when Mojang's latest release was 26.4.1:

| Run | Result |
|---|---|
| 26.4.1, WSLg, `--stop-after 180`, with sound | reached the `Created:` lines, then WSLg's compositor crashed in its own audio code 75 s after the start and took the display away; the game exited with 1, and so did the dev CLI, with the error words |
| the same, sound off (`PULSE_SERVER=unix:/nonexistent`) | exit 0, "Stopped the game after 180 seconds, as asked." |
| 1.16.5, WSLg, sound off, `--stop-after 100` | exit 0; its natives came out of Mojang's jars and Java 8 found them |
| 26.4.1, Windows, `cargo xtask win --release launch ... --stop-after 120` | 610 MB downloaded, exit 0; closing its window ended the game with code 0 |
| the same again, `--stop-after 60`, for the time | exit 0 |

From `logs/latest.log`, of the second run on Linux and then the first on Windows, where 11 more `Created:` lines follow each:

```text
[13:56:19] [Render thread/INFO]: Setting user: Steve
[13:56:24] [Render thread/INFO]: Created: 512x256x0 minecraft:textures/atlas/particles.png-atlas
[14:16:57] [Render thread/INFO]: Setting user: Steve
[14:17:11] [Render thread/INFO]: Created: 512x256x0 minecraft:textures/atlas/particles.png-atlas
```

1.16.5 printed `[14:01:16] [Render thread/INFO]: Setting user: Steve`, then ten `Created:` lines from 14:01:31 on.
No run left a `crash-reports/` folder, an `hs_err_pid*.log`, a `natives/` folder or a process, and no
`launcher-output.log` holds `<log4j:Event`. The check for later briefs is in
[launching.md](../../wiki/launching.md), "Reaching the title screen".

**From the command to the first `Created:` line,** 26.4.1, everything installed: 19 s under WSLg (load average 7 to
10) and 54 s on Windows (load 30, other builds running). On Windows 5.5 s of that were the check of 5,471 files and
the rest the game's. Both are rough; measure again on a quiet computer.

**The public API of core (`launch`):**

```rust
play(PlayRequest, &DataPaths, &Client, &Handle) -> JobHandle<RunningGame>
struct PlayRequest { version_id: String, game_dir: PathBuf, profile: LaunchProfile, memory_mb: Option<u32> }
enum LaunchProfile { Offline { name: String } }
struct RunningGame { pid: u32, output_path: PathBuf, .. }
RunningGame::wait(&self) -> GameExit                                    // async; can be asked again
enum GameExit { Code(i32), Signal(i32) }                                // is_normal(), code()
args::build(&Launch) -> Result<LaunchCommand, Error>
struct args::Launch<'a> { version, rule_ctx, paths, game_dir, java, player, memory_mb, classpath, log_argument }
struct args::Player { name: String, uuid: Uuid, access_token: String, session: String, user_type: &'static str }
struct args::LaunchCommand { program: PathBuf, args: Vec<String>, cwd: PathBuf, env_remove: Vec<&'static str> }
LaunchCommand::redacted(&self) -> Vec<String>                           // the program, then each argument
classpath::join(&[PathBuf], Os) -> Result<String, Error>
offline::check_name(&str) -> Result<(), Error>
offline::offline_uuid(&str) -> Uuid
offline::player(&str) -> Result<Player, Error>
process::start(&LaunchCommand, natives: PathBuf, output_path: PathBuf) -> Result<RunningGame, Error>   // async
```

- The caller holds the data lock until `wait()` returns. The job ends when the game runs; `cancel` works until then.
- `play` loads the settings itself for `concurrent_downloads` and drops their warning: load them first to show it.
- `wait()` returns once the output is on disk and `natives/` is gone. The game is looked after when
  `RunningGame` is dropped too, as long as the runtime lives.
- `GameExit::code()` is the number for the exit words; a signal counts as 128 and its number.
- `launcher-output.log` starts empty at each start, and the last start's `.1` is deleted.
- The dev CLI's `cmd::Told` is an error that exits 1 and prints nothing more.

**Not as the brief says:** a version without `arguments` is refused before its Java downloads, with brief 05's sentence,
so `later` in `crates/core/src/install/mod.rs` is `pub(crate)` now. `dunce` cleans the data folder and the game folder
once, at the start of `play`, and every path given to Java is made from those two. The client jar isn't added to the
classpath again: brief 05's list ends with it. `${library_directory}` and `${classpath_separator}` are left to brief
31, `${game_assets}` to brief 12: today they would become empty, with a warning.

**Not covered:** 1.16.5 on Windows, any version between the two, macOS, 32-bit Java. The words "The game closed
normally." were never printed by a real game, only the code 0 behind them was seen. The process tests are Unix only:
a shell script stands in for Java.

**Traps:** tests that start a child live in `crates/core/tests/launch.rs`, never beside the code. An expected path in a test
is built with `join`, not written with `/`: such a test passed on Linux and failed on Windows. To check that no
game is left, look for the pid in the "started" line, never for Java by its name: the player may run their own.

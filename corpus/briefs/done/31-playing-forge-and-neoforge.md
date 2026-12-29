# Task 31: Playing Forge and NeoForge

**Depends on:** brief 20, in `done/`.

**Builder:** Opus: the launch code it changes is shared by every loader, and a modern Forge start that fails does so with module-path errors that don't name the cause.

**Before you start:** run `brief-board guide`.

## Context

Brief 20 installs Forge 1.17 and newer and every NeoForge into the data folder from the dev CLI: the profile in
`versions/`, the libraries, what the processors make, and the done marker that every Play's loader stage checks.
Nothing plays them yet, and no screen offers them: `support()` still answers `NotYet`. This brief makes the merged
profile launch (the placeholders only loader profiles use, the vanilla jar under the merged name, the Windows
`@argfile`), turns Forge and NeoForge on in the loader choice with Forge's support link, and proves it with real game
starts under WSLg and on Windows. At the end a player picks Forge or NeoForge for an installation and plays, and a
Modrinth pack for them installs through brief 19 with no change there.

Read [mod-loaders-forge.md](../../wiki/mod-loaders-forge.md) (client steps, the ignore list, traps),
[mod-loaders.md](../../wiki/mod-loaders.md) (merge rules 3 and 5, traps), [launching.md](../../wiki/launching.md)
(placeholders, argfiles, paths from maven names) and brief 20's outcome in `corpus/briefs/done/`. `log.md` marks these
pages unreviewed: every "not tested" claim below is a verify step; correct the page with what you find.

Prism launches Forge through ForgeWrapper, which we don't use ([mod-loaders.md](../../wiki/mod-loaders.md) says why),
so there is nothing in Prism to port for this brief.

## Decisions

- `support()` (brief 16): on `Side::Client`, Forge answers `Yes` for game versions released at or after 1.17 (the
  `releaseTime` in brief 03's manifest), NeoForge for 1.20.1 and newer. Briefs 21 and 22 lower Forge's client line.
  The `Side::Server` arms stay `NotYet` until brief 28.
- Launch: fill `${library_directory}` (the absolute `libraries/`), `${classpath_separator}` and `${version_name}` (the
  merged id) in `crates/core/src/launch/args.rs` if brief 07 left them out.
- When the merged JVM arguments hold `-DignoreList=` naming `${version_name}.jar`, the vanilla client jar goes on the
  classpath as `versions/<merged id>/<merged id>.jar` (a hard link, a copy if linking fails), the official launcher's
  layout. Verify step: launch Forge 1.20.1 also without that jar and record both results in mod-loaders-forge.md.
- A library with an empty `url` is never downloaded by the launch's library plan (`crates/core/src/install/libraries.rs`): brief 20's
  install made it, its marker checks it, and brief 16's loader stage runs that install before the plan.
- Library clashes: brief 03's child-wins merge; the launch test checks Forge 26.4.1 has one guava (`33.6.0-jre`).
- Windows: record the Forge 1.20.1 command length; over 30,000 characters, pass the arguments by `@argfile` (Java 9+)
  in `crates/core/src/launch/process.rs`.
- The screen: Forge and NeoForge join brief 16's loader choice wherever `support()` says `Yes`, with brief 20's
  version lists and defaults ("recommended"). Beside Forge, a "Support Forge" link opens Forge's download page
  (`https://files.minecraftforge.net/`), whose ads fund Forge, with the `open` crate brief 09 added: Forge asks
  launchers not to automate installs, brief 20 does, and this link is the return. The first Play shows brief 20's
  stage "Installing Forge", later ones "Preparing Forge" only when the marker sends the processors to run again.
- Dev CLI: `--loader forge|neoforge` on `installation create` (brief 16's flags); `launch --installation` starts it.

## Files you OWN

- `crates/core/src/loader/mod.rs`: the Forge and NeoForge arms of `support()` for `Side::Client` only.
- `crates/core/src/launch/args.rs`, `crates/core/src/launch/classpath.rs`, `crates/core/src/launch/process.rs`: only the
  placeholders, the jar naming and the argfile above. `crates/core/src/install/libraries.rs`: the empty-`url` rule
  only. Their tests and `insta` snapshots.
- `crates/app/src/screens/installations.rs` and its drawing in the toolkit glue (the two loaders, the link), this
  brief's sentences in `crates/app/src/messages.rs`.
- In `crates/cli/src/`: `--loader forge|neoforge` on `installation create`.
- `corpus/wiki/mod-loaders-forge.md`, `corpus/wiki/launching.md` (corrections), `corpus/wiki/status.md`, `corpus/log.md`.

## Files you must NOT touch

`crates/core/src/loader/forge/` (call it; a fix it needs is made only with a test and named in the outcome),
`crates/core/src/loader/fabric_like.rs`, `crates/core/src/mods/`, `crates/core/src/modplatform/`,
`crates/core/src/server/`, other screens, `LICENSE`, `README.md`.

## What to do

1. **Arguments and classpath.** The three placeholders; the vanilla jar under the merged name when the ignore list
   names it.
2. **Library plan.** The empty-`url` rule.
3. **Windows.** The command length and the `@argfile` past 30,000 characters.
4. **`support()`.** The client arms as decided.
5. **The screen.** Forge and NeoForge in the loader choice; "Support Forge". Rows and the Play picker read
   "1.20.1, Forge 47.4.32" as brief 16's do.
6. **Plain words** (in `messages.rs`): the link "Support Forge" with the line "Forge is free and funded by its download
   page." No new error sentence: brief 20's cover the install, brief 11's the crash screen.
7. **Tests.** `insta`: the Forge 1.20.1 and NeoForge 21.1.268 launch commands for a Linux and a Windows `Platform`,
   `-p` with the separator filled and no placeholder left; Forge 26.4.1 with one guava; the vanilla jar under the
   merged name when the ignore list names it, and not otherwise; an empty-`url` library absent from the download plan;
   the argfile chosen past 30,000 characters and not below; the `support()` table for both sides.

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass.
- [ ] Under WSLg the dev CLI makes an installation with `--loader` and launches, with `--offline`, Forge
      26.4.1-68.0.1, the newest stable NeoForge and Forge 1.20.1-47.4.32. Each `logs/latest.log` holds a line only that
      loader writes (ModLauncher's or FML's start line, named in the outcome), then the title-screen line brief 07's
      check reads. A second launch of each runs no processor (brief 20's processor log gains nothing).
- [ ] Forge 1.20.1 launched with and without the vanilla jar under the merged name; both results recorded in
      mod-loaders-forge.md.
- [ ] Windows: Forge 1.20.1, built with the route in brief 04, installs and reaches the title screen through WSL
      interop from a folder on the Windows drive; the command length is recorded.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

In a dev build on the Windows PC: make a Forge and a NeoForge installation, check that "Support Forge" opens Forge's
page, play each, and say how the first setup's wait felt.

## Outcome (2026-12-29)

**A player can pick Forge (1.17 and newer) or NeoForge (1.20.1 and newer) for an installation and play it, and Forge has its
"Support Forge" link.** One real game was started: Forge 1.20.1 reached the title screen on Linux. Forge 26.4.1 and NeoForge were
not started, and nothing was started on Windows: for those there are the tests, the profiles and the loaders' own jars, read.

| Acceptance | |
|---|---|
| `cargo xtask check` passes, and the brief's tests | the whole gate was not run here. Format, clippy (the app in both builds) and the 553 tests of the three crates pass; the new ones are below |
| Forge 1.20.1-47.4.32 with `--loader` and `--offline`: title screen, and a second launch without a processor | yes, on a virtual X display that no screen shows, drawn by the CPU and without sound. The lines are below |
| Forge 26.4.1-68.0.1 and NeoForge 26.3.0.119, the newest stable one | **not run**; what speaks for them is below |
| Forge 1.20.1 without the vanilla jar under the merged name | **not run**. What BootstrapLauncher's code says is in [mod-loaders-forge.md](../../wiki/mod-loaders-forge.md), marked as read |
| Windows: Forge 1.20.1 to the title screen | **not run**, an owner step. The command length comes from a test: 12,640 characters when the data folder's path has 53, so no argument file |
| The corpus lint passes | yes |

The first start's `logs/latest.log`. It was still running after 300 seconds, when it was stopped, with no crash report:

```text
[12:58:59] [main/INFO]: ModLauncher 10.0.9+10.0.9+main.dcd20f30 starting: java version 17.0.21.1 by Microsoft; OS Linux arch amd64 ...
[12:59:01] [main/INFO]: Launching target 'forgeclient' with arguments [--version, 1.20.1-forge-47.4.32, ...]
[12:59:06] [Render thread/INFO]: Setting user: Steve
[12:59:06] [modloading-worker-0/INFO]: Forge mod loading, version 47.4.32, for MC 1.20.1 with MCP 20230612.114412
[12:59:09] [Render thread/INFO]: Created: 1024x512x4 minecraft:textures/atlas/blocks.png-atlas
```

The launcher showed "Installing Forge" on the first start and not on the second. The processor log and the marker kept their size and
time. `versions/1.20.1-forge-47.4.32/1.20.1-forge-47.4.32.jar` and `versions/1.20.1/1.20.1.jar` are one file with two names.

**Why the two others should start:**

- **Forge 26.4.1** has no ignore list and no loader placeholder. Its command has one guava (33.6.0-jre) and the patched client before
  the vanilla jar. Only a start shows whether its bootstrap takes both jars when the vanilla one is called `26.4.1.jar`; the official
  launcher names it after the merged version.
- **NeoForge 26.3.0.119** asks for `-DlibraryDirectory`, which is filled, and a plain classpath. Its game locator finds the patched
  client there and leaves the unmodified one unloaded. NeoForge 21.1.268 has Forge 1.20.1's shape and a snapshot on both systems. No
  test builds the 26.3 command.

**New tests.** In core: the four snapshots `snapshot_forge_1_20_1_on_linux`, `..._on_windows`, `snapshot_neoforge_21_1_268_on_linux`
and `..._on_windows` (no older snapshot changed); the jar's name with and without an ignore list; the link, the copy and the jar that was
downloaded again; the argument file at 30,000 and 30,001 characters, for a path with other letters, and in a whole start; one guava; a
library without an address; the `support()` table for both sides; a whole start of an installation with Forge, twice, with a script in
Java's place. In the app: what each version offers, the link's words, and five window tests that read the click's message and open
nothing. In the dev CLI: `--loader` with each of the four.

**Decided here:**

- **The argument file holds Java's own arguments only.** The game's hold the access token, which goes into no file.
- **Java reads that file in the system's code page**, so it is used only when those arguments are ASCII. Otherwise, and for Java 8, a
  command past 32,000 characters is refused in plain words, as before.
- **A jar under the merged name that has the game's size and time stays**, so a second start doesn't touch a file that a running game
  has open.

**Different from the brief:**

- `launch/mod.rs` makes the link, and `loader::stored_profile` has an arm for Forge and NeoForge (brief 20's outcome asked for it). Tests
  in `installation/resolve.rs`, `install/tests.rs`, `tests/forge.rs` and `tests/launch.rs` changed with them. `app.rs` opens the page.
- `install/libraries.rs` needed no change: a library with an empty `url` was never downloaded. It has a test now.
- `windows_refuses_a_command_line_that_is_too_long_for_it` uses 1.16.5 (Java 8). 26.4.1, which it used, now gets the file.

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

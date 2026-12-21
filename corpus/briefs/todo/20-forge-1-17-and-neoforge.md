# Task 20: Forge 1.17+ and NeoForge

**Depends on:** brief 16, in `done/`.

**Builder:** Opus: the processor engine is correctness-critical (tokens, hashes, partial outputs, re-runs) and briefs 21, 22 and 28 reuse it.

**Before you start:** run `brief-board guide`.

## Context

Brief 16 made loaders components and added Fabric and Quilt. Forge and NeoForge have no ready profile: the launcher
reads the official installer jar and runs its processors itself with a Mojang Java runtime
([decisions.md](../../wiki/decisions.md)). This brief covers installer spec 1: Forge 1.17 and newer and every NeoForge
build, which hold today's packs. At the end a player picks Forge or NeoForge for an installation and plays.

Read [mod-loaders-forge.md](../../wiki/mod-loaders-forge.md) end to end (it is the spec for this brief),
[mod-loaders.md](../../wiki/mod-loaders.md) (range, merge rules, traps), [java-runtime.md](../../wiki/java-runtime.md)
and [launching.md](../../wiki/launching.md) (placeholders, argfiles). `log.md` marks these pages unreviewed: every
"not tested" claim below is a verify step; correct the page with what you find.

Outside sources, for behaviour only (write our own code): the Forge installer's `PostProcessors.java` and `Util.java`
(branch 2.0) and NeoForge's LegacyInstaller `PostProcessors.java`. Prism doesn't run processors (it uses ForgeWrapper
and its meta server; mod-loaders.md says why we don't).

## Decisions

- Forge's installer asks third parties not to automate installs. Every major launcher does, and the owner asked for
  Forge: we automate, and show a "Support Forge" link beside the Forge choice that opens Forge's download page
  (`https://files.minecraftforge.net/`), whose ads fund Forge, with the `open` crate brief 09 added.
- Shapes by keys, never by game version: `spec: 1` is built here; spec 0 and the legacy shape get "This Forge version
  needs a newer Prism Rust." until briefs 21 and 22.
- `support()` (brief 16): Forge answers `Yes` for game versions released at or after 1.17 (the `releaseTime` in brief
  03's manifest); NeoForge for 1.20.1 and newer. Brief 21 lowers Forge's line; nothing else changes.
- Version lists. Forge: `maven-metadata.xml`, read by scanning `<version>` elements (no XML crate; a fixture test).
  Each is `<game>-<forge>[-<branch>]`: the component version is the Forge number (`47.4.32`, Prism's form) and the
  exact maven string is kept for URLs. Default: `promotions_slim.json`'s `<game>-recommended`, else `<game>-latest`,
  else the newest. NeoForge: the maven API for `neoforge` and for `forge` (1.20.1, `1.20.1-47.1.x`, component
  version `47.1.x`). Game version from the number: three parts `A.B.x` is `1.A.B` (`B` 0 gives `1.A`); four parts
  `A.B.C.x` is `A.B.C` (`C` 0 gives `A.B`). `-beta` is unstable. Default: the newest stable. The downloaded profile's
  `minecraft` field must equal the installation's game version, or the install stops.
- The installer jar is downloaded to its maven path in the shared `libraries/` and kept there for repair and for
  server installs (brief 28).
- `ROOT` is the data folder, so `{ROOT}/libraries/` is the shared `libraries/` the game uses (NeoForge 26.x writes
  there). The loader profile (`version.json`) is stored where brief 16 stores profiles.
- Libraries follow the page's four steps (keep, the installer's `maven/` copy, download, made by a processor), for
  `version.json` plus `install_profile.json`'s list.
- Each processor is a child process of the vanilla version's Java runtime (brief 06): `java`, not `javaw`, with
  `CREATE_NO_WINDOW` on Windows; argv only; working folder `ROOT`; stdout and stderr to a log file in the launcher's
  `logs/` folder, named after the profile id. `Main-Class` comes from the processor jar's manifest (continuation lines
  start with one space); call brief 17's manifest reader if it exists, else write a small private one.
- Temporary files (`/path` data entries) go in a `tempfile::TempDir` inside the data folder, removed after the run.
- The side is a value through the engine; only `client` is wired and tested here (servers are brief 28).
- "Done" marker, for processors without outputs: `versions/<profile id>/processors-client.toml` holding the installer's
  sha1, the side, and for each recorded file its path under `libraries/`, size, mtime and sha1. Recorded files: every
  `[...]` data value for the side, every `outputs` key, every `version.json` library with an empty `url`. At launch:
  marker present, same installer, files present with the same size and mtime, else the processors re-run before the
  game starts ("Preparing Forge"). Repair rehashes. A failed run deletes its outputs and the marker. A side with no
  processors (late 1.12.2, brief 22) writes no marker and needs none.
- A library with an empty `url` is never downloaded by the launch's library plan: the processors make it and the
  marker checks it. The loader stage (brief 16) runs before that plan, so it exists by then.
- One install per profile id at a time (an async mutex keyed by profile id); a second waits, then finds it done.
- Launch: fill `${library_directory}` (the absolute `libraries/`), `${classpath_separator}` and `${version_name}` (the
  merged id) in `crates/core/src/launch/args.rs` if brief 07 left them out. When the merged JVM arguments hold
  `-DignoreList=` naming `${version_name}.jar`, the vanilla client jar goes on the classpath as
  `versions/<merged id>/<merged id>.jar` (a hard link, a copy if linking fails), the official launcher's layout. Verify
  step: launch Forge 1.20.1 also without that jar and record both results in mod-loaders-forge.md.
- Library clashes: brief 03's child-wins merge; the launch test checks Forge 26.4.1 has one guava (`33.6.0-jre`).
- Windows: record the Forge 1.20.1 command length; over 30,000 characters, pass the arguments by `@argfile` (Java 9+)
  in `crates/core/src/launch/process.rs`.

## Files you OWN

- `crates/core/src/loader/forge/` (module root, `installer.rs`, `processors.rs`; new), tests, fixtures under
  `crates/core/tests/fixtures/forge/` (`install_profile.json` and `version.json` taken from the installers of Forge
  26.4.1-68.0.1, 1.20.1-47.4.32, 1.18.2-40.3.0, 1.17.1-37.1.1 and NeoForge 26.3.0.119, 21.1.268, 1.20.1-47.1.106,
  never a jar; a trimmed `maven-metadata.xml`, `promotions_slim.json`, both NeoForge lists), their entries in
  `xtask/src/fixtures.rs`.
- `crates/core/src/loader/mod.rs`: the Forge and NeoForge arms only.
- `crates/core/src/launch/args.rs`, `crates/core/src/launch/classpath.rs`, `crates/core/src/launch/process.rs`: only the
  placeholders, the jar naming and the argfile above. `crates/core/src/install/libraries.rs`: the empty-`url` rule
  only. `crates/core/src/endpoints.rs`: Forge's promotions host (brief 02 lists the two mavens), and any other
  library host the fixture profiles name.
- `crates/app/src/screens/installations.rs` and its drawing in the toolkit glue (the two loaders, the link), this
  brief's sentences in `crates/app/src/messages.rs`.
- In `crates/cli/src/`: `loaders forge|neoforge <game>`, `--loader forge|neoforge` on installation create.
- `corpus/wiki/mod-loaders-forge.md`, `corpus/wiki/mod-loaders.md`, `corpus/wiki/status.md`, `corpus/log.md`.

## Files you must NOT touch

`crates/core/src/loader/fabric_like.rs`, `crates/core/src/loader/forge/spec0.rs` and `legacy.rs` (21, 22),
`crates/core/src/mods/`, `crates/core/src/modplatform/`, `crates/core/src/server/`, other screens, `LICENSE`, `README.md`.

## What to do

1. **Version lists and defaults** as decided, offline from the metadata cache once fetched.
2. **`installer.rs`.** Download and verify the installer, detect the shape, parse both JSON files into one
   install-profile type (brief 21 adds spec 0 to it), build the data map for a side (three value forms, built-ins).
3. **`processors.rs`.** The token rule (`{KEY}`, `'text'`, `\` escapes, a missing key is an error), whole-argument
   `[artifact]` paths, the side filter, the outputs check, the run, the output check, the marker.
4. **Install and launch** through brief 16's seams: Play installs the loader once ("Installing Forge"), then launches.
5. **The screen.** Forge and NeoForge join the loader choice where `support()` says `Yes`; "Support Forge" beside Forge.
6. **Plain words** (all in `messages.rs`; errors use brief 01's kinds with this context, no new `ErrorKind`):
   - "Can't reach Forge's server to list its versions. Check your connection."
   - "Setting up Forge needs the internet once: it downloads Mojang's mappings." (`DOWNLOAD_MOJMAPS` offline)
   - "Setting up Forge failed at step <n> of <total>. Details are in <log file>." (a processor's non-zero exit)
   - "Forge's setup made a file that doesn't match its checksum. It will run again on the next Play."
   - "This Forge version needs a newer Prism Rust."
   - "Forge sent a profile for another Minecraft version." (a wrong `minecraft` field)
7. **Tests.** Token and data-map cases; shape detection on the fixtures; the side filter; outputs skip and wrong-hash
   delete; each library branch; each marker case (missing, installer changed, a file changed); version mapping for
   both NeoForge artifacts and both number forms. A fake `java` (a shell script, `#[cfg(unix)]`) runs a processor list:
   argv with spaces kept, working folder, a non-zero exit failing the install and removing outputs and marker.
   `insta`: the Forge 1.20.1 and NeoForge 21.1.268 launch commands for a Linux and a Windows `Platform`, `-p` with the
   separator filled; Forge 26.4.1 with one guava.

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass.
- [ ] Under WSLg the dev CLI installs and launches, with `--offline`, Forge 26.4.1-68.0.1, the newest stable NeoForge
      and Forge 1.20.1-47.4.32. Each `logs/latest.log` holds a line only that loader writes (ModLauncher's or FML's
      start line, named in the outcome), then the title-screen line brief 07's check reads.
- [ ] A second launch of each runs no processor (the install log gains nothing); deleting one recorded file makes the
      next launch re-run them and still reach the title screen.
- [ ] Forge 1.20.1 launched with and without the vanilla jar under the merged name; both results recorded.
- [ ] Windows: Forge 1.20.1, built with the route in brief 04, installs and reaches the title screen through WSL
      interop from a folder on the Windows drive; the command length is recorded.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

In a dev build on the Windows PC: make a Forge and a NeoForge installation, check that "Support Forge" opens Forge's
page, play each, and say how the first setup's wait felt.

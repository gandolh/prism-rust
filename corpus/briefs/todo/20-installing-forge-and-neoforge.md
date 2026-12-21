# Task 20: Installing Forge and NeoForge

**Depends on:** brief 16, in `done/`.

**Builder:** Opus: the processor engine is correctness-critical (tokens, hashes, partial outputs, re-runs) and briefs 21, 22, 28 and 33 reuse it.

**Before you start:** run `brief-board guide`.

## Context

Brief 16 made loaders components and added Fabric and Quilt. Forge and NeoForge have no ready profile: the launcher
reads the official installer jar and runs its processors itself with a Mojang Java runtime
([decisions.md](../../wiki/decisions.md)). This brief installs installer spec 1: Forge 1.17 and newer and every NeoForge
build, which hold today's packs. At the end the dev CLI lists Forge and NeoForge versions and installs one into the
data folder (its profile, its libraries, what the processors make and the done marker), and a second install does
nothing. Playing it, the loader choice on the screen and the Windows run are brief 31's; until then `support()` keeps
answering `NotYet` for Forge and NeoForge, so neither the create form nor brief 19's packs offer them.

Read [mod-loaders-forge.md](../../wiki/mod-loaders-forge.md) end to end (it is the spec for this brief),
[mod-loaders.md](../../wiki/mod-loaders.md) (range, merge rules, traps), [java-runtime.md](../../wiki/java-runtime.md)
and [launching.md](../../wiki/launching.md) (paths from maven names). `log.md` marks these pages unreviewed: every
"not tested" claim below is a verify step; correct the page with what you find.

Outside sources, for behaviour only (write our own code): the Forge installer's `PostProcessors.java` and `Util.java`
(branch 2.0) and NeoForge's LegacyInstaller `PostProcessors.java`. Prism doesn't run processors (it uses ForgeWrapper
and its meta server; mod-loaders.md says why we don't).

## Decisions

- Forge's installer asks third parties not to automate installs. Every major launcher does, and the owner asked for
  Forge: we automate. Brief 31 shows a "Support Forge" link beside the Forge choice in return.
- Shapes by keys, never by game version: `spec: 1` is built here; spec 0 and the legacy shape get "This Forge version
  needs a newer Prism Rust." until briefs 21 and 22.
- `support()` (brief 16) is not changed here: Forge and NeoForge answer `NotYet` on both sides until brief 31 turns
  the client side on. The dev CLI's install below calls `loader::install` directly, without asking `support()`.
- Version lists. Forge: `maven-metadata.xml`, read by scanning `<version>` elements (no XML crate; a fixture test).
  Each is `<game>-<forge>[-<branch>]`: the component version is the Forge number (`47.4.32`, Prism's form) and the
  exact maven string is kept for URLs. Default: `promotions_slim.json`'s `<game>-recommended`, else `<game>-latest`,
  else the newest. NeoForge: the maven API for `neoforge` and for `forge` (1.20.1, `1.20.1-47.1.x`, component
  version `47.1.x`). Game version from the number: three parts `A.B.x` is `1.A.B` (`B` 0 gives `1.A`); four parts
  `A.B.C.x` is `A.B.C` (`C` 0 gives `A.B`). `-beta` is unstable. Default: the newest stable. The downloaded profile's
  `minecraft` field must equal the requested game version, or the install stops.
- The installer jar is downloaded to its maven path in the shared `libraries/` and kept there for repair and for
  server installs (briefs 28 and 33).
- The vanilla version first: the processors read the vanilla client jar (`MINECRAFT_JAR`) and run on the version's
  Java runtime (mod-loaders-forge.md, client steps 1 to 3), so the Forge and NeoForge arms of `loader::install` first
  call brief 05's install plan for the game version and brief 06's runtime install (both do nothing when the files
  are there). Brief 16's stage order (the loader before the merged profile's plan) stays.
- `ROOT` is the data folder, so `{ROOT}/libraries/` is the shared `libraries/` the game uses (NeoForge 26.x writes
  there). The loader profile (`version.json`) is stored where brief 16 stores profiles.
- Libraries follow the page's four steps (keep, the installer's `maven/` copy, download, made by a processor), for
  `version.json` plus `install_profile.json`'s list. A library with an empty `url` is never downloaded: it comes from
  the installer's copy or a processor makes it, and the marker records it. Keeping brief 05's launch plan from
  downloading it is brief 31's.
- Each processor is a child process of the vanilla version's Java runtime (brief 06): `java`, not `javaw`, with
  `CREATE_NO_WINDOW` on Windows; argv only; working folder `ROOT`; stdout and stderr to a log file in the launcher's
  `logs/` folder, named after the profile id. `Main-Class` comes from the processor jar's manifest (continuation lines
  start with one space); call brief 17's manifest reader if it exists, else write a small private one.
- Temporary files (`/path` data entries) go in a `tempfile::TempDir` inside the data folder, removed after the run.
- The side is a value through the engine; only `client` is wired and tested here (servers are briefs 28 and 33).
- "Done" marker, for processors without outputs: `versions/<profile id>/processors-client.toml` holding the installer's
  sha1, the side, and for each recorded file its path under `libraries/`, size, mtime and sha1. Recorded files: every
  `[...]` data value for the side, every `outputs` key, every `version.json` library with an empty `url`. Every
  `loader::install` checks it: marker present, same installer, files present with the same size and mtime, else the
  processors run again (the stage "Preparing Forge"). Brief 16's launch stage calls `loader::install` on every Play, so
  this is also the check before each game start. Repair rehashes. A failed run deletes its outputs and the marker. A
  side with no processors (late 1.12.2, brief 22) writes no marker and needs none.
- One install per profile id at a time (an async mutex keyed by profile id); a second waits, then finds it done.
- Dev CLI: `prism-rust-cli loaders forge|neoforge <game>` prints the list and marks the default.
  `prism-rust-cli loaders install forge|neoforge <game> [--version <loader version>]` installs the vanilla version,
  its runtime and the loader for the client side into the data folder, with no installation and no launch. It takes
  the data lock, prints the stages, the profile id and the processor log's path, and exits 0 or 1. `--loader
  forge|neoforge` on `installation create` is brief 31's.

## Files you OWN

- `crates/core/src/loader/forge/` (module root, `installer.rs`, `processors.rs`; new), tests, fixtures under
  `crates/core/tests/fixtures/forge/` (`install_profile.json` and `version.json` taken from the installers of Forge
  26.4.1-68.0.1, 1.20.1-47.4.32, 1.18.2-40.3.0, 1.17.1-37.1.1 and NeoForge 26.3.0.119, 21.1.268, 1.20.1-47.1.106,
  never a jar; a trimmed `maven-metadata.xml`, `promotions_slim.json`, both NeoForge lists), their entries in
  `xtask/src/fixtures.rs`.
- `crates/core/src/loader/mod.rs`: the `mod forge;` line (architecture.md: a brief registers its own modules) and the
  Forge and NeoForge arms of `versions`, `default_version` and `install` only; `support()` is brief 31's.
- `crates/core/src/endpoints.rs`: Forge's promotions host (brief 02 lists the two mavens), and any other library host
  the fixture profiles name.
- In `crates/cli/src/`: `loaders forge|neoforge <game>` and `loaders install`, this brief's sentences in
  `crates/cli/src/messages.rs` and `crates/app/src/messages.rs` (the app shows them once brief 31 offers Forge).
- `corpus/wiki/mod-loaders-forge.md`, `corpus/wiki/mod-loaders.md`, `corpus/wiki/status.md`, `corpus/log.md`.

## Files you must NOT touch

`crates/core/src/loader/fabric_like.rs`, `crates/core/src/loader/forge/spec0.rs` and `legacy.rs` (21, 22),
`crates/core/src/launch/` and `crates/core/src/install/` (call them; brief 31 changes the launch), `crates/core/src/mods/`,
`crates/core/src/modplatform/`, `crates/core/src/server/`, `crates/app/src/screens/` (brief 31), `LICENSE`, `README.md`.

## What to do

1. **Version lists and defaults** as decided, offline from the metadata cache once fetched.
2. **`installer.rs`.** Download and verify the installer, detect the shape, parse both JSON files into one
   install-profile type (brief 21 adds spec 0 to it), build the data map for a side (three value forms, built-ins).
3. **`processors.rs`.** The token rule (`{KEY}`, `'text'`, `\` escapes, a missing key is an error), whole-argument
   `[artifact]` paths, the side filter, the outputs check, the run, the output check, the marker.
4. **Install** through brief 16's seam: the Forge and NeoForge arms of `loader::install` (vanilla first, then the
   installer, the libraries, the processors and the marker), with the stage "Installing Forge" or "Installing
   NeoForge", idempotent.
5. **Dev CLI** as decided.
6. **Plain words** (errors use brief 01's kinds with this context, no new `ErrorKind`):
   - "Can't reach Forge's server to list its versions. Check your connection."
   - "Setting up Forge needs the internet once: it downloads Mojang's mappings." (`DOWNLOAD_MOJMAPS` offline)
   - "Setting up Forge failed at step <n> of <total>. Details are in <log file>." (a processor's non-zero exit)
   - "Forge's setup made a file that doesn't match its checksum. It runs again next time."
   - "This Forge version needs a newer Prism Rust."
   - "Forge sent a profile for another Minecraft version." (a wrong `minecraft` field)
7. **Tests.** Token and data-map cases; shape detection on the fixtures (a spec 0 profile refused with the "newer
   Prism Rust" sentence); the side filter; outputs skip and wrong-hash delete; each library branch, an empty-`url`
   library never requested (`wiremock` sees no request for it); each marker case (missing, installer changed, a file
   changed); version mapping for both NeoForge artifacts and both number forms; a wrong `minecraft` field; two installs
   of one profile id at once running the processors once. A fake `java` (a shell script, `#[cfg(unix)]`) runs a
   processor list: argv with spaces kept, working folder, a non-zero exit failing the install and removing outputs
   and marker.

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass.
- [ ] `cargo test -p prism-rust-core -- --ignored live_forge_lists`: the real `maven-metadata.xml`,
      `promotions_slim.json` and both NeoForge lists parse; the defaults for 1.20.1 and 26.4.1 are named in the outcome.
- [ ] Real installs on this machine: `prism-rust-cli loaders install` installs Forge 26.4.1-68.0.1, the newest stable
      NeoForge, Forge 1.20.1-47.4.32 and NeoForge 1.20.1-47.1.106 (the `net.neoforged:forge` artifact). Each ends with
      its profile in `versions/`, every recorded file present and the marker written; the processor log shows each
      step exiting 0.
- [ ] Re-run: a second install of each runs no processor and downloads nothing (the processor log gains nothing);
      deleting one recorded file makes the next install run the processors again and end with the file back and the
      marker rewritten.
- [ ] `bash corpus/lint.sh` passes.

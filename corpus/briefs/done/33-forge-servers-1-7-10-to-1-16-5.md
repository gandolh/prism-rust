# Task 33: Forge servers, 1.7.10 to 1.16.5

**Depends on:** briefs 21, 22 and 28, in `done/`.

**Builder:** Sonnet: narrow work on brief 28's server path and briefs 21 and 22's readers, every step decided below and in the two Forge pages.

**Before you start:** run `brief-board guide`.

## Context

Brief 28 makes Forge 1.17 and newer and NeoForge servers from installer spec 1. Older Forge servers come in the two shapes briefs 21 and 22 read on the client: spec 0 with processors (1.13 to 1.16.5, and 1.12.2 from build 2851 with none) and the legacy `install` plus `versionInfo` format (1.7.10 to 1.12.2 build 2847). Many long-lived packs sit on 1.12.2, 1.16.5 and 1.7.10. At the end a player makes a Forge server for any version from 1.7.10 up, from an installation or a pack, with brief 27's mod handling.

Read [mod-loaders-forge.md](../../wiki/mod-loaders-forge.md) ("Server steps", step 6 and the traps), [mod-loaders-forge-legacy.md](../../wiki/mod-loaders-forge-legacy.md) ("Server", traps 6 and 7) and [servers.md](../../wiki/servers.md) ("Log4Shell on old servers"). Briefs 20 (the engine, the marker), 21 (`spec0.rs`), 22 (`legacy.rs`, the checksum lists), 26 (`log4j_args`) and 28 (`crates/core/src/server/forge.rs`, its dispatch by shape, the marker on the server side) define what this one calls. Outside source, for behaviour only: the Forge installer's `ServerInstall.java` (branches 2.0 and `1.x`).

## Decisions

- Shape detection is brief 20's, by keys, with `side = server`. Brief 28's dispatch in `crates/core/src/server/forge.rs` sends spec 0 and the legacy format to `crates/core/src/server/forge_legacy.rs`; its "can't make a server" sentence goes.
- `support()` (brief 16): on `Side::Server`, Forge answers `Yes` for every version the picker lists (1.7.10 and newer), as brief 22 did for the client.
- Spec 0 (1.13 to 1.16.5): extract `path` to D (`forge-<v>.jar`), download the vanilla server jar to `minecraft_server.<mc>.jar` (spec 0 has no `serverJarPath`; brief 21 noted the default `{ROOT}/minecraft_server.{MINECRAFT_VERSION}.jar`), SHA-1 checked, libraries, then the processors for the server side through brief 20's engine, and brief 28's marker. Start `<java> -Xms<N>M -Xmx<N>M <log4j args> -jar forge-<v>.jar nogui`.
- Late 1.12.2 (spec 0, no processors): `forge-<v>.jar` from the installer's `maven/` copy into D, the vanilla jar as `minecraft_server.1.12.2.jar`, the libraries; no processors, no marker.
- Legacy (1.7.10 to 1.12.2 build 2847), as mod-loaders-forge-legacy.md "Server": the vanilla jar saved as exactly `minecraft_server.<mc>.jar`; every library with `serverreq: true` at its maven path in D's `libraries/` (the checksums list: any match, none given means accept, as brief 22); the universal jar extracted under its `filePath` name. Start `<java> -Xms<N>M -Xmx<N>M <log4j args> -jar forge-<v>-universal.jar nogui`. The `Class-Path` inside is fixed at build time, so no file may be renamed or moved, and the library versions are the installer's, never the merged client list.
- Shapes without processors write no marker. Before each start the launcher checks that every file the install placed is there (the Forge jar, the vanilla jar, each library); one missing runs the whole install again ("Preparing Forge"). A failed install deletes what it wrote in D except `server.toml`, `eula.txt` and `world/`, as brief 28.
- Log4Shell: every server here gets brief 26's `log4j_args` for its game version unchanged: Mojang's file route for 1.7.10 to 1.16.5, the file in D and `-Dlog4j.configurationFile=<file name>` before `-jar`. servers.md's "Log4Shell on old servers" says why Forge gets the same arguments as vanilla.
- Java 8 from `jre-legacy` for every version here, as on the client: the vanilla version's component.
- Mods and memory: brief 27's copy rules and brief 28's Forge metadata rule; 4096 MB by default, capped by servers.md's free-memory rule.

## Files you OWN

- `crates/core/src/server/forge_legacy.rs` (new), its tests, fixtures under `crates/core/tests/fixtures/forge/` only if a server step needs a file briefs 21 and 22 didn't record (a legacy universal jar's manifest `Class-Path` text, never a jar)
- The `mod forge_legacy;` line in brief 26's `crates/core/src/server/mod.rs` (architecture.md: a brief registers its own modules)
- `crates/core/src/server/forge.rs`: the spec 0 and legacy arms of the dispatch only
- `crates/core/src/loader/mod.rs`: Forge's `support()` line for `Side::Server` only
- `corpus/wiki/mod-loaders-forge.md`, `corpus/wiki/mod-loaders-forge-legacy.md`, `corpus/wiki/servers.md`, `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

`crates/core/src/loader/forge/` (call `spec0.rs`, `legacy.rs` and `processors.rs`; a fix one needs is made only with a test and named in the outcome), the rest of `crates/core/src/server/`, the client launch code, the app crate (the loader choice follows `support()`), `crates/cli/` (brief 28's `--loader forge` takes these versions), `LICENSE`, `README.md`.

## What to do

1. `forge_legacy.rs`: `prepare` and `start_args` for spec 0, late 1.12.2 and the legacy format.
2. The dispatch arms in `crates/core/src/server/forge.rs` and the `support()` server line.
3. Tests: `start_args` for 1.16.5, 1.12.2 in both shapes and 1.7.10, with the log4j file argument before `-jar`; the legacy library set (`serverreq` only, jline and jna included for 1.12.2) and its checksum lists; the spec 0 processors for the server side in file order, run with a stub processor jar; the vanilla jar's exact name; a missing library sending the next start back through the install; a failed install keeping `eula.txt` and `world/`.
4. Plain words: none new; brief 28's stage and failure sentences cover these.

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass.
- [ ] Real installs, no start needed: servers prepared for Forge 1.16.5-36.2.34, 1.12.2-14.23.5.2847, 1.12.2-14.23.5.2859 and 1.7.10-10.13.4.1614, each with the files the pages name (`forge-<v>.jar` or `forge-<v>-universal.jar`, `minecraft_server.<mc>.jar`, the `serverreq` libraries) and Mojang's log4j file.
- [ ] `server start <id> --until-eula` on each, under WSL, ends at the server's own EULA exit with FML's or Forge's name in the log before it (if one doesn't, the outcome says which and why). No line here needs a server past the EULA: the builder never accepts it.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

On the Windows PC, in a dev build: make a Forge 1.12.2 server from an installation with a few mods, tick the EULA yourself, start it until `Done`, join from the matching installation, and say what felt wrong.

## Outcome (2026-12-30)

**A player can make a Forge server for any version from 1.7.10 on. No real one has been made or started:** the session this was built in
couldn't reach Mojang's or Forge's servers. Whole setups ran on Linux from made-up installers of the three shapes, with a shell script
in Java's place. The lists of real installers, recorded for briefs 21 and 22, check the start's arguments, the jar names and which
libraries a server takes. No EULA was accepted.

| Acceptance | |
|---|---|
| `cargo xtask check`, and the tests this brief lists | **no**: its last step, cargo-deny, fails on zbus 5.19.1 and zvariant 5.15.1, as before this brief. Format, clippy and every test pass, with one test at a time |
| Real installs of 1.16.5-36.2.34, 1.12.2-14.23.5.2847, 1.12.2-14.23.5.2859 and 1.7.10-10.13.4.1614 | **not checked here**, step 1 below |
| `server start <id> --until-eula` on each, with FML's or Forge's name in the log | **not checked here**, step 2 |
| The corpus lint passes | yes |

Where `piston-meta.mojang.com`, `launchermeta.mojang.com`, `piston-data.mojang.com`, `launcher.mojang.com`, `libraries.minecraft.net`
and `maven.minecraftforge.net` answer, on Linux or under WSL:

1. Make the four servers. Each command prints the server's id.

   ```sh
   cargo run -p prism-rust-cli -- server create --name "Forge 1.16.5" --version 1.16.5 --loader forge --loader-version 36.2.34
   cargo run -p prism-rust-cli -- server create --name "Forge 1.12.2 old" --version 1.12.2 --loader forge --loader-version 14.23.5.2847
   cargo run -p prism-rust-cli -- server create --name "Forge 1.12.2" --version 1.12.2 --loader forge --loader-version 14.23.5.2859
   cargo run -p prism-rust-cli -- server create --name "Forge 1.7.10" --version 1.7.10 --loader forge --loader-version 10.13.4.1614
   ```

   Each folder should hold `minecraft_server.<mc>.jar`, `forge-<v>.jar` (1.16.5 and 2859) or `forge-<v>-universal.jar` (2847 and 1.7.10),
   `libraries/` and Mojang's `log4j2_*.xml`.

2. `cargo run -p prism-rust-cli -- server start <id> --until-eula` on each. It should end at the server's EULA, with FML's or Forge's
   name in the log before it.

The brief's own owner step on the Windows PC (make a 1.12.2 server with a few mods, accept the EULA, play on it) is still open.

Differences from the brief:

- There is no function called `start_args`: the plan holds the start, as brief 28's does.
- A shape without processors has no check of its own before a start. Brief 28's install runs every time and only fetches or copies
  what is missing or wrong.
- `server/forge.rs` changed beyond its dispatch: `entry`, `lacks`, `PROFILE` and the profile's `spec` are visible to the module beside it,
  and the "can't make a server" sentence is gone.
- `loader/forge/` is unchanged. For the oldest kind, the libraries without `serverreq` are dropped from the installer's version file in
  memory, and `legacy.rs` puts the rest.
- Tests that had Forge 1.16.5 as the refused case now use NeoForge there, in the core and the app. The test of `support()` expects
  Forge on both sides, and the test of an older installer making no server is replaced by those that make one.

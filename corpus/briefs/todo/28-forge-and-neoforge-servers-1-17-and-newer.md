# Task 28: Forge and NeoForge servers, 1.17 and newer

**Depends on:** briefs 27 and 31, in `done/`.

**Builder:** Opus: it runs brief 20's installer engine on a second side, starts the server from files the processors wrote, and a failed install must leave the player's world untouched.

**Before you start:** run `brief-board guide`.

## Context

Brief 27 made Fabric and Quilt servers; briefs 20 and 31 install and play Forge 1.17 and newer and every NeoForge on the client. Forge and NeoForge have no server download: the launcher runs the installer's `server` processors with brief 20's engine, then starts the server from files those processors write. This brief covers installer spec 1 on the server side (Forge 1.17 and newer, every NeoForge, NeoForge for 1.20.1 included) and keeps brief 27's mod handling. Forge 1.7.10 to 1.16.5 servers are brief 33's; naming a mod that crashes a start is brief 34's.

Read [mod-loaders-forge.md](../../wiki/mod-loaders-forge.md) ("Server steps", traps) and [servers.md](../../wiki/servers.md) ("Servers with a loader", "Log4Shell on old servers"). Briefs 20 (the processor engine, the `side` value, the token rule, the marker, the installer kept in `libraries/`), 26 (`process.rs`, `log4j_args`), 27 (`crates/core/src/server/loaders.rs`, `crates/core/src/server/mods.rs`) and 31 (the client `support()` lines) define what this one calls. Outside source, for behaviour only: the Forge installer's `ServerInstall.java` (branch 2.0).

## Decisions

- Shape detection is brief 20's, by keys, never by version, called with `side = server`. A spec 0 or legacy installer on the server side answers "This Forge version can't make a server in this version of Prism Rust yet." until brief 33.
- `support()` (brief 16): on `Side::Server`, Forge answers `Yes` for game versions released at or after 1.17, NeoForge for 1.20.1 and newer: the lines brief 31 drew for the client. Brief 33 lowers Forge's server line.
- The installer jar is the one brief 20 stores in the data folder's `libraries/`; download it there if absent. Each server installs from it into its own folder, so two servers share the download only.
- Server folder D is `ROOT` and `libraries/` is D's. If `path` is set, extract `maven/<path>` from the installer to D under its file name. Download the vanilla server jar to `serverJarPath` (tokens filled: `{LIBRARY_DIR}`, `{MINECRAFT_VERSION}`; when absent `{ROOT}/minecraft_server.{MINECRAFT_VERSION}.jar`), SHA-1 checked against `downloads.server.sha1`. Libraries, then the `server` processors through brief 20's engine with `M` the server jar and `R` = D, run by the vanilla version's Java runtime (brief 06), never the script `run.sh`. `DOWNLOAD_MOJMAPS` failing offline says "This Forge version needs a network connection to finish setting up the server."
- Start: `<java> @user_jvm_args.txt @<args file> nogui`, cwd D, argv array only. The args file's path is the `--to` argument of the `EXTRACT_FILES` processor whose source is `data/unix_args.txt` (`data/win_args.txt` on Windows), after brief 20's token fill, relative to D. No glob: NeoForge for 1.20.1 is the artifact `net.neoforged:forge` and writes `libraries/net/neoforged/forge/1.20.1-47.1.106/unix_args.txt`, and a server whose loader version changed can hold two such files. No such processor in the profile: Corrupted.
- `user_jvm_args.txt`: the installer's file is kept; the launcher writes only its own lines, between `# prism-rust` markers, before every start: `-Xms<N>M -Xmx<N>M`, then brief 26's `log4j_args` for the game version, unchanged (`-Dlog4j2.formatMsgNoLookups=true` for 1.17 to 1.18, nothing from 1.18.1). servers.md's "Log4Shell on old servers" says why Forge and NeoForge get the same arguments as vanilla. Forge 26.x flags need the Java 25 runtime and get it because the server uses the vanilla version's component.
- Done marker, as brief 20: `processors-server.toml` in D recording the installer's SHA-1 and the files made; the next start checks it and runs a missing or changed install again before the server starts ("Preparing Forge"). A failed install deletes everything it wrote in D except `server.toml`, `eula.txt` and `world/`.
- Mods: brief 27's copy from an installation and from a `.mrpack`, with Forge's metadata for the "can this run on a server" fallback treated as advisory: `mods.toml` `side` hints are not trusted, so a Forge jar Modrinth doesn't know is "included with a note". The accepted loader names come from brief 16's `accepted_mod_loaders()` (a NeoForge 1.20.1 server also takes `forge` mods). Memory: brief 27's 4096 MB default for a loader server, capped by servers.md's free-memory rule.
- The server's ready line and commands are vanilla's; Forge's `Done` text matches. A modded start may take minutes: the stop wait is 120 seconds for modded servers, the SIGTERM and kill ladder after it as brief 26.
- No Forge support link here; brief 31's "Support Forge" stays by the loader choice.

## Files you OWN

- `crates/core/src/server/forge.rs` (new), its tests, fixtures under `crates/core/tests/fixtures/forge/` only if a server step needs a file brief 20 didn't record (the `EXTRACT_FILES` lines)
- The `mod forge;` line in brief 26's `crates/core/src/server/mod.rs` (architecture.md: a brief registers its own modules)
- `crates/core/src/server/loaders.rs`, `process.rs`, `mods.rs`: the Forge and NeoForge arms only (a `match` on `LoaderKind`)
- `crates/core/src/loader/mod.rs`: the Forge and NeoForge arms of `support()` for `Side::Server` only. `crates/core/src/loader/forge/processors.rs`: only if the engine's `side` argument needs a function made public, with the smallest edit, named in the outcome
- `crates/app/src/screens/servers.rs` (the two loaders in the choice, the "Preparing Forge" stage), this brief's sentences in `crates/app/src/messages.rs`
- In `crates/cli/src/cmd/server.rs`: `--loader forge|neoforge` on `server create`
- `corpus/wiki/servers.md`, `corpus/wiki/mod-loaders-forge.md`, `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

`crates/core/src/loader/` apart from the lines above, the client launch code, `crates/core/src/installation/`, `crates/core/src/server/forge_legacy.rs` (33), `LICENSE`, `README.md`.

## What to do

1. `crates/core/src/server/forge.rs`: `prepare_forge_server(server, installer) -> job`, `start_args(server, os) -> Vec<String>` for spec 1, and the dispatch by shape that brief 33 fills in.
2. Wire it behind `LoaderKind::{Forge, NeoForge}` in brief 27's prepare and start functions; the `support()` server arms.
3. Tests: `start_args` for Forge 1.20.1, Forge 26.4.1, NeoForge 21.1 and NeoForge 1.20.1-47.1.106 (the args file's path taken from `EXTRACT_FILES`, `win_args.txt` on Windows); a profile without that processor refused as Corrupted; a processor run with a stub processor jar built in the test that writes `unix_args.txt`; the marker re-run when a file is missing; a failed processor cleaning up but keeping `eula.txt` and `world/`; `user_jvm_args.txt` rewritten between our markers while the installer's lines stay, with the log4j flag for 1.17.1 and 1.18 and none for 1.18.1 and newer; a spec 0 installer refused with the "can't make a server" sentence.
4. Plain words: "Preparing Forge" and "Preparing NeoForge" as stages; failure "The <loader> server could not be set up. <reason>. Nothing was changed in your world."

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass.
- [ ] Real installs, no start needed: servers prepared for Forge 1.20.1, NeoForge 21.1 and NeoForge 1.20.1-47.1.106, each with its args file at the path `EXTRACT_FILES` names; the Forge 1.20.1 install is repeated and the marker makes the second run do nothing.
- [ ] `server start <id> --until-eula` on each, under WSL, ends at the server's own EULA exit with the loader's name in the log. No line here needs a server past the EULA: the builder never accepts it, and `Done` is the owner's step below.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

On the Windows PC, in a dev build: make a Forge 1.20.1 server and a NeoForge 21.1 server from installations with mods, tick the EULA yourself, start each until `Done`, join from the matching installation, and say what felt wrong.

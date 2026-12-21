# Task 28: Forge and NeoForge servers

**Depends on:** briefs 22 and 27, in `done/`.

**Builder:** Opus: it runs the installer engine of brief 20 on a second side and covers three installer shapes, with failure leaving a half-built server.

**Before you start:** run `brief-board guide`.

## Context

Brief 27 made Fabric and Quilt servers. Forge and NeoForge have no server download: the launcher runs the installer's `server` processors with brief 20's engine, then starts the server from files those processors write. This brief covers all three installer shapes (spec 1 for Forge 1.17 and newer and NeoForge, spec 0 for 1.13 to 1.16.5, the legacy format for 1.7.10 to 1.12.2) and keeps brief 27's mod handling.

Read [mod-loaders-forge.md](../../wiki/mod-loaders-forge.md) ("Server steps", traps), [mod-loaders-forge-legacy.md](../../wiki/mod-loaders-forge-legacy.md) ("Server") and [servers.md](../../wiki/servers.md). Briefs 20 (the processor engine, the `side` value, the marker file, the installer kept in `libraries/`), 21, 22 (`legacy.rs`, the key-based shape detection) and 27 (`server/mods.rs`, crash reader) define what this one calls. Outside source, for behaviour only: the Forge installer's `ServerInstall.java` (branch 2.0).

## Decisions

- Shape detection is brief 22's, by keys, never by version. This brief calls it with `side = server`; it adds no rule of its own about versions. The loader's `support()` answer (brief 16) still gates the choice; an installation for a version the loader can't install shows no server option either.
- The installer jar is the one brief 20 stores in the data folder's `libraries/`; download it there if absent. Each server installs from it into its own folder, so two servers share the download only.
- Spec 1 (Forge 1.17+, NeoForge): server folder D is `ROOT` and `libraries/` is D's. If `path` is set, extract `maven/<path>` from the installer to D under its file name. Download the vanilla server jar to `serverJarPath` (tokens filled: `{LIBRARY_DIR}`, `{MINECRAFT_VERSION}`; when absent `{ROOT}/minecraft_server.{MINECRAFT_VERSION}.jar`), SHA-1 checked against `downloads.server.sha1`. Libraries, then the `server` processors through brief 20's engine with `M` the server jar and `R` = D, run by the vanilla version's Java runtime (brief 06), never the script `run.sh`. `DOWNLOAD_MOJMAPS` failing offline says "This Forge version needs a network connection to finish setting up the server."
- Start, spec 1: `<java> @user_jvm_args.txt @libraries/<group path>/<artifact>/<version>/unix_args.txt nogui` (`win_args.txt` on Windows), cwd D, argv array only; the argfile path is read from the files the processors wrote (a glob for `unix_args.txt` under `libraries/net/minecraftforge/forge/` or `libraries/net/neoforged/neoforge/`, exactly one match, else Corrupted). Memory is written into `user_jvm_args.txt` as `-Xms<N>M -Xmx<N>M` by the launcher before every start (the installer's file is kept, our lines replace only ours between `# prism-rust` markers). Forge 26.x flags in that file need the Java 25 runtime and get it because the server uses the vanilla version's component.
- Spec 0 (1.13 to 1.16.5): extract `path` to D (`forge-<v>.jar`), the vanilla jar to `minecraft_server.<v>.jar`, processors for the server side, start `<java> -jar forge-<v>.jar nogui`; `-Xmx` goes on the command line.
- Legacy (1.7.10 to 1.12.2): following mod-loaders-forge-legacy.md "Server": the vanilla jar saved as exactly `minecraft_server.<mc>.jar`; every library with `serverreq: true` at its maven path in D's `libraries/` (checksums list: any match, as brief 22); the universal jar extracted under its `filePath` name; late 1.12.2 builds (spec 0, no processors) put `forge-<v>.jar` in D. Start `java -jar forge-<v>-universal.jar nogui` (the Class-Path inside is fixed at build time, so no file may be renamed or moved: a repair re-runs the whole install). Java 8 comes from `jre-legacy` as for the client.
- Done marker, as brief 20: `processors-server.toml` in D recording the installer's SHA-1 and the files made; the next start checks it and re-runs a missing or changed install before the server starts ("Preparing Forge"). A failed install deletes everything it wrote in D except `server.toml`, `eula.txt` and `world/`.
- Log4Shell: brief 26's `log4j_args` applies to the vanilla game versions the same way; legacy servers use the log4j file route. Forge 1.17 and newer ship their own patched log4j.
- Mods: brief 27's copy from an installation and from a `.mrpack`, with Forge's metadata for the "can this run on a server" fallback treated as advisory: `mods.toml` `side` hints are not trusted, so a Forge jar Modrinth doesn't know is "included with a note". The accepted loader names come from brief 16's `accepted_mod_loaders()` (a NeoForge 1.20.1 server also takes `forge` mods).
- Client-only crash on Forge: add the patterns `invalid dist DEDICATED_SERVER`, `Attempted to load class net/minecraft/client/...` and `ClassNotFoundException`/`NoClassDefFoundError` naming `net.minecraft.client` (also in the FML "Mod file ..." lines) to brief 27's reader, naming the jar through the mod id in `mods.toml`/`neoforge.mods.toml` (brief 17's `jar_meta`) or `mcmod.info`. Same two buttons.
- The server's ready line and commands are vanilla's; Forge's `Done` text matches. A modded start may take minutes: the stop wait is 120 seconds for modded servers, the SIGTERM and kill ladder after it as brief 26.
- No Forge support link here; brief 20's "Support Forge" link stays by the loader choice.

## Files you OWN

- `crates/core/src/server/forge.rs` (new), its tests, fixtures under `crates/core/tests/fixtures/forge/` only if a server step needs a file brief 20 or 22 didn't record (the `EXTRACT_FILES` output names, a legacy manifest `Class-Path` text)
- `crates/core/src/server/loaders.rs`, `process.rs`, `mods.rs`: the Forge arms only (a `match` on `LoaderKind`)
- `crates/core/src/loader/forge/processors.rs`: only if the engine's `side` argument needs a function made public, with the smallest edit, named in the outcome
- `crates/app/src/screens/servers.rs` (the two loaders in the choice, "Preparing Forge" stage), this brief's sentences in `crates/app/src/messages.rs`
- In `crates/cli/src/`: `--loader forge|neoforge` on `server create`
- `corpus/wiki/servers.md`, `corpus/wiki/mod-loaders-forge.md`, `corpus/wiki/mod-loaders-forge-legacy.md`, `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

`crates/core/src/loader/` apart from the line above, the client launch code, `crates/core/src/installation/`, `LICENSE`, `README.md`.

## What to do

1. `server/forge.rs`: `prepare_forge_server(server, installer) -> job`, `start_args(server, os) -> Vec<String>` per shape.
2. Wire the three shapes behind `LoaderKind::{Forge, NeoForge}` in brief 27's `prepare` and start functions.
3. Tests: `start_args` for Forge 1.20.1, Forge 26.4.1, NeoForge 21.1 (argfile path found by glob, Windows uses `win_args.txt`), 1.16.5 and 1.12.2 (both formats) and 1.7.10; a processor run with a stub processor jar built in the test that writes `unix_args.txt`; the marker re-run when a file is missing; a failed processor cleaning up but keeping `eula.txt` and `world/`; `user_jvm_args.txt` rewritten between our markers while the installer's lines stay; a legacy library set with `serverreq` only.
4. Plain words: "Preparing Forge" and "Preparing NeoForge" as stages; failure "The <loader> server could not be set up. <reason>. Nothing was changed in your world."

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass.
- [ ] Real installs, no start needed: servers prepared for Forge 1.20.1, NeoForge 21.1, Forge 1.16.5 and Forge 1.12.2, each with the files the page names (`unix_args.txt`, `forge-<v>.jar`, `forge-<v>-universal.jar`); the Forge 1.20.1 install is repeated and the marker makes the second run do nothing.
- [ ] Start under WSL with a scratch folder only: each reaches the EULA exit with the loader's name in the log (never `eula=true` by the builder). With the owner's own click (an owner step on Windows), Forge 1.20.1 and NeoForge 21.1 reach `Done`.
- [ ] A client-only mod in a Forge server's `mods/` crashes the start and the message names its jar.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

On the Windows PC, in a dev build: make a Forge server and a NeoForge server from installations with mods, accept the EULA yourself, start each, join from the matching installation, and say what felt wrong.

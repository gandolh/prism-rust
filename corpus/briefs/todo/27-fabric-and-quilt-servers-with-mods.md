# Task 27: Fabric and Quilt servers with mods

**Depends on:** briefs 19 and 26, in `done/`.

**Builder:** Opus: it decides which mods may run on a server from three kinds of evidence, and reads crash logs to name a culprit.

**Before you start:** run `brief-board guide`.

## Context

Brief 26 runs a vanilla server. Most friends who play together want mods: this brief lets the player pick Fabric or Quilt for a server, fill it with mods from an installation or from a `.mrpack`, and recover when a client-only mod crashes the start. Forge and NeoForge servers are brief 28.

Read [servers.md](../../wiki/servers.md) ("Servers with a loader", "Mods on a server", traps), [mod-loaders.md](../../wiki/mod-loaders.md) ("Server side: Fabric and Quilt"), [mod-platforms.md](../../wiki/mod-platforms.md) (Modrinth `environment`, `.mrpack` `env`, `server-overrides/`) and [mod-files.md](../../wiki/mod-files.md) (`.disabled`). Briefs 16 (loader components, `accepted_mod_loaders()`, `fabric_like.rs`), 17 (jar metadata, `.disabled`), 18 (the Modrinth client, `version_files`), 19 (`.mrpack` reading) and 26 (the server store, `process.rs`, `log4j_args`) define what this one calls. In Prism, `launcher/modplatform/modrinth/ModrinthInstanceCreationTask.cpp` shows how `env` is read; Prism builds no servers.

## Decisions

- A server's components get a loader after `net.minecraft`, with brief 16's uids and `LoaderKind`; one loader per server. Support is brief 16's `loader::support()`; Forge and NeoForge answer through it until brief 28.
- Fabric: download `https://meta.fabricmc.net/v2/versions/loader/<game>/<loader>/<installer>/server/jar` as `fabric-server-launch.jar` (installer version: the newest stable from `/versions/installer`, through the metadata cache). Place the vanilla server jar, SHA-1 checked, at `.fabric/server/<game>-server.jar` before the first start so the launcher does the download, and start `-jar fabric-server-launch.jar nogui`. Loader 0.12 or newer is required; an older one is refused with the loader's own sentence from brief 16.
- Quilt: no ready jar. Fetch `/versions/loader/<game>/<loader>/server/json`, download its libraries (brief 16's maven-name rule and hashes), write `quilt-server-launch.jar` (a zip holding only `META-INF/MANIFEST.MF` with `Main-Class` = `launcherMainClass` and `Class-Path` the libraries relative to the jar; manifest lines wrap at 72 bytes with a one-space continuation), put the vanilla jar at `server.jar`, start `-jar quilt-server-launch.jar nogui`.
- The Log4Shell arguments from brief 26's `log4j_args` apply to a loader server of the same game version. Memory comes from the server's `memory_mb`.
- A server from an installation: a new server with the installation's game version and loader, copying `mods/` entries that may run on a server. Order of evidence for each jar: (1) Modrinth by SHA-512 through brief 18's `version_files`, using the version's `environment` (servers.md: leave out `client_only`, `singleplayer_only`, `client_only_server_optional`; keep every other value) or the older `server_side` `unsupported`; (2) else the jar's own metadata, Fabric `environment` `client` leaves it out, anything else keeps it; (3) else included, with a note in the result "Prism Rust couldn't tell if <file> works on a server". Switched-off jars (`.disabled`) are not copied. Nothing is moved: copies only, through a temp file in the server's `mods/` and a rename.
- The same applies when the installation's game folder holds mods that do not fit the loader: they are left out with the same wording as brief 17's "doesn't fit".
- A server from a `.mrpack`: reuse brief 19's `read_index` and path checks. Take files whose `env.server` is not `unsupported` (no `env` means both), then `overrides/`, then `server-overrides/` on top into the server folder (not the game folder), with brief 19's path rules and size guard. Optional files are listed unticked. The pack's loader goes through `loader::support()` before anything downloads. A pack's `config/` and `mods/` land in the server folder; `options.txt` and other client-only override files are left in place (they are harmless).
- Client and server must match: the server screen shows its loader and loader version, and a join from the launcher (brief 26) offers only installations with the same game version, loader and loader version; otherwise "Make an installation that matches this server" copies the server's mods that have a client side from the server folder.
- Start crash on a client-only mod: when a loader server exits non-zero within 120 seconds of starting, scan the last 300 lines of the console and the newest `crash-reports/crash-*.txt` for (`ClassNotFoundException` or `NoClassDefFoundError` naming `net.minecraft.client`, a mixin `Mixin apply failed` naming a `mods/` file, `Mod <id> ... requires` lines of Fabric Loader, `Could not execute entrypoint stage 'client'`). Map a mod id to a jar through brief 17's `jar_meta`. Show "<Mod name> (<file>) is made for the game window, not for a server." with buttons "Switch it off" (brief 17's `.disabled` rename) and "Leave it". The start is not retried on its own. When the log names no mod, show the last console lines and say so.
- The server's Mods view is brief 17's folder code pointed at the server's `mods/` (list, switch, remove, add from file) with the "may run on a server" note per jar. No Modrinth search for servers in this brief; installing by name belongs to a later brief.
- CurseForge packs for servers wait for brief 25; a `serverPackFileId` stays ignored.

## Files you OWN

- `crates/core/src/server/loaders.rs` (loader servers), `crates/core/src/server/mods.rs` (side detection, copying from an installation, from a pack, the crash reader), their tests, fixtures under `crates/core/tests/fixtures/server/` (a Quilt server JSON and a Fabric installer list, recorded through `xtask/src/fixtures.rs`; crash logs written by hand as text)
- `crates/core/src/server/model.rs` and `process.rs`: the loader fields and the start arguments only
- `crates/core/src/modplatform/modrinth/mrpack.rs`: only to make a reader or path check `pub(crate)` if brief 19 left it private, with the smallest edit, named in the outcome
- `crates/app/src/screens/servers.rs` and its drawing in the toolkit glue (loader choice, "From an installation", "From a modpack file", the Mods view, the crash message), this brief's sentences in `crates/app/src/messages.rs`
- In `crates/cli/src/`: `server create --loader`, `server from-installation <id>`, `server from-pack <file>`, `server mods <id> list|disable|enable`
- `corpus/wiki/servers.md`, `corpus/wiki/mod-loaders.md`, `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

`crates/core/src/loader/` (call it), `crates/core/src/mods/` beyond calling it, `crates/core/src/installation/`, other screens, `LICENSE`, `README.md`.

## What to do

1. `loaders.rs`: `prepare_fabric_server` and `prepare_quilt_server` as jobs (download, place, verify), and the start arguments.
2. `mods.rs`: `server_side(jar, modrinth_answer) -> Side { Yes, No, Unknown }`, `copy_from_installation`, `copy_from_pack`, `explain_crash(log, mods) -> Option<CrashCause>`.
3. The screen additions and the dev CLI commands.
4. Tests: the Quilt launch jar's manifest (a line over 72 bytes wraps; the `Class-Path` entries are relative); each `environment` value; an installation with four mods (Modrinth client-only, Modrinth both, unknown with `environment: client` in its Fabric metadata, unknown with nothing) giving the right copies and notes; a pack with `env.server` `unsupported`, `overrides/` then `server-overrides/` winning, a path escape rejected; crash logs for each pattern naming the right file, and one naming nothing.
5. Plain words as above; nothing else is new. A loader that answers `NotYet`: "This version of Prism Rust can't make <loader> servers for <game version> yet."

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass.
- [ ] Real downloads: a Fabric 1.21.1 server and a Quilt 1.21.1 server are prepared and every hash checks. Started under WSL in a scratch folder, each stops at the EULA exit with the loader's name in its first log lines; the builder never writes `eula=true` (the owner's click is an owner step).
- [ ] A server made from a real Fabric installation with Fabric API and one client-only mod (name it) leaves the client-only one out and says why; the server reaches `Done` on Windows through brief 04's route with the owner's EULA click (owner step).
- [ ] Putting a client-only jar into a Fabric server's `mods/` crashes the start, and the message names that jar.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

On the Windows PC, in a dev build: make a Fabric server from an installation with mods, start it with your EULA click, join it from the matching installation, and say what felt wrong.

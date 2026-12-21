# Task 34: When a modded server won't start

**Depends on:** briefs 27 and 33, in `done/`.

**Builder:** Sonnet: narrow work over brief 26's console and brief 17's jar reader, with every pattern and sentence listed below.

**Before you start:** run `brief-board guide`.

## Context

Briefs 27, 28 and 33 make Fabric, Quilt, Forge and NeoForge servers and leave out mods made only for the game window, but a client-only mod can still slip in: Modrinth didn't know it, its metadata said nothing, or the player added it by hand. It then crashes the start, and brief 26 shows only "The server stopped unexpectedly" with the last console lines. This brief reads the crash, names the mod and its file, and offers to switch it off, for all four loaders.

Read [servers.md](../../wiki/servers.md) ("Mods on a server", "Ready, players, stop"), [mod-files.md](../../wiki/mod-files.md) (`.disabled`) and the outcomes of briefs 27, 28 and 33 in `corpus/briefs/done/`. Briefs 17 (`jar_meta`, the `.disabled` rename), 26 (the console ring, exit classification) and 27 (the server's Mods view) define what this one calls.

## Decisions

- When: a server with a loader exits non-zero before its ready line, or within 120 seconds of starting. Then scan the last 300 lines of brief 26's console ring and the newest `crash-reports/crash-*.txt` newer than the start.
- Patterns, Fabric and Quilt: `ClassNotFoundException` or `NoClassDefFoundError` naming `net.minecraft.client`; `Mixin apply failed` naming a `mods/` file; Fabric Loader's `Mod <id> ... requires` lines; `Could not execute entrypoint stage 'client'`. Forge and NeoForge: `invalid dist DEDICATED_SERVER`; `Attempted to load class net/minecraft/client/...`; `ClassNotFoundException` or `NoClassDefFoundError` naming `net.minecraft.client`, also inside FML's `Mod file ...` lines.
- A mod id maps to its jar through brief 17's `jar_meta` over the server's `mods/` (`fabric.mod.json`, `quilt.mod.json`, `mods.toml`, `neoforge.mods.toml`, `mcmod.info`); a file name in the line maps directly.
- `explain_crash(lines, crash_report, mods) -> Option<CrashCause { mod_name, file, pattern }>` in `crates/core/src/server/crash.rs`, pure and with no file access, so tests feed it text. The first pattern that names a mod wins.
- The message: "<Mod name> (<file>) is made for the game window, not for a server." with "Switch it off" (brief 17's `.disabled` rename through brief 27's server Mods view code) and "Leave it". The start is not retried on its own. When the log names no mod: "The server stopped while loading mods, and the log doesn't say which one. Its last lines are below." with brief 26's lines.
- The dev CLI's `server start` prints the same sentence and the file, and exits 1.

## Files you OWN

- `crates/core/src/server/crash.rs` (new), its tests, hand-written crash logs under `crates/core/tests/fixtures/server/crash/` (text only; real lines the builder captures go here too)
- The `mod crash;` line in brief 26's `crates/core/src/server/mod.rs` (architecture.md: a brief registers its own modules); `crates/core/src/server/process.rs`: the call to `explain_crash` on a loader server's early exit only
- `crates/app/src/screens/servers.rs` (the crash message and its two buttons), this brief's sentences in `crates/app/src/messages.rs`
- `crates/cli/src/cmd/server.rs`: printing the cause only
- `corpus/wiki/servers.md` (the patterns as checked), `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

`crates/core/src/mods/` (call it), the rest of `crates/core/src/server/`, `crates/core/src/loader/`, other screens, `LICENSE`, `README.md`.

## What to do

1. `crash.rs` with the patterns and the mapping.
2. The call on an early exit, the screen message, the CLI line.
3. Tests: a fixture for each pattern naming the right file, for Fabric, Quilt, Forge and NeoForge; the mapping through each metadata format; a log naming nothing; an exit after the ready line and after 120 seconds not scanned; a vanilla server never scanned; "Switch it off" leaving `<file>.disabled`.

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass.
- [ ] Real crashes, with the owner's Fabric 1.21.1 and Forge 1.20.1 scratch servers (owner step before the session; the builder never accepts the EULA): a client-only jar fetched from Modrinth (named in the outcome) put into each server's `mods/` crashes `server start`, and the message names that jar; after "Switch it off" (`server mods <id> disable`), the next start reaches `Done`. Try each first with `--until-eula` on a server without the EULA: if the crash already comes before the EULA exit, the outcome says so for that loader. Where no real crash can be reproduced, a hand-written crash log fixture stands in and the outcome says so.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

Before the builder session, in WSL with the dev CLI and the data folder builders use: `server create --name crash-fabric --version 1.21.1 --loader fabric` and `server create --name crash-forge --version 1.20.1 --loader forge`, then `server accept-eula <id>` for each (your own acceptance of Mojang's EULA). Give both ids to the controller.

After the build, on the Windows PC, in a dev build: put a client-only mod into a Fabric server, start it, read the message, switch the mod off, start again, and say what felt wrong.

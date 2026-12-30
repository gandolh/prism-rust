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

## Outcome (2026-12-30)

**A server with a loader that fails while loading names the mod to switch off, when its log says which. No real crash was
reproduced for any loader:** the session this was built in couldn't reach Mojang's, Forge's, NeoForge's or Modrinth's servers, and the
owner's scratch servers weren't there. Hand-written logs under `crates/core/tests/fixtures/server/crash/` stand in. No EULA was
accepted.

| Acceptance | |
|---|---|
| `cargo xtask check`, and the tests this brief lists | **no**: its last step, cargo-deny, fails on zbus and zvariant (RUSTSEC-2026-0740 and -0741), as before this brief. Format, clippy and every test pass, with one test at a time |
| Real crash, Fabric 1.21.1 | **not checked here**; written logs only |
| Real crash, Forge 1.20.1 | **not checked here**; written logs only |
| Real crash, Quilt and NeoForge (not asked for) | none; written logs only |
| Whether the crash comes before the EULA exit (`--until-eula`) | **not checked here**, for either loader |
| The corpus lint passes | yes |

The table in [servers.md](../../wiki/servers.md), "A mod that stops the server", says for each pattern whether it was read in a
loader's code, comes from this brief alone or from memory.

On Linux or under WSL, where the hosts above answer:

1. Make the servers. Each command prints the server's id.

   ```sh
   cargo run -p prism-rust-cli -- server create --name crash-fabric --version 1.21.1 --loader fabric
   cargo run -p prism-rust-cli -- server create --name crash-forge --version 1.20.1 --loader forge
   ```

2. Take a client-only jar from Modrinth for each, note the file you took, and put it in `servers/<id>/mods/` in the data folder.
   Fabric Loader skips a mod whose `fabric.mod.json` says `"environment": "client"`, so take one that doesn't say that.
3. `cargo run -p prism-rust-cli -- server start <id> --until-eula` on each. If it already fails here and names the jar, the crash
   comes before the EULA exit: write that down. Nothing is named for an exit with code 0.
4. `cargo run -p prism-rust-cli -- server accept-eula <id>` for each (your own acceptance of Mojang's EULA), then
   `cargo run -p prism-rust-cli -- server start <id>`. It should print "<name> (<file>) is made for the game window, not for a
   server." and exit 1.
5. `cargo run -p prism-rust-cli -- server mods <id> disable <file>`, then start again. It should reach `Done`.
6. If step 4 names nothing or the wrong mod, keep `logs/latest.log` and the file in `crash-reports/`: their lines belong in the
   fixtures. Look at the exit code too.

The brief's own owner step on the Windows PC (put a client-only mod into a Fabric server, start it in a dev build, read the message,
switch the mod off, start again) is still open.

Differences from the brief:

- The words are in `crates/core/src/server/crash.rs`, so the app and the dev CLI share one copy. `messages.rs` has the two buttons.
- The message with its two buttons is the Servers screen's question box, and it also stays on the page as the problem's line.
  When another question is open, only the line is shown.
- Added to the patterns: `Cannot load class ... in environment type SERVER`, `which is not present on the dedicated server`,
  `net/minecraft/class_<n>` for Fabric and Quilt, and Mixin's own `apply for mod` lines.
- A `requires` line names nobody when what is missing is the game, Java, the loader or a Fabric or Quilt module, or when a wrong
  version is there: none of that is about the game window.
- Messages logged as warnings are skipped: mods print missing client classes there on servers that go on.
- A server that exits with code 0 is not read, as the brief says, even with a crash report.
- `server/mod.rs` also re-exports the new types, and `Ended` has a new field, `crash`.

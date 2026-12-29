# Task 26: A vanilla server from the dev CLI

**Depends on:** brief 10, in `done/`.

**Builder:** Opus: it spawns and kills long-lived processes on two operating systems, handles a licence the player must accept themselves, and writes the files every later server brief reads.

**Before you start:** run `brief-board guide`.

## Context

After brief 10 the player has installations. This brief lays down local servers in core and drives them from the dev CLI: create a vanilla server, record the owner's own acceptance of Mojang's EULA, edit its properties, start it in the foreground with its console on the terminal, and stop it cleanly. The Servers screen, joining and the LAN address are brief 32's; loaders, crashes and players come in briefs 27 to 29, 33 and 34. Everything here is vanilla and uses the whitelist's safe default.

[servers.md](../../wiki/servers.md) is the spec: read all of it (jar, EULA, properties, starting, ready and stop, console, Log4Shell, traps). Also [java-runtime.md](../../wiki/java-runtime.md), [engineering.md](../../wiki/engineering.md) (processes, pipes, zombies, console windows) and [architecture.md](../../wiki/architecture.md) (`servers/<id>/server.toml`). Prism runs no servers ([prism-reference.md](../../wiki/prism-reference.md)).

## Decisions

- A server is `servers/<id>/server.toml` with its files beside it; `<id>` is 8 hex characters as for installations (brief 10); the player's title lives in the file. TOML: `format_version = 1`, `name`, `[[components]]` (only `net.minecraft` here, brief 27 adds loaders), `memory_mb` (absent: 2048), `port`, `pending_op` (absent by default). Same store rules as brief 10 (atomic write, `.bak`, lenient parse, unknown keys kept, one writer).
- Versions offered: the releases brief 03's `ManifestEntry::support()` calls `VersionSupport::Playable` (snapshots on request), whose JSON has `downloads.server`. The server jar is downloaded from that URL with brief 02's engine and its SHA-1 checked, then stored as `server.jar` in the server folder. The Java runtime is `java::ensure` (brief 06), the `java` binary, never `javaw`.
- Mojang's EULA is the player's to accept, never the code's and never a builder's (servers.md, trap 7). `eula.rs` writes `eula=true` only from `accept_eula(server)`, which the dev CLI's `server accept-eula <id>` calls after printing Mojang's link (`https://aka.ms/MinecraftEULA`), and brief 32's tick calls later. Nothing else writes it. It reads `eula.txt` as the server does, with the rules of `properties.rs`: the last `eula` line wins, `=`, `:` or a space separates, and `true` counts in any case, so a file the player edited by hand works. A server without it never spawns: "Accept Mojang's EULA to start this server." Builders never run `accept-eula`; the owner types it.
- First run: run `java -jar server.jar --initSettings nogui` when the version supports it (try it; on a non-zero exit with no `server.properties`, run once and expect the EULA exit), so properties can be edited before the first real start. Record which versions needed the fallback in servers.md.
- Properties: `server.properties` is parsed as Java properties (escapes `\:` and `\=`, comments and unknown keys kept in order). Written only while the server is stopped. The keys exposed are servers.md's table: `motd`, `gamemode`, `difficulty`, `max-players`, `server-port`, `online-mode`, `level-seed`, `view-distance`, `simulation-distance`. `pvp`: `set_pvp(server, bool)` writes `pvp=` for 1.21.8 and older and sends `gamerule pvp <bool>` while running on newer ones. `white-list=true` is written at creation.
- Operator: `server create --op <name>` (and later brief 32's "Make me an operator") stores `pending_op = "<name>"` in `server.toml`, the name checked as 3 to 16 letters, digits or `_`. At the first ready of the next start, `op <name>` goes to the console; `pending_op` is cleared when the server answers `Made <name> a server operator` or `Nothing changed.` (already one). This brief never writes `ops.json`: the running server resolves the name itself, and brief 29 owns the player files.
- Online mode: `online-mode` stays true. Turning it off prints the warning "Anyone who can reach this computer can join under any name, including yours as an operator. Only use this to test." It is also how a dev build's offline profile joins a server before brief 15.
- Ports: before every start bind a `TcpListener` to the port; if taken, the start fails with the next free port in the error ("Port 25565 is already in use. Port 25566 is free: set server-port to it and start again."). Brief 32's screen turns that into a button.
- Start: argv `<java> -Xms<N>M -Xmx<N>M <log4j args> -jar server.jar nogui`, cwd the server folder, stdin, stdout and stderr piped, `CREATE_NO_WINDOW` on Windows, brief 07's environment strip. Spawned with `process-wrap` (job object on Windows, process group on Unix), so the terminal's Ctrl-C reaches only the CLI, never the server. Stdout and stderr are drained continuously.
- Log4Shell: `log4j_args(game_version, release_time) -> Log4jFix` in `crates/core/src/server/process.rs` returns, per servers.md's "Log4Shell on old servers" (versions, flags, file URLs and their SHA-1 are there), either nothing, the `-Dlog4j2.formatMsgNoLookups=true` flag, or Mojang's configuration file (downloaded into the server folder with brief 02's engine, SHA-1 checked) with `-Dlog4j.configurationFile=<file name>`. Keyed by `releaseTime`, never by version string. Briefs 27, 28 and 33 call it unchanged.
- Console: `crates/core/src/server/console.rs` keeps the last 2,000 lines in memory (a ring), and checks each command: any text holding `\n` or `\r` is refused ("A command can't contain a line break."), a leading `/` is dropped, one line per command. Commands while stopped are refused, never queued. The log file `logs/latest.log` is the server's own.
- Ready: the line matching `Done (` ... `)! For help, type "help"` moves Starting to Running. Stop: write `stop`, wait 30 seconds, then SIGTERM on Linux, then the job-object or process-tree kill. A non-zero exit or a `crash-reports` file newer than the start is "The server stopped unexpectedly", with the last console lines and the crash report's path; `OutOfMemoryError` says "The server ran out of memory. Give it more memory and start it again." `server::stop_all()` stops every server this process started, with the same ladder; brief 32's app calls it on exit.
- Dev CLI (`crates/cli/src/cmd/server.rs`): `server create --name <title> --version <v> [--memory <MB>] [--port <p>] [--op <name>] [--snapshots]`, `server list`, `server accept-eula <id>`, `server properties <id> [key=value ...]` (prints them, or sets them while stopped), `server delete <id>`, and `server start <id>`. `start` runs in the foreground like brief 07's `launch` and holds the data lock: it prints the console as it comes, forwards each line typed on its own stdin as a command (the console's rules), and on Ctrl-C, or EOF on stdin, sends `stop` and runs the stop ladder. `--send <line>` (repeatable) is sent after ready, in order; `--stop-after <s>` sends `stop` that many seconds after ready, and stdin is then ignored, so unattended checks run with no terminal. A hidden `--until-eula` starts a server whose EULA isn't accepted and ends at the server's own EULA exit, exit code 0 when that line appeared: builders check a jar and its loader that way without accepting. There is no separate `stop` or `console` command: a second CLI process can't reach the server's stdin, and brief 01's lock refuses it anyway. Exit 0 on a clean stop, 1 otherwise.
- Tests use a stub server process, never a real one: a small `sh` script built in the test (`#[cfg(unix)]`) that prints the vanilla startup lines and `Done (0.5s)! For help, type "help"`, echoes each stdin line (and `Made <name> a server operator` for `op <name>`), writes nothing else, and exits 0 on `stop`; a variant that ignores `stop` for the forced path; a variant that prints the EULA line and exits. The Windows job-object path runs through `cargo xtask win test -p prism-rust-core` with a `.cmd` stub.

## Files you OWN

- `crates/core/src/server/` (`mod.rs`, `model.rs`, `store.rs`, `properties.rs`, `eula.rs`, `process.rs`, `console.rs`), their tests, recorded fixtures under `crates/core/tests/fixtures/server/` (a `server.properties`, two version JSON `downloads.server` entries), the stub scripts
- The `mod server;` line in `crates/core/src/lib.rs`, and `process-wrap` in `crates/core/Cargo.toml`, the workspace `Cargo.toml` and `Cargo.lock` if absent (architecture.md: a brief registers its own modules and dependencies)
- `crates/core/src/endpoints.rs`: any host missing
- `crates/cli/src/cmd/server.rs` and its line in `crates/cli/src/main.rs`, this brief's sentences in `crates/cli/src/messages.rs` (brief 32 takes them into the app)
- `corpus/wiki/servers.md` (what the verify steps found), `corpus/wiki/architecture.md` (`server.toml` as built), `corpus/wiki/engineering.md` (the `process-wrap` row, only if its version changed), `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

`crates/core/src/installation/` and `crates/core/src/java/` (call them), `crates/core/src/launch/` (joining is brief 32's), the app crate (brief 32), `LICENSE`, `README.md`.

## What to do

1. Model, store, `properties.rs` (round trip keeps unknown keys and comments), `eula.rs`.
2. Create as a job: download the jar, ensure Java, fetch the log4j file if needed, `--initSettings`, write properties (`white-list=true`) and `pending_op` if given. `eula.txt` stays as the server wrote it.
3. `process.rs`: the port and EULA checks, start with `log4j_args`, ready detection, `pending_op`, the stop ladder, exit and crash classification, `stop_all`. `console.rs`.
4. The dev CLI as decided.
5. Plain words, besides the ones above (errors use brief 01's kinds with this context, no new `ErrorKind`):
   - "Minecraft <v> has no server download."
   - "The server isn't running, so it can't take commands."
   - "Stop the server before changing its settings."
   - "Names are 3 to 16 letters, digits or underscores."
6. Tests: properties round trip with `\:` and comments; after create, `eula.txt` is absent or holds `eula=false`, never `eula=true` before `accept_eula`; `eula = TRUE` and `eula:true` read as accepted, `eula=true` followed by `eula=false` and `#eula=true` as not; a start without it refused before any spawn; stub start to ready, command echo, a command with `\n` refused, a leading `/` dropped, `--send` lines sent after ready in order; `pending_op` sent at the first ready and cleared on the answer; stop, the forced path, EOF and `--stop-after`; `--until-eula` passing on the EULA stub; a port in use and the next free port; `log4j_args` for 1.7.10, 1.12.2, 1.16.5, 1.17, 1.18, 1.18.1 and 26.4.1; the Windows `.cmd` stub killed through its job object.

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass, the Windows ones through `cargo xtask win test -p prism-rust-core`.
- [ ] A real vanilla 1.21.1 server jar downloads and its SHA-1 matches; `prism-rust-cli server create` ends with `server.properties` holding `white-list=true`, and `eula.txt` absent or holding `eula=false`; it never holds `eula=true` unless the owner ran `server accept-eula`.
- [ ] `prism-rust-cli server start <id>` on that server refuses with "Accept Mojang's EULA to start this server." and leaves no java process; `--until-eula` ends at the server's own EULA line with exit 0.
- [ ] A real 1.16.5 jar downloads together with Mojang's log4j file; both SHA-1 match, and the argv built holds `-Dlog4j.configurationFile=`.
- [ ] Owner step: the first real start, after the owner's own `server accept-eula`, reaches `Done`; `--send list` gets the server's answer; Ctrl-C stops it with exit 0. In WSL, and on Windows through brief 04's route.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

After the build, in WSL, with the dev CLI and the data folder builders use: `server create --name eula-scratch --version 1.21.1`, then `server accept-eula <id>` (your own acceptance of Mojang's EULA), then `server start <id>`; wait for `Done`, type `list`, press Ctrl-C. Keep this server and give its id to the controller: briefs 32 and 29 use it. Then do the same on the Windows PC with the Windows build (brief 04's route), and say what felt wrong.

## Outcome (2026-12-29)

**The dev CLI makes a vanilla server and runs it with its console on the terminal.** Two real servers, 1.21.1 and 1.16.5, were made
and run on Linux up to their own EULA message on 2026-12-28. Nobody has accepted the EULA for a real server, so nothing here has been seen with a
real server past that point: `Done`, commands, `stop` and the operator were tested with a script that prints what a server prints.

| Acceptance | |
|---|---|
| `cargo xtask check`, the brief's tests | yes: 20 tests in `crates/core/src/server/`, 7 in `crates/core/tests/server.rs`, 5 in `crates/core/tests/server_jobs.rs`, 5 in the dev CLI |
| The Windows tests | on Windows: 19 of the 20 (the other needs a Unix link) and the 2 with a `.cmd` file in the server's place, one of them ended through its job object. The dev CLI is built for Windows and wasn't started there |
| 1.21.1 | the jar has the SHA-1 of Mojang's list (`59353fb4...`); `white-list=true`, `eula=false` |
| `server start` without the EULA | "Accept Mojang's EULA to start this server.", exit code 1, no java process. `--until-eula` ends at the server's own line, exit code 0, no java process left |
| 1.16.5 | the jar (`1b557e7b...`) and `log4j2_112-116.xml` (`02937d12...`) have their SHA-1; the argv is `-Xms1024M -Xmx1024M -Dlog4j.configurationFile=log4j2_112-116.xml -jar server.jar nogui` |
| Owner step: the first real start | not run |
| The corpus lint passes | yes |

**What the two real servers taught** (in [servers.md](../../wiki/servers.md)): both know `--initSettings`, so the fallback run was never
needed for real; no older version was tried. With Mojang's log4j file, 1.16.5 prints two log4j errors about its own window at each
start, and goes on.

**What the code does that the brief left open:**

- `server.properties` decides the port. `server.toml` keeps a copy, which a start corrects when the player edited the file by hand.
- A server that ignores `stop` gets SIGTERM after 30 seconds and is ended with everything it started 15 seconds later; on Windows it is
  ended at 30. Then the player reads "The server took too long to stop, so Prism Rust ended it."
- A crash report counts when its name wasn't there before the start. The file's time isn't used, since a clock can go back.
- `log4j_args` gives a snapshot the fix of the release before it, which both the old and the new log4j know.
- `gamemode` and `difficulty` are written as numbers when the file has numbers, as servers before 1.14 did.
- `server properties` takes `pvp=true` or `pvp=false` too, through `set_pvp`. From 1.21.9 on that needs a running server, and it says so.
- Ctrl-C also covers a closed terminal and, on Linux, a plain `kill`: each types `stop`, so the server saves.
- The end of standard input stops the server at once, also while it is starting. A script uses `--stop-after`.

- A server whose launcher work is gone counts as ended, not as running for ever. That is the state inside the launcher: a launcher that
  is killed leaves its server running without a console.

**Different from the brief:**

- `crates/cli/Cargo.toml` has tokio's `signal` feature, and `test-util` for the tests.
- The list of cleared environment variables is a second copy: brief 07's is private to `launch/`, which this brief may not touch. The
  store is close to the installations' one for the same reason.
- The `downloads.server` entries come from the version files that were recorded already, 1.21.1 and 1.7.10; only the
  `server.properties` of 1.21.1 is new, with its time zone taken out.
- `launcher.mojang.com` was missing from the endpoints: the log4j files and older jars are there.

**For briefs 27 to 29 and 32 to 34:** `server::create`, `server::start` with its `StartMode`, `RunningServer` (`send`, `stop`, `wait`,
`state`, `console`), `running(id)` and `stop_all()`. `Console::since(seen)` gives what is new. The sentences brief 32 takes are at the
end of `crates/cli/src/messages.rs`; those for an end are `EndReason::sentence()`.

# Task 26: A vanilla server, and playing on it

**Depends on:** brief 10, in `done/`.

**Builder:** Opus: it spawns and kills long-lived processes on two operating systems, handles a licence the player must accept themselves, and writes the files every later server brief reads.

**Before you start:** run `brief-board guide`.

## Context

After brief 10 the player has installations. This brief adds the Servers screen: create a vanilla server on their own computer, accept Mojang's EULA with their own click, start and stop it, read its console and type commands, join it from the launcher, and see the address friends on the home network use. Loaders and players come in briefs 27 to 29, so everything here is vanilla and uses the whitelist's safe default.

[servers.md](../../wiki/servers.md) is the spec: read all of it (jar, EULA, properties, starting, ready and stop, console, joining, traps). Also [launching.md](../../wiki/launching.md) ("Quick Play" and the `--server`/`--port` rule), [java-runtime.md](../../wiki/java-runtime.md), [engineering.md](../../wiki/engineering.md) (processes, pipes, zombies, console windows) and [architecture.md](../../wiki/architecture.md) (`servers/<id>/server.toml`). Prism runs no servers ([prism-reference.md](../../wiki/prism-reference.md)); for the join flags read `launcher/minecraft/launch/LauncherPartLaunch.cpp` and `launcher/minecraft/MinecraftInstance.cpp` (`--server`, `--port`, `quickPlayMultiplayer`).

## Decisions

- A server is `servers/<id>/server.toml` with its files beside it; `<id>` is 8 hex characters as for installations (brief 10); the player's title lives in the file. TOML: `format_version = 1`, `name`, `[[components]]` (only `net.minecraft` here, brief 27 adds loaders), `memory_mb` (absent: 2048), `port`. Same store rules as brief 10 (atomic write, `.bak`, lenient parse, unknown keys kept, one writer).
- Versions offered: the releases brief 03 says this build supports for the client (1.7.10 and newer; a "Show snapshots" switch adds snapshots), whose JSON has `downloads.server`. The server jar is downloaded from that URL with brief 02's engine and its SHA-1 checked, then stored as `server.jar` in the server folder. The Java runtime is `java::ensure` (brief 06), the `java` binary, never `javaw`.
- The EULA: the create form shows Mojang's link (`https://aka.ms/MinecraftEULA`, opened with the `open` crate) and an unticked checkbox "I accept Mojang's Minecraft EULA". Only after the tick, and only when the server is created or first started, the launcher writes `eula.txt` with `eula=true`. It is never pre-written, and an unticked server cannot start: "Accept Mojang's EULA to start this server."
- First run: run `java -jar server.jar --initSettings nogui` when the version supports it (try it; on a non-zero exit with no `server.properties`, run once and expect the EULA exit), so properties can be edited before the first real start. Record which versions needed the fallback in servers.md.
- Properties: `server.properties` is parsed as Java properties (escapes `\:` and `\=`, comments and unknown keys kept in order). Written only while the server is stopped. The screen exposes servers.md's table: `motd`, `gamemode`, `difficulty`, `max-players`, `server-port`, `online-mode`, `level-seed`, `view-distance`, `simulation-distance`. `pvp` is a switch that writes `pvp=` for 1.21.8 and older and sends `gamerule pvp <bool>` while running on newer ones. `white-list=true` is written at creation; the create form has "Make me an operator" with a name field (checked as 3 to 16 letters, digits or `_`), which is applied by brief 29's player code later and here only by writing `ops.json` once `online-mode` is true and the name resolves, else by the console `op <name>` at the first ready.
- Online mode: `online-mode` stays true. Turning it off is a switch with the plain warning "Anyone who can reach this computer can join under any name, including yours as an operator. Only use this to test." It is also how a dev build's offline profile joins a server before brief 15.
- Ports: before every start bind a `TcpListener` to the port; if taken, "Port <p> is already in use. Use <next free> instead?" with a button that saves the next free port.
- Start: argv `<java> -Xms<N>M -Xmx<N>M -jar server.jar nogui`, cwd the server folder, stdin, stdout and stderr piped, `CREATE_NO_WINDOW` on Windows, brief 07's environment strip. Spawned with `process-wrap` (job object on Windows, process group on Unix). Stdout and stderr are drained continuously.
- Log4Shell (Mojang's own mitigation; see "Log4Shell values" below): vanilla servers older than 1.18.1 get the fix added to the argv: 1.17, 1.17.1 and 1.18 `-Dlog4j2.formatMsgNoLookups=true`; 1.7 to 1.11.2 and 1.12 to 1.16.5 a log4j configuration file downloaded from Mojang into the server folder (SHA-1 checked) and `-Dlog4j.configurationFile=<file name>`. A function `log4j_args(game_version, release_time) -> Log4jFix` in `server/process.rs`, so briefs 27 and 28 call it too. Keyed by `releaseTime`, never by version string. The article's values were not confirmed by the brief's author against the live article (it is gone from its old address); the builder compares these with the files' own content-addressed SHA-1 and says so in the outcome.
- Console: `server/console.rs` keeps the last 2,000 lines in memory (a ring), with a command box that refuses any text holding `\n` or `\r` ("A command can't contain a line break.") and one line per command, no leading `/`. Commands while stopped are refused, never queued. The log file `logs/latest.log` is the server's own.
- Ready: the line matching `Done (` ... `)! For help, type "help"` moves Starting to Running. Stop: write `stop`, wait 30 seconds, then SIGTERM on Linux, then the job-object or process-tree kill. A non-zero exit or a `crash-reports` file newer than the start shows "The server stopped unexpectedly" with the last console lines and "Open crash report"; `OutOfMemoryError` offers more memory. Servers run only while the launcher runs: on exit the launcher sends `stop` to each and waits, with the same fallbacks, and when the player closes the Servers screen nothing stops (running is the point).
- Joining: `launch` gets a `JoinTarget { host, port }` (in `crates/core/src/launch/args.rs`, only that). Quick Play multiplayer (`is_quick_play_multiplayer`, `quickPlayMultiplayer=host:port`) when the version's JSON has the feature, else `--server <host> --port <port>` (launching.md). Join uses an installation whose game version equals the server's; with none, the button offers "Make an installation for <version>" (creates it, brief 10's store). An online-mode server needs the signed-in account; before brief 15 a dev build joins only with `online-mode=false` and the sentence "This server checks accounts. Turn off online mode to join with the offline profile." shows otherwise.
- LAN address (`server/lan.rs`): the `if-addrs` crate (0.16.0, MIT or BSD-3-Clause; add its row to engineering.md if missing). Keep up, non-loopback IPv4 in 10/8, 172.16/12, 192.168/16, drop 169.254/16 and virtual adapters (names holding `vEthernet`, `docker`, `br-`, `veth`, `virbr`, `VirtualBox`, `VMware`); the interface holding the default route (UDP `connect` to 192.0.2.1, send nothing, read the socket's local address) wins; with two left, show every one. The address is `ip` or `ip:port` when the port is not 25565. Never shell out.
- Windows firewall: before the first start, once per data folder, a message: "Windows may ask whether Java can use the network. Tick Private networks and press Allow. If you press Cancel, friends see Connection timed out while you can still join from this computer." The launcher never adds a rule itself. A Linux note about ufw or firewalld shows next to the address.
- Tests use a stub server process, never a real one: a small `sh` script built in the test (`#[cfg(unix)]`) that prints the vanilla startup lines and `Done (0.5s)! For help, type "help"`, echoes each stdin line, writes nothing else, and exits 0 on `stop`; a variant that ignores `stop` for the forced path. The Windows job-object path runs through `cargo xtask win` with a `.cmd` stub.

## Files you OWN

- `crates/core/src/server/` (`mod.rs`, `model.rs`, `store.rs`, `properties.rs`, `eula.rs`, `process.rs`, `console.rs`, `lan.rs`), their tests, recorded fixtures under `crates/core/tests/fixtures/server/` (a `server.properties`, two version JSON `downloads.server` entries), the stub scripts
- `crates/core/src/launch/args.rs`: `JoinTarget` only; `crates/core/src/endpoints.rs`: any host missing
- `crates/app/src/screens/servers.rs` (replaces brief 09's placeholder), its drawing in the toolkit glue, this brief's sentences in `crates/app/src/messages.rs`
- In `crates/cli/src/`: a `server` command (`create`, `list`, `start`, `stop`, `console` to send one line, `properties`, `lan`, `join`)
- Root `Cargo.toml`: `if-addrs`, `process-wrap` (if absent)
- `corpus/wiki/servers.md` (what the verify steps found), `corpus/wiki/architecture.md`, `corpus/wiki/engineering.md`, `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

`crates/core/src/installation/` and `crates/core/src/java/` (call them), the other screens, `LICENSE`, `README.md`.

## What to do

1. Model, store, `properties.rs` (round trip keeps unknown keys and comments), `eula.rs`.
2. Create as a job: download the jar, ensure Java, apply the log4j file if needed, `--initSettings`, write properties (`white-list=true`) and `eula.txt` only if accepted.
3. `process.rs`: start, ready detection, stop ladder, exit and crash classification, `log4j_args`. `console.rs`. `lan.rs`.
4. The screen: a list (name, version, status), Create, Start and Stop, Join, Open folder, Delete (refuses while running), properties form, console view, the address with "Copy" left out (no clipboard crate; selectable text), the firewall and online-mode messages.
5. Tests: properties round trip with `\:` and comments; the EULA never written before the tick; stub start to ready, command echo, a command with `\n` refused; stop and the forced path; a port in use and the next free port; `log4j_args` for 1.7.10, 1.12.2, 1.16.5, 1.17, 1.18, 1.18.1 and 26.4.1; join arguments for 1.20.1 and 1.19.4; LAN filtering with injected interface lists (docker, vEthernet, 169.254, two real adapters).

## Log4Shell values

Source: Mojang's security article, `https://www.minecraft.net/en-us/article/important-message-minecraft-java-community` (the controller adds the checked values to servers.md). Files: `https://launcher.mojang.com/v1/objects/4bb89a97a66f350bc9f73b3ca8509632682aea2e/log4j2_17-111.xml` (SHA-1 `4bb89a97a66f350bc9f73b3ca8509632682aea2e`, for 1.7 to 1.11.2) and `https://launcher.mojang.com/v1/objects/02937d122c86ce73319ef9975b58896fc1b491d1/log4j2_112-116.xml` (SHA-1 `02937d122c86ce73319ef9975b58896fc1b491d1`, for 1.12 to 1.16.5). Both were downloaded on 2026-12-21 and their SHA-1 matched their address.

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass.
- [ ] A real vanilla 1.21.1 server jar downloads and its SHA-1 matches; `prism-rust-cli server create` ends with `server.properties` holding `white-list=true` and no `eula.txt` when the box is unticked.
- [ ] A real 1.16.5 jar downloads together with Mojang's file; both SHA-1 match, and the argv built holds `-Dlog4j.configurationFile=`.
- [ ] The first real server start, with the owner's own EULA click, reaches `Done`, `stop` exits it, and a join from the launcher shows `joined the game` in `logs/latest.log`: an owner step on Windows through brief 04's route. `server lan` is checked on Windows (WSL2 sits behind NAT).
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

On the Windows PC, in a dev build: create a server, tick the EULA yourself, start it, join it from the launcher, and from a second computer on the same network with the address shown. Say what felt wrong, and whether the firewall prompt appeared.

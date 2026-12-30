---
summary: How the launcher runs a local Minecraft server for a casual player, checked 2026-12-21 against Mojang's metadata, the 26.4.1 server jar, its English strings and the Minecraft Wiki. Covers the jar and its Java, eula.txt, the server.properties keys that matter, starting, reading the console, ready and stop detection, player files and commands, name to UUID, joining from the same computer and the home network, loader servers, client-only mods and traps. Brief 26 ran 1.21.1 and 1.16.5 up to the EULA on 2026-12-28, and what it saw is marked. Brief 29 reads the console's lines as the table has them; none was captured. Brief 27 prepared a Fabric and a Quilt server of 1.21.1 with a script in Java's place, and briefs 28 and 33 made Forge and NeoForge servers from test installers alone, so none of these has run. Brief 34 names the mod that stopped a start, from lines checked in the loaders' code where the page says so.
updated: 2026-12-30
---

# Running a local server

Brief 26 ran two servers on Linux up to their own EULA exit, 1.21.1 and 1.16.5 (2026-12-28); nothing here was seen past that point, and the 26.4.1 jar was only read. Items marked unverified come from the wiki or memory only. Loaders: [mod-loaders.md](mod-loaders.md) (Fabric, Quilt), [mod-loaders-forge.md](mod-loaders-forge.md) (Forge, NeoForge). Join flags: [launching.md](launching.md). Java: [java-runtime.md](java-runtime.md).

## The vanilla jar

- The version JSON has `downloads.server` (`sha1`, `size`, `url`) beside `downloads.client`. 26.4.1: `https://piston-data.mojang.com/v1/objects/20079a472e74225dc17f924ae69eb7710b372f58/server.jar`, 64,187,408 bytes. Older entries use `launcher.mojang.com`. Verify the sha1.
- Of 105 releases, only 1.0, 1.1, 1.2.1 to 1.2.4 lack a server download. Betas and alphas have none in the JSON checked (`b1.7.3`). Offer servers for releases 1.2.5 and newer, and test from 1.7.10 up.
- Java: the same `javaVersion.component` as the client (26.4.1: `java-runtime-epsilon`, Java 25; 1.20.1: gamma, 17; 1.12.2: `jre-legacy`, 8). Use the runtime's `java`, not `javaw`: a console process.
- Since 1.18 the jar is a bundler (`Main-Class: net.minecraft.bundler.Main`). First start unpacks `libraries/` and `versions/<v>/server-<v>.jar` into the working directory (property `bundlerRepoDir` changes that). In 26.4.1 `META-INF/versions.list` names the inner jar; its `main-class` is `net.minecraft.server.Main`. Run `-jar server.jar`; never put the inner jar on a classpath. Older jars are plain.
- The jar carries its own `en_us` strings, so console text is English whatever the player's language.

## Folder and first run

Folder: `servers/<id>/` in the data folder ([architecture.md](architecture.md)); it is the working directory, so every file below lands in it. Copy the jar to `server.jar`.

`eula.txt`: absent on first start, the server writes it with `eula=false` and a comment pointing to `https://aka.ms/MinecraftEULA`, logs "You need to agree to the EULA in order to run the server. Go to eula.txt for more info." and exits. The player must accept it themselves: show the EULA link and a checkbox; only after the click write `eula=true`. Never pre-write it. `--initSettings` creates `server.properties` and `eula.txt` without starting and exits with 0, on 1.21.1 and on 1.16.5 (run 2026-12-28; the version that added it is unverified), which lets the launcher edit the properties before the first real start. It first logs that both files are missing, with a stack trace, which means nothing. Fallback for a version that doesn't know it: run once, expect the EULA exit, which also writes both. Neither of the two needed it; no older version was tried. The EULA exit has code 0 on both.

World, `ops.json`, `whitelist.json`, `banned-*.json` appear only after the EULA is accepted and the first full start. `logs/latest.log` is no sign of that start: `--initSettings` writes one too (seen 2026-12-28), so the launcher takes a server for new while it has neither `banned-ips.json` nor its world folder (`ops.json` was the sign until the launcher wrote that file itself; it never writes the list of banned addresses). The log (rotated to `logs/<date>-<n>.log.gz`), `world/` (name from `level-name`), `usercache.json`, `crash-reports/` also appear. `server-icon.png` (64x64) is optional.

## server.properties keys to expose

Java `.properties`: `key=value`, `#` comments, `:` and `=` in values escaped with a backslash (`level-type=minecraft\:normal`). Keep unknown keys and comments when rewriting; write only while the server is stopped (it rewrites the file on start). Non-ASCII letters go in as `\uXXXX`, which old servers (one byte a letter) and new ones (UTF-8) read the same.

| Key | Default (26.4.1) | Note |
|---|---|---|
| `motd` | `A Minecraft Server` | over 59 characters can show a list error |
| `gamemode` | `survival` | `force-gamemode=false` keeps each player's last mode; a number, as `difficulty`, before 1.14 (from memory, unverified): core writes the form the file has |
| `difficulty` | `easy` | `peaceful`, `easy`, `normal`, `hard` |
| `max-players` | `20` | |
| `server-port` | `25565` | TCP; `--port` overrides |
| `online-mode` | `true` | `false` lets anyone join under any name; see Traps |
| `white-list` | `true` | default became true in 26.3 snapshot 2; it was false before |
| `enforce-whitelist` | `false` | `true` kicks online players removed by `whitelist reload` |
| `level-seed` | empty (random) | |
| `view-distance` | `10` | 3 to 32; lower it on weak computers |
| `simulation-distance` | `10` | 3 to 32 |
| `pause-when-empty-seconds` | `60` | server pauses with nobody online (since 1.21.2) |

`pvp` is not a property any more: since 25w35a (1.21.9) it is the game rule `pvp`. Send `gamerule pvp false` through the console, and keep `pvp=` for 1.21.8 and older only (`enable-command-block`, `allow-nether`, `spawn-monsters` moved the same way). A 1.21.1 file has `pvp=true` and `white-list=false` when the server writes it. Leave `server-ip` empty: a value binds one address. `enforce-secure-profile=true` rejects clients without a signed key; leave it. `management-server-enabled` (JSON-RPC over WebSocket, 1.21.9 and newer, TLS keystore and a secret) stays off: stdin works on every version.

Because a fresh 26.x file has the whitelist on, write `white-list` explicitly at creation: `true` plus the owner on the list (a casual default is `true` with the owner as operator, since operators bypass it).

## Starting

`<runtime>/bin/java -Xms<N> -Xmx<N> -jar server.jar nogui`, working directory = server folder, argv array only. `nogui` and `--nogui` are equal; without it a Swing window opens if the platform has a display. Stdin and stdout are pipes.

- Memory: `-Xmx` from the server's own setting; a vanilla server needs about 1 to 2 GiB for a few players, modded 3 to 4 (Forge's template suggests 4G). Set `-Xms` equal to `-Xmx` or leave it off; never exceed free RAM minus the game's own `-Xmx`, since the client runs on the same computer. Core gives a server with a loader 4096 MiB when the player picked no size, less when the free memory minus the game's leaves less, and never under 2048.
- Keep stdin open for the whole run: the console reads one command per line, no leading `/`, at full privilege.
- Read stdout and stderr to the end or the process blocks. Lines look like `[12:00:00] [Server thread/INFO]: text`; the `Done` line and `joined the game` come from there.

## Ready, players, stop

- Ready: `Done (<seconds>s)! For help, type "help"` (string checked in 26.4.1). Match `Done (` ... `)! For help, type "help"`; show "Starting" until then. Modded servers log it after mod loading, which can take minutes.
- Startup lines: `Starting minecraft server version <v>`, `Starting Minecraft server on *:25565`, `Preparing level "world"`.
- Join and leave: `<name> joined the game`, `<name> left the game`; login also logs `UUID of player <name> is <uuid>`. Rather than tracking joins, send `list` when asked.
- Stop: write `stop`; the server logs `Stopping server`, saves, and exits with code 0. Wait (30 seconds, and 120 with Forge or NeoForge, which hears nothing while its mods load), then SIGTERM on Linux (the JVM runs its shutdown hooks and saves), then a forced kill of the whole process tree as the last resort (a job object on Windows, [engineering.md](engineering.md)). Windows has no clean signal for a console-less child: `stop` is the only graceful path there. A forced kill can lose the last minutes of chunks. Stop the server when the launcher exits. Closing the Servers screen stops nothing: a server running while the player is elsewhere in the launcher, or in the game, is the point (corrected 2026-12-21; this line used to stop it there too).
- Port in use: the log shows `**** FAILED TO BIND TO PORT!` and `Perhaps a server is already running on that port?`, then exit. Check by binding a listener to the port before the start (also catches another launcher instance), and offer the next free port.
- Crash: non-zero exit, or `crash-reports/crash-*.txt` newer than the start, `hs_err_pid*.log` for a JVM crash. Out of memory shows as `OutOfMemoryError`; offer more `-Xmx`.
- `Can't keep up! Is the server overloaded?` is a warning, not a failure.

## Player files

All in the server folder, UTF-8 JSON arrays. Edit only while stopped; while running, use commands (or edit and send `whitelist reload`, which only the whitelist supports; ops and bans are read at start). Unknown keys must survive a rewrite. The Players panel and `server players` edit the first three of a stopped server: the entries keep their order and all their keys (the keys of an entry come out in alphabetical order), through a temporary file and a rename, with no `.bak`. An entry without a name stays in its file and isn't shown.

| File | Entry |
|---|---|
| `whitelist.json` | `{"uuid": "<hyphenated>", "name": "<name>"}` |
| `ops.json` | `{"uuid", "name", "level": 1-4, "bypassesPlayerLimit": false}` |
| `banned-players.json` | `{"uuid", "name", "created", "source", "expires", "reason"}` |
| `banned-ips.json` | `{"ip", "created", "source", "expires", "reason"}` |
| `usercache.json` | `{"name", "uuid", "expiresOn"}` (a name cache; ignore it) |

Ban entries: `expires` is `forever` or a timestamp, `created` a date string like `2026-12-21 12:00:00 +0000`, `source` `Server` for console bans, default reason `Banned by an operator.` (field formats from the wiki and memory: unverified; read leniently). UUIDs in these files are hyphenated, unlike Mojang's API.

Operator levels (ops.json): 1 moderator (bypass spawn protection), 2 gamemaster (command blocks, more commands), 3 admin (player management: `op`, `ban`, `kick`, `whitelist`), 4 owner (everything, incl. `stop`). `op` uses `op-permission-level` (default 4). Offer level 4 for "operator" and keep levels out of the first UI. Operators join even when the whitelist is on and are not on `whitelist.json` unless added. A ban beats the whitelist.

## Console commands

| Command | Success line (26.4.1 strings) |
|---|---|
| `whitelist add <name>` / `remove` | `Added <name> to the whitelist` / `Removed <name> from the whitelist` |
| `whitelist on` / `off` / `reload` | `Whitelist is now turned on` / `off` / `Reloaded the whitelist` |
| `whitelist list` | `There are N whitelisted player(s): a, b` or `There are no whitelisted players` |
| `op <name>` / `deop <name>` | `Made <name> a server operator` / `Made <name> no longer a server operator`; `Opped <name>` in 1.12.2 and older (from memory, unverified) |
| `ban <name> [reason]` | `Banned <name>: <reason>`; `pardon <name>` gives `Unbanned <name>` |
| `ban-ip <ip or online name>` / `pardon-ip <ip>` | `Banned IP <ip>: <reason>` / `Unbanned IP <ip>` (IPv6 not accepted) |
| `kick <name> [reason]` | `Kicked <name>: <reason>`, default reason `Kicked by an operator.` |
| `list` | `There are 2 of a max of 20 players online: Steve, Alex` |
| `stop` | `Stopping the server` |

Failures start with `Nothing changed.` (already banned, already op) or `Player is already whitelisted` / `Player is not whitelisted`. `list uuids` prints `Steve (5627dd98-...)`. Parse `list` by the first two numbers, then split what follows the colon on `, `; with 0 players the tail is empty.

`parse_response` in `crates/core/src/server/players.rs` reads these lines, tested on every line of the table as it stands here: none was captured from a running server. It also knows, from memory and unverified: `That player does not exist` and `No player was found` (a name the server can't resolve, a kick of somebody who isn't there), `Whitelist is already turned on` / `off`, and before 1.13 `De-opped <name>`, `Banned player <name>`, `Unbanned player <name>`, `Kicked <name> from the game` and `Turned on the whitelist`. Before 1.13 `list` is said to print the names on a second line, which isn't read: the panel then shows the count alone. A line it doesn't know leaves the player with "The server didn't confirm. Check the console." after 3 seconds, and a success line that comes later still changes the list. The commands that would settle all of this on a scratch server are in the outcome of [brief 29](../briefs/done/29-managing-players.md).

Name arguments are resolved by the server: for `whitelist add`, `op`, `ban` and `pardon` the server looks the name up (online-mode: Mojang; offline-mode: offline UUID), so a running server needs no lookup from us. For offline names the server cannot resolve, it fails with an error line: show it. The answer has the name as its owner writes it, so compare without case. Commands sent while the server is down are refused, never written to a dead pipe. Names are 3 to 16 characters of letters, digits and `_`; check before sending, and never put a newline in a name or reason (it would run a second command).

## Name to UUID

For editing files while stopped. `GET https://api.minecraftservices.com/minecraft/profile/lookup/name/<name>` (checked 2026-12-21) returns `{"id": "<32 hex>", "name": "<exact case>"}`; 404 `Couldn't find any profile with name ...` for an unknown name. `https://api.mojang.com/users/profiles/minecraft/<name>` answers the same but sometimes returns random 403s (wiki). Bulk: `POST .../lookup/bulk/byname` with a JSON array of at most 10 names; unknown names are left out. Most of the API is limited to about 200 requests per 2 minutes per IP (wiki; the response carries `x-minecraft-rate-limit-result`). The launcher keeps an answer for 30 days in `cache/profiles.json`, looks a name up only when it is added, and makes one try: a 429 is told to the player instead of waited out. Look up on demand, send a User-Agent, and insert hyphens (8-4-4-4-12). Keep the case from the answer.

Offline-mode UUID (`online-mode=false`, where nobody is asked): the same MD5 of `OfflinePlayer:<name>` as in [launching.md](launching.md). The whitelist then checks these, so an offline server and an online one need different `uuid` values for the same name.

## Joining

- Same computer: join `localhost` (Quick Play multiplayer with `localhost:<port>`, or `--server localhost --port <port>` for 13w16a to 23w13a, see [launching.md](launching.md)). The installation must match the server's version, loader, loader version and mods. Online mode needs the signed-in account ([sign-in.md](sign-in.md)); the offline dev profile is refused by an online-mode server (`Failed to verify username`/invalid session).
- Friends on the same network: they use `<local IPv4>:<port>`. Find the address without privileges: list the network interfaces (`if-addrs` 0.16.0, MIT or BSD-3-Clause; Windows `GetAdaptersAddresses`, Linux `getifaddrs`) and keep up, non-loopback IPv4 in 10.0.0.0/8, 172.16.0.0/12 or 192.168.0.0/16; drop 169.254.0.0/16 and virtual adapters (names such as `vEthernet`, `docker`, `br-`, `veth`, `virbr`, VirtualBox, VMware). Prefer the interface that holds the default route (UDP `connect` to a documentation address such as 192.0.2.1 without sending, then read the socket's local address; fails with no route). Show every candidate when two remain. Same as `ipconfig` on Windows and `ip -4 addr` on Linux; do not shell out. A default port 25565 is not typed by friends; a changed port is `ip:port`.
- Windows prompts "Windows Defender Firewall has blocked some features of Java" the first time the server listens. Tell the player before the first start: tick Private networks and press Allow; with Cancel, or on a network marked Public, friends see "Connection timed out" while localhost works. Adding the rule from the launcher needs administrator rights; do not. Each runtime lives in its own folder, so a new Java component can prompt again (inferred, unverified). On Linux ufw or firewalld, if on, needs the port opened; the launcher only explains. Friends outside the home network: left for later (no UPnP, no tunnels).
- The Servers screen joins with an installation of the server's game version: the one picked on Play if it fits, then one without a loader. A server with a loader takes only installations with the same loader in the same version; with none, the player reads what is needed and no installation is made. An offline profile is told before the start that a server with online mode on would refuse it. The dev CLI does the same with `server start <id> --join <installation> --offline <name>`, in one process, and `server lan` prints the addresses.
- "Open to LAN" in singleplayer picks a random port and is a different mechanism; the Servers screen does not use it.

## Servers with a loader

- Fabric: download `https://meta.fabricmc.net/v2/versions/loader/<game>/<loader>/<installer>/server/jar` as `fabric-server-launch.jar`; start `-jar fabric-server-launch.jar nogui`. First start installs into `.fabric/server/` and fetches the vanilla jar unless placed first at `.fabric/server/<game>-server.jar`. Mods in `mods/`, Fabric API too. What core puts there and checks: [mod-loaders.md](mod-loaders.md).
- Quilt: no ready jar; build `quilt-server-launch.jar` from the server JSON ([mod-loaders.md](mod-loaders.md)), start `-jar quilt-server-launch.jar nogui`.
- Forge and NeoForge: run the installer's `server` processors with the downloaded runtime ([mod-loaders-forge.md](mod-loaders-forge.md)). Processors write `run.sh`, `run.bat`, `user_jvm_args.txt` and `libraries/<group>/<artifact>/<v>/unix_args.txt` and `win_args.txt`. Do not run the scripts (they call a bare `java`); start `<runtime>/bin/java @user_jvm_args.txt @libraries/.../unix_args.txt nogui` (`win_args.txt` on Windows), cwd = server folder. Core takes the argument file's path from the installer, never by looking for one, and writes `-Xms`, `-Xmx` and the Log4Shell flag between its own two lines in `user_jvm_args.txt`; the rest of that file is the installer's and the player's. Every Forge from 1.7.10 on and every NeoForge can be made ([mod-loaders-forge.md](mod-loaders-forge.md), "Server steps"). 1.12.2 from build 2851 to 1.16.5: `-jar forge-<v>.jar nogui`. Older: `-jar forge-<v>-universal.jar nogui` ([mod-loaders-forge-legacy.md](mod-loaders-forge-legacy.md), "Server"). Those processors only run when `server` is among the sides; a client install does not leave a server.
- Ready line and commands are the vanilla ones; Fabric and Forge print the same `Done`.

## Mods on a server

- Take only mods whose server side is not unsupported. Modrinth `environment`: leave out `client_only`, `singleplayer_only`, `client_only_server_optional`(optional); keep `server_only`, `dedicated_server_only`, `client_and_server` and the rest. Older fields: `server_side` `unsupported` means leave out. `.mrpack` files: `env.server` of `unsupported` means skip, and `overrides/` plus `server-overrides/` go in ([mod-platforms.md](mod-platforms.md)). CurseForge has no such field: ask the player, or use the loader metadata below.
- What core does with a jar (`crates/core/src/server/mods.rs`), in this order: Modrinth's `environment` for its SHA-512, where a missing one or `unknown` says nothing; then the jar's own word, Fabric's `environment` or Quilt's `minecraft.environment`, where `client` leaves it out; then it is copied and named as one nobody could tell. When Modrinth can't be reached, no server is made from an installation: a wrong guess is a crash at its first start.
- From an installation: only jars that are switched on and fit the loader, copied through a temporary file; the installation keeps everything. From a `.mrpack`: its files for a server, `overrides/`, then `server-overrides/` on top. A jar that came only from `overrides/mods/` is judged by its own word. The pack never brings `eula.txt`, `server.toml`, the operators, the whitelist or the bans, and its `server.properties` can't turn `online-mode` off or `enable-rcon` or `management-server-enabled` on. All of it is named after the server is made.
- Without platform data, read the jar: Fabric `fabric.mod.json` `environment` is `client`, `server` or `*` (default); Fabric Loader itself skips a `client` mod on a server. Forge and NeoForge: the `mods.toml` side hints are advisory and core doesn't read them, so a jar Modrinth doesn't know is copied and named.
- A client-only mod loaded on a server usually crashes the start: see "A mod that stops the server" below.
- Client and server must share the same loader, loader-compatible versions and every mod that adds blocks, items or entities. Mismatch shows on join as a missing-mods or registry error.

## A mod that stops the server

`explain_crash` (`crates/core/src/server/crash.rs`) reads the last 300 console lines and this start's crash report, when a server with a loader exits non-zero before `Done` or within 120 seconds of starting. It names a mod only through an id or a file of a switched-on jar in `mods/`, and skips messages logged as warnings. Sources were read on 2026-12-30 in the loaders' repositories (fabric-loader `cb9523b`, quilt-loader `374f310`, FabricMC's Mixin `bd8c2b1`, MinecraftForge `a178718`, FancyModLoader `2d4fafb`), which are their newest code, not the builds old servers run. No server printed any of this.

| In the log | Checked against |
|---|---|
| `Attempted to load class <c> for invalid dist DEDICATED_SERVER` | MinecraftForge, `RuntimeDistCleaner` |
| `Attempted to load class <c> which is not present on the dedicated server` | FancyModLoader, `NeoForgeDevDistCleaner` (a development class: whether a player's server prints it is unknown) |
| `Cannot load class <c> in environment type SERVER` | fabric-loader, `FabricTransformer` |
| `ClassNotFoundException` or `NoClassDefFoundError` with `net.minecraft.client` | from the brief; `net/minecraft/class_<n>`, as Fabric and Quilt name classes, from memory |
| `Could not execute entrypoint stage 'client' ... provided by '<id>'` | fabric-loader and quilt-loader (on a server the stage may never run) |
| `Mod '<name>' (<id>) <v> requires ... of <other>, which is missing!` or `... disabled for this environment` | fabric-loader, `Messages.properties` |
| `<name> requires any version of <other>, which is missing!` | quilt-loader, `SolverErrorHelper` (the report's text; that the console has it is unverified) |
| `Mixin apply for mod <id> failed`, `Mixin [... from mod <id>] ... FAILED during APPLY` | FabricMC's Mixin |
| `Mixin apply failed` with a `mods/` file | the brief alone |
| `ModID: <id>`, `-- MOD <id> --`, `Mod File: <path>` | MinecraftForge and FancyModLoader (`ModID`), MinecraftForge (the report) |
| `Mod file ... ` lines and `~[<jar>%23..]` in a stack trace | the brief and memory |

A requirement of the game, Java, the loader or a `fabric`, `quilt` or `qsl` module names nobody: missing one says nothing about the game window.

## Log4Shell on old servers

Vanilla servers 1.7 to 1.18 ship a log4j with the Log4Shell hole (CVE-2021-44228). Mojang's advisory
gives the fix per version (read through a search extract on 2026-12-21; the page itself timed out):

| Versions | Fix in the argv |
|---|---|
| 1.18 | Mojang says upgrade to 1.18.1. We add `-Dlog4j2.formatMsgNoLookups=true` instead (inferred: 1.18 ships log4j 2.14.1, which honours the flag from 2.10 on) |
| 1.17, 1.17.1 | `-Dlog4j2.formatMsgNoLookups=true` |
| 1.12 to 1.16.5 | `log4j2_112-116.xml` in the server folder, `-Dlog4j.configurationFile=log4j2_112-116.xml` |
| 1.7 to 1.11.2 | `log4j2_17-111.xml` in the server folder, `-Dlog4j.configurationFile=log4j2_17-111.xml` |

Files (downloaded 2026-12-21, each SHA-1 matched its address):
`https://launcher.mojang.com/v1/objects/4bb89a97a66f350bc9f73b3ca8509632682aea2e/log4j2_17-111.xml` and
`https://launcher.mojang.com/v1/objects/02937d122c86ce73319ef9975b58896fc1b491d1/log4j2_112-116.xml`.
Versions below 1.7 are not affected (the advisory's German and Danish copies). Clients need nothing
extra: their version JSON's `logging.client` file already carries the fix ([launching.md](launching.md)).
On 1.16.5 with the file, each start first prints two log4j errors, `Error processing element Queue` and `Unable to locate appender "ServerGuiConsole"` (seen 2026-12-28): that is the output for the server's own window, which `nogui` leaves out, and the console and `logs/latest.log` still get every line. A snapshot gets the fix of the release before it, whose words its log4j also knows. Fabric and Quilt servers use the vanilla logging, so the same fix applies. Forge and NeoForge servers
get the same arguments. The two files are the vanilla logging config with one change each (read
2026-12-21): `log4j2_112-116.xml` writes messages as `%msg{nolookups}` (1.12 to 1.16.5 ship log4j
2.8.1); `log4j2_17-111.xml` adds a `RegexFilter` that drops any message containing `${...}`, since
1.7.10's log4j 2.0-beta9 has no `nolookups`. Current Forge builds for 1.12.2 and 1.16.5 also pin
log4j 2.15.0 ([mod-loaders.md](mod-loaders.md)). The file replaces Forge's own logging config, so Forge's extra log
files may not be written (unverified).

## Traps

1. `white-list` is on by default since 26.3: friends are refused (`You are not white-listed on this server!`) until added.
2. `pvp` is a game rule now: writing `pvp=false` to server.properties does nothing on 1.21.9 and newer.
3. `online-mode=false` lets anyone on the network join as anyone, including as an operator by name. Keep it true; the owner explicitly enables the offline case.
4. Editing JSON files of a running server: the server overwrites them on save. Stop first.
5. The Windows firewall prompt: Cancel or Public only means friends cannot join and the cause is invisible.
6. Killing the process on exit loses data; always `stop`, then wait.
7. `eula.txt` must not be written for the player.
8. A stdin line is a command: never forward unchecked text containing newlines.
9. Two servers, or a server and an Open-to-LAN world, on port 25565 collide; check the port.
10. Old vanilla servers (1.7 to 1.18) need the Log4Shell argument above on every start.
11. Forge 26.x flags (`-XX:+UseCompactObjectHeaders`) need the Java 25 runtime on the server too.

## Sources

- Mojang version manifest and 26.4.1, 1.21.1, 1.20.1, 1.12.2, 1.7.10, 1.5.2, 1.2.5 JSONs; `server.jar` 26.4.1 (sha1 matched; manifest, `versions.list`, `libraries.list`, `version.json`, class strings), fetched 2026-12-21; the 26.4.1 client's `en_us.json`.
- Minecraft Wiki, read 2026-12-21: Server.properties (raw), Server, Server.jar, Commands/ban, list, whitelist, op, Permission level, Mojang API, Minecraft Server Management Protocol.
- Mojang profile lookup endpoints, called 2026-12-21 (200, 404 and bulk answers).
- Fabric docs (`fabric.mod.json` `environment`) and the Fabric and Quilt installers via [mod-loaders.md](mod-loaders.md).
- Prism Launcher at commit 4ecd732: runs no servers; see [prism-reference.md](prism-reference.md).
- Crates: if-addrs 0.16.0 on crates.io.
- Mojang's Log4Shell advisory, https://www.minecraft.net/en-us/article/important-message--security-vulnerability-java-edition (version split read through a search extract, 2026-12-21); the two config files fetched and hash-checked the same day.

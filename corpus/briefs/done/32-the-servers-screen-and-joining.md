# Task 32: The Servers screen and joining

**Depends on:** briefs 09, 10 and 26, in `done/`.

**Builder:** Sonnet: screen work on brief 09's patterns over brief 26's core, plus two small core pieces (the join arguments and the LAN address) decided below.

**Before you start:** run `brief-board guide`.

## Context

Brief 26 runs vanilla servers from the dev CLI. This brief gives them the sidebar's Servers screen: the list, creating a server with the player's own EULA tick, the properties form, start and stop, the console view with its command box, joining from the launcher, and the address friends on the home network use, with the firewall note. At the end the player creates a server, plays on it and lets a friend in. Loaders come in brief 27, players in brief 29.

Read [servers.md](../../wiki/servers.md) ("Folder and first run", "Joining", traps), [launching.md](../../wiki/launching.md) ("Quick Play" and the `--server`/`--port` rule), [engineering.md](../../wiki/engineering.md) (blocking work) and brief 26's outcome in `corpus/briefs/done/`. Prism runs no servers; for the join flags read `launcher/minecraft/launch/LauncherPartLaunch.cpp` and `launcher/minecraft/MinecraftInstance.cpp` (`--server`, `--port`, `quickPlayMultiplayer`).

## Decisions

- The screen: a list (name, version, status Stopped, Starting, Running or Stopping), Create, Start and Stop, Join, Open folder, Delete (refused while running; it asks once: "Delete <name>? Its worlds are deleted too."), the properties form, the console view (brief 26's 2,000-line ring and a command box with its refusals), the address as selectable text (no "Copy": no clipboard crate), the firewall and online-mode messages.
- Create form: name, version (brief 26's releases; a "Show snapshots" switch adds snapshots), memory (2048 MB), Mojang's EULA link (`https://aka.ms/MinecraftEULA`, opened with the `open` crate) and an unticked checkbox "I accept Mojang's Minecraft EULA". Ticking it is the player's own acceptance and calls brief 26's `accept_eula` once the server exists. Left unticked, the server is made but can't start until the player ticks the same box on the server's page. "Make me an operator" is ticked by default with a name field; when it is ticked and a name is given, brief 26's `pending_op` holds it.
- Properties form: servers.md's table; `pvp` through brief 26's `set_pvp`; the online-mode switch with brief 26's warning. Saved only while stopped ("Stop the server before changing its settings.").
- Port in use: brief 26's error becomes "Port <p> is already in use. Use <next free> instead?" with a button that saves the next free port.
- Servers run only while the launcher runs: the app calls brief 26's `stop_all` on exit. Closing the Servers screen stops nothing (running is the point); servers.md said otherwise and was corrected on 2026-12-21.
- Joining: `launch` gets a `JoinTarget { host, port }` (in `crates/core/src/launch/args.rs`, only that). Quick Play multiplayer (`is_quick_play_multiplayer`, `quickPlayMultiplayer=host:port`) when the version's JSON has the feature, else `--server <host> --port <port>` (launching.md). Join uses an installation whose game version equals the server's; with none, the button offers "Make an installation for <version>" (creates it with brief 10's store). An online-mode server needs the signed-in account; before brief 15 a dev build joins only with `online-mode=false`, and otherwise shows "This server checks accounts. Turn off online mode to join with the offline profile."
- The window while you play: the overview's rule holds. The window closes while the game runs and comes back when it exits; the server keeps running in the launcher's process. So, before the game starts, Join shows a one-time note per server: "While you play, add friends in the game's chat with /whitelist add <name>: you're the server's operator." It shows only when an operator name was set (brief 26's `pending_op`, or `ops.json` listing anyone once it has been applied), and is remembered as `join_note_shown = true` in `server.toml`. Brief 26's `pending_op` is what makes the note true, which is why "Make me an operator" is ticked by default.
- LAN address (`crates/core/src/server/lan.rs`): the `if-addrs` crate (0.16.0, MIT or BSD-3-Clause; add its row to engineering.md). Keep up, non-loopback IPv4 in 10/8, 172.16/12, 192.168/16, drop 169.254/16 and virtual adapters (names holding `vEthernet`, `docker`, `br-`, `veth`, `virbr`, `VirtualBox`, `VMware`); the interface holding the default route (UDP `connect` to 192.0.2.1, send nothing, read the socket's local address) wins; with two left, show every one. The address is `ip` or `ip:port` when the port is not 25565. Never shell out.
- Windows firewall: before each server's first start (no `logs/latest.log` yet), a message: "Windows may ask whether Java can use the network. Tick Private networks and press Allow. If you press Cancel, friends see Connection timed out while you can still join from this computer." The launcher never adds a rule itself. On Linux, next to the address: "If a firewall (ufw or firewalld) is on, open port <p> so friends can join."
- Dev CLI: `server lan` prints the addresses. `server start <id> --join <installation id> --offline <name>` launches, once the server is ready and brief 26's `--send` lines have gone out (in that order), the installation with a `JoinTarget` of `localhost:<port>` through brief 10's launch path, in the same process (brief 26's `start` holds brief 01's lock, so a second command can't join). It waits for the game to exit, then stops the server; with `--stop-after <s>` it asks the game to close after that many seconds (brief 07's way) and then stops the server.

## Files you OWN

- `crates/core/src/server/lan.rs` (new) and its tests; the `mod lan;` line in brief 26's `crates/core/src/server/mod.rs` and `if-addrs` in `crates/core/Cargo.toml`, the workspace `Cargo.toml` and `Cargo.lock` (architecture.md: a brief registers its own modules and dependencies)
- `crates/core/src/server/model.rs`: the `join_note_shown` field only
- `crates/core/src/launch/args.rs`: `JoinTarget` only, and its tests
- `crates/app/src/screens/servers.rs` (replaces brief 09's placeholder), its drawing in the toolkit glue, the call to `stop_all` in the app's exit path in `crates/app/src/main.rs`, this brief's sentences in `crates/app/src/messages.rs` (brief 26's taken verbatim from `crates/cli/src/messages.rs`)
- `crates/cli/src/cmd/server.rs`: `server lan` and `--join` on `server start` only
- `corpus/wiki/engineering.md` (the `if-addrs` row), `corpus/wiki/servers.md` (what the checks found), `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

The rest of `crates/core/src/server/` (call brief 26's code), `crates/core/src/installation/` and `crates/core/src/java/` (call them), the other screens, `LICENSE`, `README.md`.

## What to do

1. `lan.rs` with the interface list passed in, so tests inject it.
2. `JoinTarget` and the two argument forms.
3. The screen, the create form, the properties form, the console view, Join with its note, the firewall and LAN lines.
4. The dev CLI additions.
5. Plain words: the sentences above, in `messages.rs`, plus "Friends on your network join with <address>."
6. Tests: join arguments for 1.20.1 (Quick Play) and 1.19.4 (`--server`, `--port`); LAN filtering with injected interface lists (docker, vEthernet, 169.254, two real adapters) and the default-route pick; the join note shown only with an operator name and only on the first Join; Delete refused while running; the firewall note shown only before a server's first start.

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass.
- [ ] A real join, with the owner's scratch server from brief 26 (owner step before the session; the builder never accepts the EULA): under WSLg, `server properties <id> online-mode=false`, then `server start <id> --send "whitelist add <name>" --join <a 1.21.1 installation> --offline <name> --stop-after 120` reaches `Done`, adds the name (the scratch server has the whitelist on and no operator), starts the game, and the server's `logs/latest.log` shows `<name> joined the game`; the game and the server then stop cleanly. Online mode is set back to true afterwards.
- [ ] `server lan`, built with the route in brief 04, runs on Windows through WSL interop (WSL2 sits behind NAT) and prints the same home network address `ipconfig.exe` shows; the outcome says they matched, without the address.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

Before the builder session: brief 26's scratch server exists in the WSL data folder with your own EULA acceptance (brief 26's owner step); give its id to the controller.

After the build, on the Windows PC, in a dev build: create a server with "Make me an operator" ticked and your dev build's player name, and tick the EULA yourself. Before the first start, turn off online mode in the properties form (the dev build has no signed-in account, and the operator entry is made for the mode the server starts in). Start it, then join it from the launcher. For a friend on a second computer on the same network, type `whitelist add <friend's name>` in the console before they join with the address shown. Turn online mode back on afterwards. Say what felt wrong, and whether the firewall prompt appeared.

## Outcome (2026-12-29)

**The Servers screen is built, and nobody has joined a real server with it yet.** A player makes a vanilla server, ticks
Mojang's EULA, changes its settings, starts and stops it, reads and types in its console, joins it with one button and sees the
address friends on the network use. Mojang's EULA was accepted for no server here, so everything past it was tested with a script
in Java's place. The game itself was started twice with a join, against a port nothing listened on.

| Acceptance | |
|---|---|
| `cargo xtask check` | **not run here.** Format, clippy for the three crates in both builds, `cargo deny` and the tests of the three crates pass |
| The brief's tests | yes, listed below |
| A real join | **not run**, an owner step. In its place: the script test of `server start --send --join --offline`, and a real start of 1.21.1 on Linux, on a virtual display without sound, whose log says `Connecting to localhost, 25999` and then `Couldn't connect to server` |
| A real start of 1.19.4 with `--server` and `--port` | **not run**; the arguments are tested |
| `server lan` on Windows against `ipconfig.exe` | **not run**, an owner step |
| The corpus lint passes | yes |

| Decision | The test that holds it |
|---|---|
| Quick Play for 1.20.1, `--server` and `--port` for 1.19.4 | `a_game_joins_a_server_the_way_its_version_can` |
| Which addresses are told, and the way out wins | the four tests in `server/lan.rs`, `every_address_that_may_be_it_is_told_with_the_port_only_when_needed` |
| The join note once, and only for an operator | `the_join_note_comes_once_and_only_for_an_operator`, `the_join_note_is_remembered_once_it_was_shown` |
| Delete refused while it runs, asked once | `a_server_that_isnt_stopped_isnt_deleted` |
| The firewall note before a first start only | `windows_firewall_is_told_before_a_first_start_only` |
| The EULA is the player's: unticked, no start | `a_server_is_made_and_its_eula_waits_for_the_player`, `a_server_without_the_eula_shows_its_page_instead_of_starting` |
| Port in use offers the next free one | `a_taken_port_offers_the_next_one_and_the_start_goes_on` |
| Settings saved only while stopped, PvP by version | `only_changed_settings_are_saved_and_only_of_a_stopped_server`, `pvp_is_a_switch_or_a_rule_of_the_running_game` |
| The installation a join plays, or the offer to make one | `a_join_plays_an_installation_of_the_servers_version`, `a_join_without_an_installation_makes_one` |
| Servers outlive the window and end with the app | `the_console_shows_the_server_and_the_end_of_the_app_stops_it` |
| The dev CLI's join, in the order the brief gives | the three tests in `crates/cli/src/cmd/server/join_tests.rs` |

The screens were drawn into memory and looked at, at 1280 x 720 and at 960 x 600.

**The tests opened a real page.** Between about 12:14 and 12:45 on 2026-12-29 one of the new tests let the app follow "Read Mojang's
EULA", and ten test runs each opened that page in the computer's browser. The test now reads the request and doesn't pass it on, and
everything the window opens goes through `crates/app/src/outside.rs`, which opens nothing in a test build.

**Different from the brief:**

- The firewall note can't go by `logs/latest.log`: making the server with `--initSettings` leaves one, so the note would never have
  shown. A server counts as new while it has neither `ops.json` nor its world folder.
- The EULA box is the switch the other screens use, since the app has no checkbox.
- `launch/mod.rs` has a `join` in `PlayRequest`, which the brief didn't list: the arguments are built from it.
- The settings form also has the server's memory, because a server that ran out of it tells the player to give it more.
- The port question also goes on with the start it interrupted.
- The join note breaks its line before the command, which was split after its slash.
- From 1.21.9 on PvP has two buttons that work while the server runs, since the file no longer has it.
- With `--join`, the end of standard input doesn't stop the server: the game's end does.
- The placeholder page for screens that aren't built went with its last user.

**For briefs 27 to 29, 33 and 34:** `screens/servers.rs` decides, `app/servers_page.rs` does the work, `ui/servers.slint` draws. A
server's page has room for more buttons beside "Server settings". `screens/servers/known.rs` reads what is on disk about a server.
Core knows running servers by id for the whole process, and `stop_all` ends every one, so tests that start servers take turns.

# Task 29: Managing players

**Depends on:** briefs 26 and 32, in `done/`.

**Builder:** Opus: it edits files a running server also writes and parses server output that changes between versions, and a wrong line sent to stdin runs as a command.

**Before you start:** run `brief-board guide`.

## Context

Brief 26 starts servers with the whitelist on, so friends are refused until added, and brief 32 gives them the Servers
screen. This brief adds a Players panel to each server's page on that screen: who may join (whitelist), who may run commands (operators), who is banned, kicking, and who is online. At the end the player adds a friend by name and the friend can join, with the server running or stopped.

Read [servers.md](../../wiki/servers.md) ("Player files", "Console commands", "Name to UUID", traps 1, 3, 4 and 8) and [launching.md](../../wiki/launching.md) (the offline UUID). Brief 26's `crates/core/src/server/console.rs` (the command box and its newline refusal), `process.rs` (the running state, ready line, `pending_op`) and dev CLI (`server start --send`), and brief 32's screen, define what this one calls. Prism runs no servers; nothing to read there.

## Decisions

- Two modes, by the server's state. Running: only console commands, never a file write; the answer is read from the console's success lines (servers.md table) and the panel reloads from the server's own `list`/`whitelist list` output only for the online list, while the lists on screen change when a success line arrives. Stopped: edit the JSON files directly, then the changes are there at the next start. Starting and Stopping disable the panel ("Wait for the server to finish starting."). In the dev CLI, running-mode
  operations go through brief 26's `server start <id> --send "whitelist add Steve"`; `server players` does only the
  stopped-mode file edits and `list`, since a second CLI process can't reach a running server.
- Whitelist on by default (brief 26 wrote `white-list=true`). A switch "Only listed players can join" sends `whitelist on` or `off` while running, or writes `white-list` to `server.properties` while stopped. Adding a name to the whitelist never changes it.
- Operators: one button "Make operator" and "Remove operator"; level 4 only, no level picker ("op" with the server's `op-permission-level`, default 4; when writing the file ourselves we write level 4 and `bypassesPlayerLimit: false`). An existing entry at another level is shown as "Operator (level N)" and removing works; it is never edited upward.
- Bans: "Ban" with an optional reason (no newlines, at most 200 characters), "Pardon", and "Kick" (running only, with an optional reason). IP bans are left out of the screen; `banned-ips.json` entries already present are kept untouched.
- Names are checked before anything is sent or written: 3 to 16 characters of letters, digits and `_`. The text "Names are 3 to 16 letters, digits or underscores." shows otherwise. A reason or a name holding `\n` or `\r` is refused before it reaches `console.rs`.
- Stopped-mode name to UUID: `GET https://api.minecraftservices.com/minecraft/profile/lookup/name/<name>` through brief 02's client (User-Agent included); 200 gives `{id, name}` (32 hex, add hyphens 8-4-4-4-12, keep the case from the answer); 404 says "No player named <name> exists." No bulk lookup: the files the server writes and the files we write always carry a `uuid`. Results are cached in `profiles.rs`, in memory and in a small `cache/profiles.json` (name lowercased to uuid and name, with the time looked up; entries older than 30 days are looked up again). A 429 or a network error reads "Can't look the name up right now. Try again in a minute, or start the server and add the player from its console." No fallback to `api.mojang.com`.
- When `online-mode=false` the UUID is the offline UUID (MD5 of `OfflinePlayer:<name>`, brief 07's `launch::offline::offline_uuid(name)`) and no lookup is made. When the mode is switched in brief 32's properties form, the lists keep their UUIDs; a player who flips online mode re-adds names.
- File edits keep unknown keys: each entry is a `serde_json::Value` object edited in place, the array order kept, written atomically (temp file in the server folder, rename, `.bak` not needed since the server rewrites them). A name matches case-insensitively; adding an existing player changes nothing and says "<name> is already on the whitelist."
- The panel reads `whitelist.json`, `ops.json` and `banned-players.json` when opened and when the server stops. Missing files are empty lists (they appear only after the first full start).
- Parsing `list`: the first two numbers on the line "There are N of a max of M players online: a, b" and the names after the colon split on `, `; zero players has an empty tail. Other success lines are matched by their stable part (`Added <name> to the whitelist`, `Removed <name> from the whitelist`, `Made <name> a server operator`, `Made <name> no longer a server operator`, `Banned <name>`, `Unbanned <name>`, `Kicked <name>`). A failure line starting with `Nothing changed.` or `Player is already whitelisted` / `Player is not whitelisted` shows the server's own line. Lines older than 1.13 (`Added <name> to the whitelist`, `Opped <name>`, `Banned player <name>`) are matched leniently; versions are read from the log, not guessed, and an unmatched answer after 3 seconds says "The server didn't confirm. Check the console."
- Commands carry no leading `/`. Operators bypass the whitelist, so "Make operator" does not need a whitelist entry; a ban beats the whitelist, and the panel notes it on a banned name.

## Files you OWN

- The `mod players;` and `mod profiles;` lines in brief 26's `crates/core/src/server/mod.rs` (architecture.md: a brief registers its own modules)
- `crates/core/src/server/players.rs` (lists, both modes, the response parser), `crates/core/src/server/profiles.rs` (lookup, cache, offline UUID), their tests, fixtures under `crates/core/tests/fixtures/server/` (the three JSON files with extra keys, lookup answers recorded through `xtask/src/fixtures.rs`, console lines from servers.md's table)
- `crates/core/src/endpoints.rs`: the Minecraft services base, only if absent
- `crates/app/src/screens/servers.rs` (the Players panel), its drawing in the toolkit glue, this brief's sentences in `crates/app/src/messages.rs`
- In `crates/cli/src/cmd/server.rs`: `server players <id> list|whitelist-add|whitelist-remove|op|deop|ban|pardon` (stopped mode only)
- `corpus/wiki/servers.md`, `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

`crates/core/src/server/` files other than the two above and their `mod` lines (call them), `crates/core/src/auth/`, other screens, `LICENSE`, `README.md`.

## What to do

1. `players.rs`: `PlayerLists::load(server_dir)`, per-mode operations returning a typed `Change`, and `parse_response(line) -> Option<Response>`.
2. `profiles.rs`: `lookup(name)`, the offline UUID through brief 07's `launch::offline::offline_uuid`, the cache.
3. The panel: four tabs (Whitelist, Operators, Banned, Online) with a name box and Add, a row per player with its button, and the switch.
4. Tests: every name rule (`ab`, a 17 character name, `a b`, `a\nb`, `Steve_1`); file edits keep unknown keys and order; a duplicate add; stopped add with a `wiremock` lookup (200, 404, 429 and the cache hit after); an offline server making the offline UUID with no request; running-mode commands against brief 26's stub server (the stub echoes the success line for each); `parse_response` on every line in the table, a failure line and an unknown line; `list` with 0, 1 and 2 players; a banned name noted on the whitelist; a cache entry older than 30 days looked up again.

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass.
- [ ] `cargo test -p prism-rust-core -- --ignored live_profile_lookup`: a real lookup of a well-known name returns a 32-hex id the code hyphenates, and a made-up name answers 404.
- [ ] With the owner's scratch server from brief 26 (owner step before the session; the builder never accepts the EULA): `server start <id> --send <command> ... --stop-after 30` for each command in servers.md's table, and `parse_response` matches each line the server prints; the builder puts each captured line in a fixture, and the outcome names any that could not be captured.
- [ ] On the same scratch server: a well-known name added while it is stopped (`server players <id> whitelist-add <name>`) appears in `whitelist.json` with its UUID and hyphens; then `server start <id> --send "whitelist add <another name>" --send "whitelist list" --stop-after 30` prints both names in the server's answer.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

Before the builder session: brief 26's scratch server exists in the WSL data folder with your own EULA acceptance (brief 26's owner step); give its id to the controller.

After the build, on the Windows PC: add a friend while the server is stopped and again while it runs, have them join, make them operator, kick and pardon them, and say what felt wrong.

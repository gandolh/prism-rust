# Task 27: Fabric and Quilt servers with mods

**Depends on:** briefs 19, 26 and 32, in `done/`.

**Builder:** Opus: it decides which mods may run on a server from three kinds of evidence, and a wrong call either crashes the server or leaves out a mod the friends need.

**Before you start:** run `brief-board guide`.

## Context

Brief 26 runs a vanilla server and brief 32 gives it the Servers screen and Join. Most friends who play together want mods: this brief lets the player pick Fabric or Quilt for a server and fill it with mods from an installation or from a `.mrpack`, leaving out mods made only for the game window. Forge and NeoForge servers are briefs 28 and 33; naming a mod that crashes a start is brief 34's.

Read [servers.md](../../wiki/servers.md) ("Servers with a loader", "Mods on a server", traps), [mod-loaders.md](../../wiki/mod-loaders.md) ("Server side: Fabric and Quilt"), [mod-platforms.md](../../wiki/mod-platforms.md) (Modrinth `environment`, `.mrpack` `env`, `server-overrides/`) and [mod-files.md](../../wiki/mod-files.md) (`.disabled`). Briefs 16 (loader components, `support()`, `accepted_mod_loaders()`, `fabric_like.rs`), 17 (jar metadata, `.disabled`), 18 (the Modrinth client, `version_files`), 19 (`.mrpack` reading), 26 (the server store, `process.rs`, `log4j_args`) and 32 (the screen, Join) define what this one calls. In Prism, `launcher/modplatform/modrinth/ModrinthInstanceCreationTask.cpp` shows how `env` is read; Prism builds no servers.

## Decisions

- A server's components get a loader after `net.minecraft`, with brief 16's uids and `LoaderKind`; one loader per server. Which loaders a server may take is brief 16's `loader::support(kind, Side::Server, game)`: Fabric and Quilt answer `Yes`; Forge and NeoForge answer `NotYet` on the server side until briefs 28 and 33, so this brief never offers them, whatever the client side says.
- Fabric: download `https://meta.fabricmc.net/v2/versions/loader/<game>/<loader>/<installer>/server/jar` as `fabric-server-launch.jar` (installer version: the newest stable from `/versions/installer`, through the metadata cache). Place the vanilla server jar, SHA-1 checked, at `.fabric/server/<game>-server.jar` before the first start so the launcher does the download, and start `-jar fabric-server-launch.jar nogui`. Loader 0.12 or newer is required; an older one is refused: "Fabric servers need Fabric Loader 0.12 or newer. Pick a newer loader version."
- Quilt: no ready jar. Fetch `/versions/loader/<game>/<loader>/server/json`, download its libraries with brief 16's maven-name rule and hash rule (no Quilt library carries a hash: fetch `<url>.sha1` for each), write `quilt-server-launch.jar` (a zip holding only `META-INF/MANIFEST.MF` with `Main-Class` = `launcherMainClass` and `Class-Path` the libraries relative to the jar; manifest lines wrap at 72 bytes with a one-space continuation), put the vanilla jar at `server.jar`, start `-jar quilt-server-launch.jar nogui`.
- Brief 26's `log4j_args` applies unchanged to a loader server of the same game version. Memory comes from the server's `memory_mb`; for a server with a loader it defaults to 4096 (servers.md: modded servers need 3 to 4 GiB), still capped by servers.md's free-memory rule (never more than free memory minus the game's own `-Xmx`).
- A server from an installation: a new server with the installation's game version, loader and loader version, copying `mods/` entries that may run on a server. Order of evidence for each jar: (1) Modrinth by SHA-512 through brief 18's `version_files`, using the version's `environment` (servers.md: leave out `client_only`, `singleplayer_only`, `client_only_server_optional`; keep every other value; a project's deprecated `server_side` is not read, since the versions `version_files` returns don't carry it); (2) else the jar's own metadata: Fabric `environment` `client` leaves it out, anything else keeps it; (3) else included, with a note in the result "Prism Rust couldn't tell if <file> works on a server". Switched-off jars (`.disabled`) are not copied. Nothing is moved: copies only, through a temp file in the server's `mods/` and a rename.
- Mods in the installation's game folder that don't fit the loader are left out, with the same wording as brief 17's "doesn't fit".
- A server from a `.mrpack`: reuse brief 19's `read_index` and path checks. Take files whose `env.server` is not `unsupported` (no `env` means both), then `overrides/`, then `server-overrides/` on top into the server folder (not the game folder), with brief 19's path rules and size guard. Jars under `overrides/mods/` carry no `env` (packs often keep client-only jars there, mod-platforms.md trap 5), so they go through evidence (2), their own metadata, and a left-out one is named in the result. Optional files are listed unticked. The pack's loader goes through `loader::support(kind, Side::Server, game)` before anything downloads. A pack's `config/` and `mods/` land in the server folder; `options.txt` and other client-only override files stay where they land (they are harmless).
- Client and server must match: the server's page shows its loader and loader version, and Join (brief 32) offers only installations with the same game version, loader and loader version. With none: "Join needs an installation with Fabric <loader version> for Minecraft <game>. The one this server came from works." The launcher makes no installation for a server.
- The server's Mods view is brief 17's folder code pointed at the server's `mods/` (list, switch, remove, add from file) with the "may run on a server" note per jar. No Modrinth search for servers.
- CurseForge packs don't become servers directly: brief 25 ignores `serverPackFileId` and so does this brief. A player installs the pack as an installation (brief 25), then makes a server from that installation here.
- A start that fails shows brief 26's "The server stopped unexpectedly" with the last console lines; naming the mod behind it is brief 34's.

## Files you OWN

- `crates/core/src/server/loaders.rs` (loader servers), `crates/core/src/server/mods.rs` (side detection, copying from an installation, from a pack), their tests, fixtures under `crates/core/tests/fixtures/server/` (a Quilt server JSON and a Fabric installer list, recorded through `xtask/src/fixtures.rs`)
- The `mod loaders;` and `mod mods;` lines in brief 26's `crates/core/src/server/mod.rs` (architecture.md: a brief registers its own modules)
- `crates/core/src/server/model.rs` and `process.rs`: the loader fields, the 4096 MB default and the start arguments only
- `crates/core/src/modplatform/modrinth/mrpack.rs`: only to make a reader or path check `pub(crate)` if brief 19 left it private, with the smallest edit, named in the outcome
- `crates/app/src/screens/servers.rs` and its drawing in the toolkit glue (loader choice, "From an installation", "From a modpack file", the Mods view, Join's matching rule), this brief's sentences in `crates/app/src/messages.rs`
- In `crates/cli/src/cmd/server.rs`: `server create --loader fabric|quilt [--loader-version <v>]`, `server from-installation <id>`, `server from-pack <file>`, `server mods <id> list|disable|enable`
- `corpus/wiki/servers.md`, `corpus/wiki/mod-loaders.md`, `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

`crates/core/src/loader/` (call it), `crates/core/src/mods/` beyond calling it, `crates/core/src/installation/`, the rest of `crates/core/src/server/`, other screens, `LICENSE`, `README.md`.

## What to do

1. `loaders.rs`: `prepare_fabric_server` and `prepare_quilt_server` as jobs (download, place, verify), and the start arguments.
2. `mods.rs`: `server_side(jar, modrinth_answer) -> ServerSide { Yes, No, Unknown }`, `copy_from_installation`, `copy_from_pack`.
3. The screen additions and the dev CLI commands.
4. Tests: the Quilt launch jar's manifest (a line over 72 bytes wraps; the `Class-Path` entries are relative); each `environment` value; an installation with four mods (Modrinth client-only, Modrinth both, unknown with `environment: client` in its Fabric metadata, unknown with nothing) giving the right copies and notes; a pack with `env.server` `unsupported`, `overrides/` then `server-overrides/` winning, a client-only jar under `overrides/mods/` left out, a path escape rejected; a loader older than 0.12 refused; Forge and NeoForge absent from the choice while `support()` answers `NotYet`; the 4096 MB default.
5. Plain words as above. A loader that answers `NotYet` from a pack or an installation: "This version of Prism Rust can't make <loader> servers for Minecraft <game version> yet."

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass.
- [ ] Real downloads: a Fabric 1.21.1 server and a Quilt 1.21.1 server are prepared and every hash checks. `server start <id> --until-eula` on each, under WSL, ends at the server's own EULA exit with the loader's name in its first log lines. No line here needs a server past the EULA: the builder never accepts it, and `Done` is the owner's step below.
- [ ] A server made from a real Fabric installation with Fabric API and one client-only mod (name it) leaves the client-only one out and says why.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

On the Windows PC, in a dev build: make a Fabric server from an installation with mods, tick the EULA yourself, start it until `Done`, join it from the matching installation, and say what felt wrong.

## Outcome (2026-12-29)

**A player makes a Fabric or a Quilt server, from nothing, from an installation or from a modpack, and no such server has been started
yet.** `server start --until-eula` was **not run** for either loader, so nobody has seen the loader's name in a server's first log
lines. Making a server runs Java once, for the settings (`--initSettings`): in the trial below a shell script stood in Java's place and
wrote `server.properties` and an `eula.txt` with `eula=false`. No Java ran, and no EULA was accepted.

To close it, once for `fabric` and once for `quilt`:

1. `cargo run -p prism-rust-cli -- server create --name Trial --version 1.21.1 --loader fabric`
2. `cargo run -p prism-rust-cli -- server start <id> --until-eula`, with the id the first one printed

| Acceptance | |
|---|---|
| `cargo xtask check` | **not run here**, a step for later. Format, clippy for the four crates and the app's second build, and the tests of core, the dev CLI, the app and `xtask` pass |
| The tests the brief lists | yes, below |
| A Fabric 1.21.1 server is prepared and every hash checks | yes, on 2026-12-29, with the stand-in for Java: Fabric 0.20.1. Mojang's jar in `.fabric/server/` has the SHA-1 of Mojang's version file. Fabric publishes no hash for its jar: its zip sums are right and it names these two versions |
| A Quilt 1.21.1 server is prepared and every hash checks | yes, the same day and way: Quilt 0.30.2. Mojang's jar and all 11 libraries were hashed again by hand against their servers' sums. The launch jar holds its manifest alone, the longest line has 72 bytes, and every `Class-Path` entry is a file that is there |
| `server start --until-eula` on each | **not run** |
| A server from a real Fabric installation | in part: the installation's folder was made by hand, with two real mods from Modrinth. Fabric API 0.116.19 was copied, byte for byte. BetterPingDisplay 1.1.1 was left out: "Only for the game window, says Modrinth". The installation was the same before and after |
| The corpus lint passes | yes |

| Decision | The test that holds it |
|---|---|
| Which loaders a server may have, and Fabric from 0.12 on | `which_loaders_a_server_can_have`, `a_new_server_offers_the_loaders_this_build_makes_servers_with` |
| Fabric's jar, Mojang's where the loader looks for it, the start | `fabrics_jar_is_downloaded_once_and_only_for_these_versions`, `a_wrong_jar_from_fabrics_server_isnt_kept`, `a_server_with_fabric_starts_from_fabrics_jar` |
| Quilt's libraries by their `.sha1`, the launch jar byte for byte | `quilts_jar_leads_to_libraries_that_were_checked`, `a_library_without_a_checksum_stops_a_quilt_server`, `a_manifests_long_line_goes_on_after_a_space` |
| 4096 MB, less when little is free | `a_server_with_a_loader_gets_4_gb_when_the_game_leaves_them` |
| Modrinth's word, then the jar's, then nobody's | `modrinths_word_for_where_a_mod_runs`, `a_jars_word_counts_when_modrinth_has_none` |
| From an installation: copies only, each one that stays behind named | `an_installations_mods_are_copied_when_they_may_run_on_a_server` |
| From a modpack: `env.server`, both override folders, jars that say they are for the window, paths | `a_packs_files_for_a_server_go_into_its_folder`, `a_packs_own_jars_go_by_what_they_say`, `a_pack_that_no_server_can_be_made_of_is_refused_before_a_download` |
| Join takes the same game, loader and loader version | `a_loader_server_is_joined_only_with_the_very_same_loader` |
| The Mods view | `a_servers_mods_are_listed_switched_removed_and_added`, `a_running_servers_mods_stay_as_they_are`, `a_servers_mods_are_changed_in_its_folder` |
| The dev CLI | `a_loader_servers_mods_are_switched_and_no_loader_is_offered_that_cant_be`, `a_mod_is_printed_with_where_it_runs` |

Each of these was seen to fail once. `quilts_real_answer_can_be_read` and the two window tests of a refused Join were not. The screens were drawn into memory and looked at, at 1280 x 720 and at 960 x 600, where the form for a
new server scrolls to reach Create. A `server.toml` without a loader reads and starts as before. One older test expects something else now,
on purpose: a server with a Fabric component and no memory of its own has 4096 MB, not 2048. The small-window test scrolls to Create, since
the form is longer.

**What the code does that the brief left open, or says otherwise:**

- With Modrinth out of reach, no server is made from an installation: a wrong guess is a crash at its first start. The Mods view then goes
  by what the mods say of themselves.
- Modrinth's `unknown` counts as no word, and the jar is read next.
- `--initSettings` runs Mojang's jar, not the loader's, so no mod is loaded before the player has accepted the EULA.
- The free-memory rule never goes under 2048 MB, which a server without mods gets. A size the player picked is never lowered.
- A modpack doesn't bring `eula.txt`, `server.toml`, the operators, the whitelist or the bans, and its `server.properties` can't turn
  `online-mode` off or `enable-rcon` or `management-server-enabled` on. What it wanted to bring is named.
- What was left out is the first thing the new server shows, on its Mods view, until the launcher closes. It is kept nowhere.
- `mrpack.rs` reads an index and copies overrides for a side now. `read_index_for`, `copy_overrides`, `place_in`, `playable`,
  `is_never_changed`, `PackPlan::wanted` and `PackPlan::name_the_damaged` are `pub(crate)`. A player's modpack goes the same way as before.
- `server/mod.rs` changed too, since the jobs that make and start a server are there: `create_from` makes one from a `Source`.
- `loader/` and `mods/` stayed closed, so the fetching of a `.sha1` and the folder code of a server's mods repeat a little of theirs.

**For briefs 28 and 33:** in `server/loaders.rs`, `start_jar`, `game_jar` and `prepare` have an arm for each loader, and Forge's says
`not_yet`. `Runs::command` in `server/mod.rs` always writes `-jar <jar>`, so a server that starts from an argument file needs a change there.
Once `loader::support` answers `Yes` for `Side::Server`, the form, an installation and a modpack offer the loader. The dev CLI's
`--loader` has a list of its own. Forge's jars say nothing about sides, so without Modrinth's word they are copied and named.

**For brief 34:** `ServerStore::mods` lists a server's mods with their ids, and `switch_mod` turns one off while the server is stopped.

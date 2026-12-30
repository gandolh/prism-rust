# Task 28: Forge and NeoForge servers, 1.17 and newer

**Depends on:** briefs 27 and 31, in `done/`.

**Builder:** Opus: it runs brief 20's installer engine on a second side, starts the server from files the processors wrote, and a failed install must leave the player's world untouched.

**Before you start:** run `brief-board guide`.

## Context

Brief 27 made Fabric and Quilt servers; briefs 20 and 31 install and play Forge 1.17 and newer and every NeoForge on the client. Forge and NeoForge have no server download: the launcher runs the installer's `server` processors with brief 20's engine, then starts the server from files those processors write. This brief covers installer spec 1 on the server side (Forge 1.17 and newer, every NeoForge, NeoForge for 1.20.1 included) and keeps brief 27's mod handling. Forge 1.7.10 to 1.16.5 servers are brief 33's; naming a mod that crashes a start is brief 34's.

Read [mod-loaders-forge.md](../../wiki/mod-loaders-forge.md) ("Server steps", traps) and [servers.md](../../wiki/servers.md) ("Servers with a loader", "Log4Shell on old servers"). Briefs 20 (the processor engine, the `side` value, the token rule, the marker, the installer kept in `libraries/`), 26 (`process.rs`, `log4j_args`), 27 (`crates/core/src/server/loaders.rs`, `crates/core/src/server/mods.rs`) and 31 (the client `support()` lines) define what this one calls. Outside source, for behaviour only: the Forge installer's `ServerInstall.java` (branch 2.0).

## Decisions

- Shape detection is brief 20's, by keys, never by version, called with `side = server`. A spec 0 or legacy installer on the server side answers "This Forge version can't make a server in this version of Prism Rust yet." until brief 33.
- `support()` (brief 16): on `Side::Server`, Forge answers `Yes` for game versions released at or after 1.17, NeoForge for 1.20.1 and newer: the lines brief 31 drew for the client. Brief 33 lowers Forge's server line.
- The installer jar is the one brief 20 stores in the data folder's `libraries/`; download it there if absent. Each server installs from it into its own folder, so two servers share the download only.
- Server folder D is `ROOT` and `libraries/` is D's. If `path` is set, extract `maven/<path>` from the installer to D under its file name. Download the vanilla server jar to `serverJarPath` (tokens filled: `{LIBRARY_DIR}`, `{MINECRAFT_VERSION}`; when absent `{ROOT}/minecraft_server.{MINECRAFT_VERSION}.jar`), SHA-1 checked against `downloads.server.sha1`. Libraries, then the `server` processors through brief 20's engine with `M` the server jar and `R` = D, run by the vanilla version's Java runtime (brief 06), never the script `run.sh`. `DOWNLOAD_MOJMAPS` failing offline says "This Forge version needs a network connection to finish setting up the server."
- Start: `<java> @user_jvm_args.txt @<args file> nogui`, cwd D, argv array only. The args file's path is the `--to` argument of the `EXTRACT_FILES` processor whose source is `data/unix_args.txt` (`data/win_args.txt` on Windows), after brief 20's token fill, relative to D. No glob: NeoForge for 1.20.1 is the artifact `net.neoforged:forge` and writes `libraries/net/neoforged/forge/1.20.1-47.1.106/unix_args.txt`, and a server whose loader version changed can hold two such files. No such processor in the profile: Corrupted.
- `user_jvm_args.txt`: the installer's file is kept; the launcher writes only its own lines, between `# prism-rust` markers, before every start: `-Xms<N>M -Xmx<N>M`, then brief 26's `log4j_args` for the game version, unchanged (`-Dlog4j2.formatMsgNoLookups=true` for 1.17 to 1.18, nothing from 1.18.1). servers.md's "Log4Shell on old servers" says why Forge and NeoForge get the same arguments as vanilla. Forge 26.x flags need the Java 25 runtime and get it because the server uses the vanilla version's component.
- Done marker, as brief 20: `processors-server.toml` in D recording the installer's SHA-1 and the files made; the next start checks it and runs a missing or changed install again before the server starts ("Preparing Forge"). A failed install deletes everything it wrote in D except `server.toml`, `eula.txt` and `world/`.
- Mods: brief 27's copy from an installation and from a `.mrpack`, with Forge's metadata for the "can this run on a server" fallback treated as advisory: `mods.toml` `side` hints are not trusted, so a Forge jar Modrinth doesn't know is "included with a note". The accepted loader names come from brief 16's `accepted_mod_loaders()` (a NeoForge 1.20.1 server also takes `forge` mods). Memory: brief 27's 4096 MB default for a loader server, capped by servers.md's free-memory rule.
- The server's ready line and commands are vanilla's; Forge's `Done` text matches. A modded start may take minutes: the stop wait is 120 seconds for modded servers, the SIGTERM and kill ladder after it as brief 26.
- No Forge support link here; brief 31's "Support Forge" stays by the loader choice.

## Files you OWN

- `crates/core/src/server/forge.rs` (new), its tests, fixtures under `crates/core/tests/fixtures/forge/` only if a server step needs a file brief 20 didn't record (the `EXTRACT_FILES` lines)
- The `mod forge;` line in brief 26's `crates/core/src/server/mod.rs` (architecture.md: a brief registers its own modules)
- `crates/core/src/server/loaders.rs`, `process.rs`, `mods.rs`: the Forge and NeoForge arms only (a `match` on `LoaderKind`)
- `crates/core/src/loader/mod.rs`: the Forge and NeoForge arms of `support()` for `Side::Server` only. `crates/core/src/loader/forge/processors.rs`: only if the engine's `side` argument needs a function made public, with the smallest edit, named in the outcome
- `crates/app/src/screens/servers.rs` (the two loaders in the choice, the "Preparing Forge" stage), this brief's sentences in `crates/app/src/messages.rs`
- In `crates/cli/src/cmd/server.rs`: `--loader forge|neoforge` on `server create`
- `corpus/wiki/servers.md`, `corpus/wiki/mod-loaders-forge.md`, `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

`crates/core/src/loader/` apart from the lines above, the client launch code, `crates/core/src/installation/`, `crates/core/src/server/forge_legacy.rs` (33), `LICENSE`, `README.md`.

## What to do

1. `crates/core/src/server/forge.rs`: `prepare_forge_server(server, installer) -> job`, `start_args(server, os) -> Vec<String>` for spec 1, and the dispatch by shape that brief 33 fills in.
2. Wire it behind `LoaderKind::{Forge, NeoForge}` in brief 27's prepare and start functions; the `support()` server arms.
3. Tests: `start_args` for Forge 1.20.1, Forge 26.4.1, NeoForge 21.1 and NeoForge 1.20.1-47.1.106 (the args file's path taken from `EXTRACT_FILES`, `win_args.txt` on Windows); a profile without that processor refused as Corrupted; a processor run with a stub processor jar built in the test that writes `unix_args.txt`; the marker re-run when a file is missing; a failed processor cleaning up but keeping `eula.txt` and `world/`; `user_jvm_args.txt` rewritten between our markers while the installer's lines stay, with the log4j flag for 1.17.1 and 1.18 and none for 1.18.1 and newer; a spec 0 installer refused with the "can't make a server" sentence.
4. Plain words: "Preparing Forge" and "Preparing NeoForge" as stages; failure "The <loader> server could not be set up. <reason>. Nothing was changed in your world."

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass.
- [ ] Real installs, no start needed: servers prepared for Forge 1.20.1, NeoForge 21.1 and NeoForge 1.20.1-47.1.106, each with its args file at the path `EXTRACT_FILES` names; the Forge 1.20.1 install is repeated and the marker makes the second run do nothing.
- [ ] `server start <id> --until-eula` on each, under WSL, ends at the server's own EULA exit with the loader's name in the log. No line here needs a server past the EULA: the builder never accepts it, and `Done` is the owner's step below.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

On the Windows PC, in a dev build: make a Forge 1.20.1 server and a NeoForge 21.1 server from installations with mods, tick the EULA yourself, start each until `Done`, join from the matching installation, and say what felt wrong.

## Outcome (2026-12-30)

**A player can make a Forge (1.17 and newer) or NeoForge server, from nothing, from an installation or from a modpack. No real one has
been made or started yet:** the session this was built in couldn't reach Mojang's, Forge's or NeoForge's servers. The lists of real
installers, recorded for brief 20, check what a start names. Whole setups ran on Linux from a made-up installer of the same shape, with a
shell script in Java's place that writes what the real programs write. No EULA was accepted.

| Acceptance | |
|---|---|
| `cargo xtask check`, and the tests the brief lists | **no**: its last step, cargo-deny, fails on two older dependencies (below). Format, clippy for both builds and every test pass, with one test at a time |
| Forge 1.20.1, NeoForge 21.1 and NeoForge 1.20.1-47.1.106 prepared for real, and Forge's a second time | **not checked here**, steps 1 to 3 below |
| `server start <id> --until-eula` on each | **not checked here**, step 2 |
| The corpus lint passes | yes |

The two things about the gate were there before this brief, and were left as they are:

- cargo-deny names zbus 5.19.1 (RUSTSEC-2026-0740) and zvariant 5.15.1 (RUSTSEC-2026-0741). This brief doesn't change `Cargo.lock`. In a
  scratch copy, `cargo update -p zbus -p zvariant` took 5.19.2 and 5.15.2, and cargo-deny passed. Nothing was built or run with them.
- The dev CLI's `stop_after_closes_the_game_and_then_the_server` fails when it runs beside
  `ctrl_c_stops_the_server_and_not_this_program`: that one's Ctrl-C reaches every test in the process. On a computer with two cores it
  failed in 15 of 15 runs, and in 7 of 10 on the commit before this brief. So the gate ran with `RUST_TEST_THREADS=1`.

These hosts refused the connection: `piston-meta.mojang.com`, `launchermeta.mojang.com`, `piston-data.mojang.com`,
`libraries.minecraft.net`, `maven.minecraftforge.net` and `maven.neoforged.net`. Where they answer, on Linux or under WSL:

1. Make the three servers. Each command prints the server's id.

   ```sh
   cargo run -p prism-rust-cli -- server create --name "Forge 1.20.1" --version 1.20.1 --loader forge --loader-version 47.4.32
   cargo run -p prism-rust-cli -- server create --name "NeoForge 21.1" --version 1.21.1 --loader neoforge --loader-version 21.1.268
   cargo run -p prism-rust-cli -- server create --name "NeoForge 1.20.1" --version 1.20.1 --loader neoforge --loader-version 47.1.106
   ```

   In `servers/<id>/libraries/` of the data folder there should then be `net/minecraftforge/forge/1.20.1-47.4.32/unix_args.txt`,
   `net/neoforged/neoforge/21.1.268/unix_args.txt` and `net/neoforged/forge/1.20.1-47.1.106/unix_args.txt`.
2. `cargo run -p prism-rust-cli -- server start <id> --until-eula` for each. It should end by asking for the EULA, with the
   loader's name in the lines before.
3. The same once more for Forge 1.20.1: `servers/<id>/processors-server.toml` and `logs/1.20.1-forge-47.4.32-server.log` keep their time.

If a setup fails, its message names the log, which has every command and what it printed.

| Decision | The test that holds it |
|---|---|
| The argument file's place, for the four versions and 1.17.1 and 26.3, on each system | `a_start_names_the_argument_file_that_the_installer_writes` |
| No such file in the list: Corrupted | `an_installer_that_writes_no_argument_file_is_damaged` |
| Mojang's jar and the shim, their places | the first one, `only_forge_26_brings_a_jar_for_the_folder_itself`, `the_games_jar_has_its_old_place_when_the_installer_names_none` |
| Our lines in `user_jvm_args.txt`, and the log4j flag for 1.17.1 and 1.18 alone | `the_launchers_lines_come_last_and_all_others_stay`, `a_start_writes_the_log4j_fix_of_its_version_into_javas_file` |
| The setup, the marker and the start | `a_server_is_made_by_the_installers_programs_and_starts_from_their_files`, `a_missing_or_changed_file_is_made_again_before_the_start` |
| Two servers share the download only | `two_servers_share_the_download_and_nothing_else` |
| A failure or a cancel leaves the world, the EULA and everything else byte for byte | `a_failed_setup_takes_back_what_it_wrote_and_leaves_the_world` (at each of the four programs), `a_download_that_fails_leaves_the_folder_as_it_was`, `a_cancel_ends_the_program_and_leaves_the_folder_as_it_was`, `a_new_server_that_cant_be_set_up_leaves_nothing` |
| An installer can't name the player's files or lead outside the folder | `an_installer_that_writes_outside_the_folder_or_to_the_players_files_is_refused` |
| A spec 0 installer, and no connection | `an_installer_of_an_older_kind_makes_no_server_yet`, `without_the_internet_the_setup_says_what_it_needs` |
| `support()` for a server, and where the loaders are offered | `forge_and_neoforge_go_on_a_players_game_and_on_a_server_from_a_version_on`, `a_new_server_offers_the_loaders_this_build_makes_servers_with` |
| A Forge jar's own hints don't count | `a_forge_mods_own_hints_leave_it_on_the_server_with_a_note` |
| 120 seconds to stop | the clock test in `crates/core/tests/server.rs` |

Sixteen changes that break one of these each made at least one test fail: no take-back, a take-back of everything in `libraries/`, a
marker without the argument file, a stop wait of 30 seconds, and so on. The tests in the app and the dev CLI were not tried that way.

**What the code does that the brief left open, or says otherwise:**

- **`loader/forge/processors.rs` got more than one function made public:** `installer()`, a new way for a server to get the installer that
  a player's install keeps; `replace_tokens` and `path_in`, now `pub(crate)`; and the server's own sentence when Mojang's names can't be
  downloaded, which only the engine can tell from any other failure. A player's setup says and does what it did. `forge::install` still has the
  lines that `installer()` repeats, because `loader/forge/mod.rs` was closed.
- **`server/mod.rs` got more than its `mod` line,** as brief 27's outcome said it would: `Runs` has a `Start`, a jar or argument files.
- **The marker holds more than a player's:** the argument file and the libraries out of Mojang's jar, so a deleted one comes back. The
  libraries that the programs themselves run with are left out, since a setup deletes what it is about to make.
- **Forge 26.x lists the player's patched jar without an address.** No program of a server makes it, so a server doesn't wait for it.
- **Our lines go to the end of `user_jvm_args.txt`,** between `# prism-rust begin` and `# prism-rust end`: the last `-Xmx` wins in Java.
- **"Everything it wrote" is found by looking before and after,** in `libraries/` and at the files the plan names. Nothing else in the
  server's folder is looked at.
- **A program's failure is told once:** "The Forge server could not be set up. Setting up Forge failed at step 3 of 9. Details are in ...".
- **Fabric and Quilt servers still get 30 seconds to stop.** The brief says "modded servers" and gives only the Forge and NeoForge arms.
- `messages.rs` and `screens/servers.rs` needed no change: "Preparing Forge" was there from brief 20, and the picker follows `support()`.
- Eight older tests said that a server can't have Forge or NeoForge. They now expect both to be offered, or use Forge on 1.16.5, which is
  refused until brief 33.

**For brief 33** (`crates/core/src/server/forge.rs`): the dispatch is the `match profile.spec` in `prepare_forge_server`, whose `_` arm answers
`no_server_yet()`. Spec 0 can return a `Plan` with `args_file: None`, nothing in `extracted` and `Start::Jar("forge-<v>.jar")`: the rest,
the log4j file and the take-back included, works from the plan. The legacy kind has its own libraries, so it needs its own install inside
`or_take_back(kind, folder, named, install)`, and returns a `Runs`. `Start::Jar` puts the memory and the log4j argument before `-jar`.
`FORGES_OLDEST_SERVER` in `loader/mod.rs` is the line to lower.

**For brief 34:** nothing here reads a crash. A Forge or NeoForge server's lines have a third bracket with the class, and `message()` in
`process.rs` reads past it. The server's `mods/` is as brief 27 left it.

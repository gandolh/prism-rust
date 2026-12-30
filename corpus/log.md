# Log

## [2026-12-21] resume | Paused at 14:13 by the owner, mid brief-writing; claims below may have moved on: check them before acting

- **Done:** repo, README and LICENSE (GPL-3.0-only, Prism's text); corpus skeleton; owner calls: product name
  "Prism Rust", friends outside the home network left for later (blocked todo). Spine pages written: overview,
  decisions, glossary, status (the 27-brief roadmap), open-questions, architecture. Research pages finished and
  spot-checked: engineering, ui-toolkit, launching, java-runtime, sign-in.
- **Unreviewed:** mod-loaders, mod-loaders-forge, mod-loaders-forge-legacy, mod-platforms, mod-platforms-curseforge
  and mod-files came from a research run stopped at the pause, part-way through corrections to the CurseForge page.
  Re-check them before a brief rests on them.
- **Not started:** servers.md and prism-reference.md (their research run was stopped); the review of the spine
  against the owner's request (stopped); every brief file (none written yet).
- **Working tree:** one commit before this checkpoint (README and LICENSE); this checkpoint commits the rest. No
  push yet; the remote is empty.
- **Checks:** `bash corpus/lint.sh` fails only on routing.md's link to the missing prism-reference.md, plus
  warnings for paths that are prose.
- **Next:** finish servers and prism-reference, review the spine, write the 27 briefs in three batches, review
  them, then push and sync the board. The owner says when to resume.

## [2026-12-21] decision | The plan reworked after its review: offline in dev builds, 30 briefs

A reviewer read the plan against the owner's request. Changes: the app gets an offline profile in dev
builds (cargo feature `dev-offline`, never in a release) so the window plays before Mojang approves
sign-in ([decisions.md](wiki/decisions.md), revisited); Windows builds move to brief 04; milestone 1
covers 1.13 and newer, 1.7.10 to 1.12.2 gets brief 12, older versions are left out; sign-in, Forge and
modded servers are split; joining your own server merges into the vanilla-server brief; per-mod
metadata files and modpack updates are left out; the toolkit spike is trimmed to what runs here and
gets its picking rule ([ui-toolkit.md](wiki/ui-toolkit.md)); the User-Agent commits no account name.
The roadmap is now 30 briefs ([status.md](wiki/status.md)).

## [2026-12-21] todo | Briefs 01 to 30 written

Thirty briefs filed in the order of [status.md](wiki/status.md): 01 to 14, 16 to 23 and 26 to 30 in
`briefs/todo/`; 15 (waits on Mojang's approval of the Azure app), 24 and 25 (wait on a CurseForge API
key) in `briefs/blocked/`. Milestone 1 (01 to 07) ends with vanilla playable from one dev CLI command;
brief 09 adds the window. The server research gained the Log4Shell fixes old vanilla servers need
([servers.md](wiki/servers.md)). Two reviewers read the briefs next.

## [2026-12-21] decision | The briefs reviewed: fixes applied, 35 briefs

Two reviewers read briefs 01 to 15 and 16 to 30 against the research pages, Prism's code and live
answers. Fixed: Fabric and Quilt answer "no loader for this version" with 400 and 404, not an empty
list; Quilt libraries carry no hash; NeoForge for 1.20.1 writes its args file under
`net/neoforged/forge`; the clock-wrong check had to look inside `io::Error`; a runtime in use can't be
swapped on Windows; the dev CLI drives a server from one foreground process; the error sentences live
in core. Split for size: 20 and 31 (installing and playing Forge), 26 and 32 (the server core and its
screen), 28 and 33 (modern and old Forge servers), 34 (a modded server that won't start), 14 and 35
(accounts core and the Accounts screen). Joining your own server keeps the window-closes rule; the
player adds friends from the game's chat as the server's operator. Builders run one at a time in this
repo. The roadmap is now 35 briefs ([status.md](wiki/status.md)).

## [2026-12-21] resume | Briefs written, reviewed and pushed; nothing built: start with brief 01

State at the end of the brief-writing session: 35 briefs (32 in `briefs/todo/`, 15, 24 and 25 in
`briefs/blocked/`), pushed to the remote's `main` and synced to the board. No code exists yet;
`bash corpus/lint.sh` is clean. The earlier pause entry at the top of this log is closed by this one.
Build one brief at a time, in the order of [status.md](wiki/status.md), which is not the numeric order
(31 to 35 sit beside the briefs they were split from). Owner steps that come before a builder session:
the Microsoft licence answer before brief 04, a warning before any run that opens Minecraft on the
Windows desktop, and the owner's own EULA click on scratch servers before 29, 32 and 34. Next: brief 01.

## [2026-12-22] done | Brief 01: the workspace, the gate and the data folder

The first code. Core has the data folder, `settings.toml`, errors with the words a player reads, atomic
writes, the one-launcher lock and daily log files; the dev CLI has `paths`; the app is an empty `main`.
`cargo xtask check` passes from a clean clone with 31 tests. Two calls the brief left open: with
`--data-dir` or `portable.txt` the cache sits inside that folder on every system, and a held file is tried
five times in all. The brief's outcome note lists the public API. The Windows-only code waits for brief
04 to compile it. Next: brief 02.

## [2026-12-22] done | Brief 02: the HTTP client and the download engine

Core can download. Jobs report progress and events and can be cancelled; one HTTP client carries the
User-Agent and sends every URL through `Endpoints`; the engine downloads up to 16 files at once, hashes
them as they arrive, names them only when they are right, tries again, and resumes files over 8 MiB. The
dev CLI has a hidden `download`. A 66 MB file from Mojang took 15 MB of memory. Checked by hand too: a full
disk, an expired certificate on a real handshake and a dead proxy each give their own sentence and leave
nothing behind. `cargo xtask check` passes with 79 tests. The brief's outcome note has the public API.
Next: brief 03.

## [2026-12-22] done | Brief 03: versions, version files and rules

Core reads Mojang's version list and version files, decides per platform which libraries and arguments
apply, and merges a loader's file into the version it inherits from. What it reads is saved, so a later
start works without a network. `versions` in the dev CLI lists every version as playable, later or not
supported, and `cargo xtask fixtures` records Mojang's files for the tests (16 files, 668,626 bytes). The
recorded files corrected two lines of [launching.md](wiki/launching.md). `cargo xtask check` passes with 116
tests. Nothing ran on Windows yet. The brief's outcome note has the public API. Next: brief 04.

## [2026-12-22] done | Brief 04: Windows builds from this machine

Prism Rust runs on Windows. `cargo xtask win` builds the dev CLI and the app in WSL with llvm-mingw, puts them
in a folder on the Windows drive and runs the dev CLI there: `versions` prints the same list as on Linux.
`cargo xtask win test` runs the core's tests on Windows, and all 106 passed without a change to the core. The
owner rejected Microsoft's license for its CRT and SDK, so there is no MSVC build
([decisions.md](wiki/decisions.md)). `cargo xtask check` passes with 119 tests. Next: brief 05.

## [2026-12-22] maintenance | Windows builds have their own page

engineering.md had reached the lint's 200 lines, so its section on Windows builds is now [windows-builds.md](wiki/windows-builds.md). decisions.md no longer quotes Microsoft's licence: the quote couldn't be found on Microsoft's pages.

## [2026-12-22] done | Brief 05: game files for 1.13 and newer

`install <version>` in the dev CLI puts the client jar, the libraries, both styles of natives, the assets and
the logging config on disk, in the official layout, and returns the classpath, the natives jars and the logging
argument for brief 07. 26.4.1 (613 MB) and 1.16.5 installed from Mojang and every file rehashed against the
version files. A second run downloads nothing. `cargo xtask check` passes with 137 tests, and the core's tests
pass on Windows. The brief's outcome note has the public API. Next: brief 06.

## [2026-12-22] done | Brief 06: Java runtimes from Mojang

`java <version>` in the dev CLI installs the runtime a version names, or `jre-legacy`, and prints the path of
its java. Java 25 and Java 8 ran on Linux, Java 25 on Windows. A newer runtime goes in beside the old one, and
Windows was seen to refuse the swap while a file in the old one is open. `cargo xtask check` passes with 149
tests, and the core's tests pass on Windows. Next: brief 07.

## [2026-12-22] maintenance | A job can load a version

`Client::retry` took an `AsyncFn` and held a `&dyn Error` across its wait, so no future that reached it was `Send`: `Version::load` and the Java index couldn't be awaited inside `spawn_job`. It takes a plain function now, brief 06's `block_on` is gone, and a test stops compiling if it comes back.

## [2026-12-22] done | Brief 07: vanilla starts from the dev CLI

`launch <version> --offline <name>` in the dev CLI installs what is missing and starts the game, through the one core
job the app will use too. 26.4.1 reached its title screen's log lines on Windows and under WSLg, 1.16.5 under WSLg, and
the game's output lands in `logs/launcher-output.log` as plain lines. [launching.md](wiki/launching.md) has the check
that later briefs reuse. `cargo xtask check` passes with 171 tests. Milestone 1 is built; the owner plays once on the
Windows PC. Next: brief 08.

## [2026-12-22] research | What to take from Horizon's launcher

Horizon, a Minecraft rewrite in Rust, ships its own launcher for the real game. [horizon-2026-12.md](wiki/horizon-2026-12.md)
says what is worth taking: eight details for unbuilt briefs, an explicit unlock in the data lock (the fault was reproduced),
and whether screen readers should count in brief 08's choice. No new feature. The briefs aren't changed yet: the owner
decides. sign-in.md now says that Microsoft doesn't revoke an older refresh token.

## [2026-12-22] decision | Horizon's details go into the briefs; no screen readers yet

The owner said yes to the details in [horizon-2026-12.md](wiki/horizon-2026-12.md): briefs 10, 13, 14, 15, 18, 19, 23, 24,
26, 30 and 35 changed, and no new brief was needed. Brief 10 also measures 6 against 16 downloads at once. The data lock
unlocks before it closes, so a process being started can't keep the folder locked; the new test failed before the fix.
Screen reader support is left out for now ([overview.md](wiki/overview.md)) and doesn't count in brief 08's choice.

## [2026-12-22] done | Brief 13: the sign-in chain against a local fake

Core signs in through the browser or with a code, and refreshes a saved sign-in, all proven against a fake that later
briefs share. A refresh hands back Microsoft's new token even when a later step fails. `sign-in` in the dev CLI asked
Microsoft once with a made-up client ID and was refused as expected ([sign-in.md](wiki/sign-in.md)). `cargo xtask check`
passes with 200 tests. A real sign-in waits for Mojang's approval (brief 15). Next: brief 08.

## [2026-12-24] brief | Brief 08 names the advisories each toolkit brings

The estate's dependency audit read the two sketches' lockfiles: three advisories under iced, one of them a real fault
in `lru`, and seven unmaintained crates under Slint. `deny.toml` ignores none, so the winner's list reaches the gate
when brief 09 moves it into the workspace. Brief 08's outcome now lists them and brief 09 settles each one
([brief 08](briefs/done/08-ui-toolkit-spike-slint-or-iced.md)). The toolkit rule is unchanged.

## [2026-12-27] decision | Brief 08 closes: Slint 1.19.1, picked without the measuring

The owner dropped the measuring ("just skip the measuring, assume that it's decent and that we should optimize as much as
we can"), so the rule that was meant to pick never ran. The controller picked Slint from the facts page: a stable API, lists
that make only their visible rows, a CPU renderer with partial redraw, and AccessKit ([decisions.md](wiki/decisions.md)).
The iced sketch is gone; Slint's stays until brief 09 has moved it into the app. `cargo xtask check` passes. Next: brief 12's
close, then brief 09.

## [2026-12-27] done | Brief 12 closes without a launch: versions 1.7.10 to 1.12.2

Core installs these versions and builds their command line since 2026-12-23. The owner dropped the runs that would have
started them, so eight snapshots and two real installs are what vouches for the command lines, and the first real launch is
the owner's own play. [launching.md](wiki/launching.md) says so. `cargo xtask check` passes. Next: brief 09.

## [2026-12-27] decision | Slint's window backend is a copy of ours, without zbus

With Slint in the workspace, the gate refused `zbus` 5.19.0 (RUSTSEC-2026-0724, a day old), which Slint needs on Linux
and can't leave out. The controller took a copy of that one Slint crate with two edits, over an ignore line that accepts the
fault ([decisions.md](wiki/decisions.md)). It goes when a Slint release asks for a fixed zbus
(a todo watched for that).

## [2026-12-27] done | Brief 09: the app has a window with Play

`crates/app` is a Slint window: a sidebar with six pages, a Play screen that lists Mojang's versions and runs core's
`launch::play`, plain words with details when something fails, and About under Settings. The window is dropped while the game
runs and a new one opens when it ends. A build without `dev-offline` starts nothing and says to sign in. The sketch in
`spikes/` is gone. The owner dropped the measuring and the runs that open a window or start the game, so every screen was
drawn in memory and looked at there, and the first real window is the owner's. `cargo xtask check` passes, and now lints and
tests the app twice, once as a development build. How the app is put together: [architecture.md](wiki/architecture.md).
Next: brief 10.

## [2026-12-27] done | Brief 10: installations and settings

A player makes installations, each a folder with its own version, worlds and memory, and picks one on the Play screen. The
first start makes "Minecraft <latest release>". The Installations screen makes, edits, opens and deletes them; Settings has
the default memory, the number of downloads and the data folder. Core's `InstallationStore` is the one way to their files,
the dev CLI has `installation` and `launch --installation`, and one bad key in `settings.toml` no longer resets the others.
The memory rule changed: the version's own list always stays, a chosen size is added after it, and a version without a list
gets Prism's 4 GB or two thirds of a small computer ([launching.md](wiki/launching.md)). No game was started and the 6 or 16
downloads weren't measured, because the owner dropped those runs; 6 stays. Next: brief 11.

## [2026-12-27] done | Brief 11: the launcher says why the game crashed

After the exit core reads the crash report, Java's own report and the end of the game's output, picks one reason
([launching.md](wiki/launching.md), "Logs and crash detection") and hands it out with the files worth opening. The Play
screen shows it with what to do and a button for each file; the dev CLI prints it. The sources corrected the plan: Forge
writes "Suspected Mods: NONE" into every report without a suspect, and NeoForge has no such line at all. The runs with a
heap that is too small were dropped with the measuring, so the first real crash is still to come. That ends milestone 2.
Next: brief 14.

## [2026-12-28] done | Brief 14: accounts, and their sign-ins in the system's password store

Core keeps several accounts with one active in `accounts.toml`, and each refresh token in the system's password store, in
parts of 1,000 characters because of Windows' limit. A launch as an account signs it in again when its Minecraft token has
under 12 hours left, saves Microsoft's new refresh token whatever Xbox says, and falls back to offline mode for an owner whose
services can't be reached. In a release build an offline profile needs an account that owns the game, when it is added and at
each launch. The access token, the session and the profile id are words in the launcher's log and the game's output. The dev
CLI has `accounts`. The store was tried on Windows and works; on WSL there is none, and the player is told so. All of it ran
on made-up tokens. `keyring` brings `zbus` 5.19.1, which has the fix for RUSTSEC-2026-0724. Next: brief 35.

## [2026-12-28] done | Brief 30: the two archives a player downloads

`cargo xtask dist` builds the app alone for Windows and Linux and writes a zip, a `tar.gz` and their SHA-256 sums into `dist/`,
each archive with the licence, the third-party notices and a README of its own. It stops before compiling when the client ID
isn't set, never shows a value, and refuses a development build. It also refuses a program that names the builder's home
folder, which a plain release build did over 650 times. The Windows program has an icon, a version and a manifest. Both were
built with a made-up client ID: 10.8 MB for Windows and 12.2 MB for Linux, which needs glibc 2.35. The release part of
[engineering.md](wiki/engineering.md) is now [releasing.md](wiki/releasing.md), and [docs/release.md](../docs/release.md) has
the steps. Next: brief 35.

## [2026-12-28] brief | Brief 36: Slint's own window backend again; two todos

The advisory that made us copy Slint's window backend (RUSTSEC-2026-0724) now lists zbus 5.19.1 as fixed, the published
crate asks for a zbus that 5.19.1 answers, and the lock has held 5.19.1 since brief 14. So the blocked todo's condition is
met in another way than it names, and [brief 36](briefs/done/36-slints-own-window-backend-again.md) takes the copy out.
Two todos from briefs 14 and 30: a Java crash file may hold the access token ([task 37](briefs/done/37-a-crash-file-we-open-holds-no-token.md))
and the notices leave out Rust's own library ([task 38](briefs/done/38-the-notices-name-rusts-library-and-windows-runtime.md)).

## [2026-12-28] fix | Accounts: a removed account's sign-in, and a list that can't be saved

Two gaps in brief 14, found by reading. Removing an account skipped the password store when the store had failed its test at
the start, and said nothing: now the store is always asked to delete, an account whose entries it won't delete stays, and
where there is no store the player is told that the sign-in is still in it. And a refresh that couldn't write `accounts.toml`
told only the log, after which a token with another number of parts could be read by the old number: now the launch warns the
player, and the first part in the store says how many there are. What brief 35 shows of it is in
[brief 14's outcome](briefs/done/14-accounts-and-the-keyring.md).

## [2026-12-28] done | Brief 36: Slint's own window backend again

The copy of Slint's window backend in `vendor/` is gone. It was there because only zbus 6.9.0 had the fix for RUSTSEC-2026-0724;
now 5.19.1 has it too, and the published crate takes it. The lock changed by three lines and no other package moved. Every saved screen
is the same as before. On Linux the app reads the desktop's settings again: the cursor's blink and the double-click time, and
the accent colour in the line under a focused text field. It stays dark on a light desktop, because its style fixes that when
it is compiled. The decision in [decisions.md](wiki/decisions.md) has a line that says it was undone. Next: brief 35.

## [2026-12-28] done | Brief 16: Fabric and Quilt

An installation can have a mod loader. The form offers Fabric and Quilt with their versions, and says when one has none for
the picked Minecraft version; the dev CLI has `loaders` and `installation create --loader`. On Play the loader's profile is
fetched once, every library gets a hash or the install stops, and the profile merges onto the game; after that a start
needs no network. Fabric on 1.21.1 and Quilt on 1.20.1 reached the title screen on Linux, on a virtual display; neither has been
started on Windows. The Fabric and Quilt parts of [mod-loaders.md](wiki/mod-loaders.md) are checked against the live servers and
corrected: Fabric marks a single version stable, and Quilt lists one for 26.4.1 that it doesn't have. The Forge pages and the mod
pages still wait for their check. `loader/mod.rs` holds what later loader and mod briefs ask. Next: brief 35.
## [2026-12-29] done | Brief 35: the Accounts screen

Accounts are on screen: a row for each with "Use" and "Remove", "Add Microsoft account" with a dialog for the browser and the
code, and the sidebar's chip with the active one. The name field left Play, which now goes through `play_with_accounts`; a
development build makes one offline profile at its first start, named from `offline_name`, and a player's build none. A
start's warnings show at the foot of Play and no longer only in the log. On Linux a development build went from two empty
folders to the title screen of 26.4.1, on a virtual display. No real account has signed in, and the Windows launch
wasn't run. Next: brief 16.
## [2026-12-29] done | Brief 26: a vanilla server from the dev CLI

`server` in the dev CLI makes a vanilla server from 1.7.10 on, sets it up and runs it with its console on the terminal: `create`,
`list`, `accept-eula`, `properties`, `start` and `delete`. The jar's and the log4j file's SHA-1 are checked, the whitelist is on from
the start, and a server without its accepted EULA never starts; only the player's own `accept-eula` writes that. Ctrl-C types `stop`,
waits 30 seconds and then ends the server with everything it started: a process group on Linux, a job object on Windows
(`process-wrap`). 1.21.1 and 1.16.5 were made for real and ran up to their EULA message; both know `--initSettings`. The first real
start is the owner's. [servers.md](wiki/servers.md) has what the two runs showed.

## [2026-12-29] done | Brief 17: the Mods screen

The sidebar's Mods page lists the jars of the installation picked on Play, with name, version and whether each fits its loader.
It switches a mod off and on, adds one from a file, removes one after a question, and names two switched-on files that hold one
mod. The dev CLI has `mods list|enable|disable|remove|add`. On Linux, on a virtual display, Fabric 1.21.1 loaded Fabric API
added this way and started without it once it was switched off; the system's file dialog hasn't been opened by anybody yet.
Dropping files on the window is left out. [mod-files.md](wiki/mod-files.md) now says what core does with each format, and no longer
recommends Prism's record per mod: updates are found by the file's hash. core's `mods/` is where later briefs put downloaded
jars. Next: brief 18.

## [2026-12-29] status | Briefs 35, 17 and 26 are in main

The Accounts screen, the Mods screen and the vanilla server of the dev CLI were built side by side and merged.
Where two of them added a sentence of the same name, the Mods screen's became `remove_mod_question`; the busy test
before Play now counts installations, mods and accounts. [status.md](wiki/status.md) has their three rows, and
[architecture.md](wiki/architecture.md) lost three lines to stay under the lint's limit, with nothing taken out.


## [2026-12-29] done | Brief 20: installing Forge and NeoForge

The dev CLI lists Forge and NeoForge and `loaders install` puts either in the data folder: the game, its Java, the libraries,
what the installer's processors make, the profile and a marker, after which another install does nothing and asks nobody. Forge
26.4.1-68.0.1 and 1.20.1-47.4.32 and NeoForge 26.3.0.119 and 1.20.1-47.1.106 installed on Linux; a deleted file sent the processors
to run again. No game was started with one, nothing real was installed on Windows, and the app offers neither yet.
[mod-loaders-forge.md](wiki/mod-loaders-forge.md) is checked for installer spec 1 on the client side and corrected: Forge and NeoForge
for 1.20.1 write the same files, so processors run one at a time in the whole launcher. The older installers and the server steps
still wait for their check. Next: brief 31.
## [2026-12-29] done | Brief 18: mods from Modrinth

"Find mods" on the Mods page opens a search of Modrinth for the installation on Play, the most downloaded mods first. Install looks up
what the mod needs, names every new mod with its version and size in a question, and downloads nothing before the yes. All of the files
are checked before the first one goes into `mods/`, and a cancel or a failure leaves that folder as it was. Play waits for a running
install. The dev CLI has `mods search` and `mods install`. On Linux, on a virtual display, Mod Menu went into Fabric 1.21.1 with
Fabric API and Text Placeholder API, and the game loaded all three; a second installation got the same three from the new files cache
without a download. Modrinth sent no ETag, so [mod-platforms.md](wiki/mod-platforms.md) no longer counts on one. Next: brief 19.

## [2026-12-29] done | Brief 31: playing Forge and NeoForge

Forge (1.17 and newer) and NeoForge (1.20.1 and newer) are in the app's loader choice and the dev CLI's `--loader`, with a
"Support Forge" link beside Forge. The launch fills the placeholders only loader profiles use, gives the vanilla jar the name an
ignore list asks for, and on Windows puts Java's own arguments in a file past 30,000 characters. Forge 1.20.1-47.4.32 reached the title
screen on Linux, and its second start ran no processor. Forge 26.4.1 and NeoForge were read and not started, and nothing was started
on Windows. [mod-loaders-forge.md](wiki/mod-loaders-forge.md) says what each needs at launch, with what is read and not tried marked as
such; [launching.md](wiki/launching.md) has the argument file. The rest of the installer pages still waits for its check. Next: brief 21.
## [2026-12-29] done | Brief 32: the Servers screen and joining

The sidebar's Servers page makes, starts, stops, sets up and deletes vanilla servers, shows their console with a line to type in, and
joins one with an installation of its version, which it offers to make. A server without the player's own EULA tick doesn't start. The
page tells the address friends on the network use (`if-addrs`), and what a firewall may ask. Servers run on while the window is closed
for a game, and end with the app. The dev CLI has `server lan` and `server start --join`. 1.21.1 was started with a join against a port
nothing listened on, and tried it; no real server was joined, which is the owner's step. `logs/latest.log` turned out to be no sign of
a first start ([servers.md](wiki/servers.md)), and a new game folder seems to hold a join until its welcome page is left
([launching.md](wiki/launching.md)). Tests no longer open pages or folders: everything the window opens goes through one function. The
placeholder page is gone, since every page of the sidebar is built. Next: brief 27.

## [2026-12-29] todo | Tasks 37 to 38 filed: the open todos, sorted

Every open todo was read against today's code. What was already repaired is closed, what waits on something outside
stays, and the rest became these briefs. Nothing was built.

- [Task 37](briefs/done/37-a-crash-file-we-open-holds-no-token.md), A crash file that the launcher opens holds no
  access token: when a crash file holds the player's sign-in, the launcher makes a masked copy and opens that one.
- [Task 38](briefs/done/38-the-notices-name-rusts-library-and-windows-runtime.md), The notices name Rust's library and
  the Windows runtime: both archives carry the licences of Rust's own library, and the Windows notices those of the
  runtime linked into the program.

## [2026-12-29] done | Task 37: a crash file that the launcher opens holds no access token

Java's own crash report repeats the command line, and the access token is on it. When the file the launcher would offer after a
crash holds the token or the profile ID, it now offers a masked copy, `logs/launcher-crash.log`, and leaves the file alone; the game's
crash report too. If the copy can't be written, no report is offered. Mojang's Java 8 and 25 were made to crash with a made-up token:
both cut `java_command:` after 1,998 characters, which can be inside the token, so a piece of it is hidden as well, in the game's
output too. [engineering.md](wiki/engineering.md) has what was seen. The todo is closed. Next: brief 21.

## [2026-12-29] done | Brief 21: Forge 1.13 to 1.16.5

Forge can be picked for any version from 1.13 on. Its installers up to 1.16.5 are spec 0, which for a player's game says the same as
spec 1, so the engine that was there runs them, on Mojang's Java 8. Forge 1.16.5-36.2.34 and 1.14.4-28.2.26 were installed on Linux
and reached the title screen on a virtual display; a second install of each ran no processor. 1.16.5's command on Windows has 7,819
characters. [mod-loaders-forge.md](wiki/mod-loaders-forge.md) has what they need at launch, and
[launching.md](wiki/launching.md) the other name of 1.14.4's atlas line. Next: task 38.

## [2026-12-29] done | Task 38: the notices name Rust's library and the Windows runtime

Both archives get `RUST-LIBRARY-NOTICES.html`, Rust's own page about its library, and the Windows notices end with the licences of
the mingw-w64 runtime, winpthreads, and LLVM's compiler-rt and libunwind. All come from the toolchains that build the program, and
`dist` stops before it compiles when one is missing. No archive was built: the files that go into both were put together from the
real toolchains, without the program. The todo is closed. [releasing.md](wiki/releasing.md) has the rule.
## [2026-12-29] done | Brief 19: Modrinth modpacks

"Add a modpack" on the Installations screen finds modpacks on Modrinth, or opens an `.mrpack` file, and makes a new installation of one,
which Play then starts. A pack is a file anybody can have made, so all of it is checked before anything downloads: where each file would
go, which hosts it wants, which loader it needs. Optional files are the player's to switch on, and hosts that aren't Modrinth's usual
ones are asked about. The installation is built under a hidden name and renamed when it is whole; a failure, a cancel or a crash leaves
none. A pack for a loader that isn't built yet says so before its file downloads. The dev CLI has `modpack search`, `install` and `open`.
Old School Minecraft for Fabric 1.21.1 reached the first page of the title screen on Linux with all of its 19 mods, and installed a second time without
a download. Nothing was started on Windows, which is the owner's step. [mod-platforms.md](wiki/mod-platforms.md) was read against the live
answers and corrected: nothing of a pack is recorded, and an empty `game_versions` means none. Next: brief 21.

## [2026-12-29] done | Brief 22: Forge 1.7.10 to 1.12.2

Forge can be picked for every version the launcher plays, 1.7.10 and newer. Its installers up to 1.12.2 build 2847 have a format of their
own, which `loader/forge/legacy.rs` reads; later builds for 1.12.2 go the way of 1.13 to 1.16.5. No such Forge was installed or started:
recorded installers, local servers and a script in Java's place stand in for it, and six snapshots hold the commands of the three versions
on Linux and Windows. Mojang's and Forge's servers were asked once for every library of the four recorded installers, and each had it with a
listed checksum. [mod-loaders-forge-legacy.md](wiki/mod-loaders-forge-legacy.md) has what core does, and that Forge's own installer skips
the `mcp_config` zip. Whether old Forge skips a `.disabled` mod is still open in [mod-files.md](wiki/mod-files.md).
## [2026-12-29] done | Brief 23: mod updates from Modrinth

"Check for updates" on the Mods screen asks Modrinth about every jar by what is in it, the switched-off ones too, and a mod with a newer
version gets "0.5.8 → 0.6.1" and an Update button; "Update all" takes the rest. A mod on a release gets releases only. The new file is
checked and in place before the old one is deleted, and if the old one can't go, the new one does, so there is never none and never two.
A mod that is off stays off. New mods that an update needs are named in the question and come in the same job. Nothing is recorded, so
the launcher can't tell which mods a pack brought: "Update all" says that updating a modpack's mods can break it. The dev CLI has
`mods updates` and `mods update`. Fabric API went from 0.116.17 to 0.116.19 with Modrinth's own answers and files; the game wasn't
started with it. [mod-platforms.md](wiki/mod-platforms.md) was corrected: another version than the installed one can be an older one.
## [2026-12-29] done | Brief 29: managing players

A server's page has a Players panel: the whitelist with its switch, the operators, the banned players and who is online. A stopped server
has its JSON files edited, with a name looked up at Mojang once and remembered for a month, or given the offline id when the server checks
no accounts. A running server hears a console command, and the list changes when it confirms. Names and reasons are checked before they
reach a file or the console, so no line break can start a second command. The dev CLI has `server players` for a stopped server.
No server was started: the console's lines in the tests are those of the table in [servers.md](wiki/servers.md), and the outcome lists
the commands that would capture real ones. A server's first start is now told by `banned-ips.json`, since the launcher writes `ops.json`
itself. Next: brief 27.

## [2026-12-29] done | Brief 27: Fabric and Quilt servers with mods

A new server can have Fabric or Quilt, picked in the form, or taken from an installation or from an `.mrpack` file. From an installation
it gets copies of the mods that may run on a server: Modrinth's word counts first, then the jar's own, and a mod nobody can tell about
is copied and named. From a modpack it gets the files the pack has for a server. What was left out, and why, is the first thing the new
server shows. Its Mods view lists, switches, removes and adds mods while it is stopped. Join takes only an installation with the same
loader in the same version. The dev CLI has `server create --loader`, `from-installation`, `from-pack` and `mods`.
A Fabric and a Quilt server of 1.21.1 were prepared with the real files and every hash was checked, with a shell script in Java's place:
no Java ran, so neither server has been started. The outcome has the two commands. [mod-loaders.md](wiki/mod-loaders.md) says what is
put in a server's folder and [servers.md](wiki/servers.md) how a mod is judged. Next: brief 28.

## [2026-12-30] done | Brief 28: Forge and NeoForge servers, 1.17 and newer

A new server can have Forge from 1.17 on, or NeoForge from 1.20.1 on, picked in the form, with the dev CLI's `--loader`, or taken from an
installation or an `.mrpack`. Neither gives out a server, so the installer's own programs make one in the server's folder, on the game's
Java, and it starts from the argument files they leave there. Memory and the Log4Shell flag go between two lines of ours in
`user_jvm_args.txt`; the rest of that file stays the player's. A marker sends a missing or changed file back through the setup before the
next start. A setup that fails or is cancelled takes back only what it wrote: the world, the EULA, the mods and the settings stay byte for
byte. These servers get 120 seconds to stop. A Forge jar that Modrinth doesn't know is copied and named, whatever its own hints say.
Mojang's, Forge's and NeoForge's servers couldn't be reached that day, so no real server was made or started: the recorded installers
check what a start names, and a made-up one with a script in Java's place goes through whole setups. The outcome has the commands.
[mod-loaders-forge.md](wiki/mod-loaders-forge.md) says what core does. Next: brief 33.

## [2026-12-30] done | Brief 33: Forge servers, 1.7.10 to 1.16.5

A new server can have Forge for any version from 1.7.10 on. For 1.12.2 build 2851 to 1.16.5 the installer's jar and Mojang's, under the
name `minecraft_server.<mc>.jar`, start it after the server's programs ran. Older builds get the universal jar and the libraries that
their lists mark for a server. Both start with `-jar`, with the memory and Mojang's Log4Shell file before it. A missing file comes back
at the next start, and a failed setup leaves the world and the EULA as they were. No real server was made or started: Mojang's and
Forge's servers couldn't be reached that day. Made-up installers with a script in Java's place go through whole setups. The outcome has
the commands. [mod-loaders-forge-legacy.md](wiki/mod-loaders-forge-legacy.md) says what core does. Next: brief 34.

## [2026-12-30] done | Brief 34: when a modded server won't start

A server with a loader that ends with an error while loading now names the mod and its file, when its console or crash report does,
and the app offers to switch it off; otherwise it says that the log names none. The dev CLI prints the same words. The patterns were
checked against the loaders' own code where [servers.md](wiki/servers.md) says so, and tested on hand-written logs: Mojang's, Forge's,
NeoForge's and Modrinth's servers couldn't be reached that day, so no real server crashed for any of them. The outcome has the commands.

## [2026-12-31] todo | What the briefs of 2026-12-30 left

Three things that briefs 28, 33 and 34 noticed are in
[what-the-briefs-of-2026-12-30-left.md](todos/what-the-briefs-of-2026-12-30-left.md). The README now names servers with Forge and
NeoForge, which it still called the next step.

---
summary: Where Prism Rust stands and the order to build it in, as of 2026-12-30. Briefs 01 to 07 are built, which ends milestone 1 (the dev CLI installs and starts vanilla 1.13 and newer on Linux and Windows), and brief 13 (sign-in, against a fake); brief 08 closed with Slint picked, and brief 12 (1.7.10 to 1.12.2) without a launch; brief 09 built the window with Play, brief 10 installations and settings and brief 11 the words after a crash, none of it opened on a real screen yet; brief 14 accounts and the keyring, with made-up tokens only; brief 30 the two archives a player downloads, not yet opened by a person; brief 36 Slint's own window backend instead of our copy; brief 16 Fabric and Quilt, both started on Linux; brief 35 the Accounts screen, brief 17 the Mods screen and brief 26 a vanilla server from the dev CLI, each without a real window, account or accepted EULA yet; brief 20 installs Forge and NeoForge from the dev CLI, brief 18 finds mods on Modrinth and brief 19 installs its modpacks; brief 31 plays Forge and NeoForge, with Forge 1.20.1 started on Linux, brief 21 adds Forge on 1.13 to 1.16.5 and brief 22 on 1.7.10 to 1.12.2 (never started), brief 32 built the Servers screen and brief 29 its Players panel, with no real server joined yet, brief 23 updates mods from Modrinth, brief 27 makes Fabric and Quilt servers with mods (none started yet), and brief 28 Forge (1.17 and newer) and NeoForge servers (none made with real files yet), and brief 33 Forge servers from 1.7.10 to 1.16.5 (none made with real files yet), and brief 34 names the mod that stopped a server (tested on written logs); 3 to go; 38 briefs in six milestones, each ending in something the owner can run - vanilla 1.13+ from the dev CLI on Linux and Windows (01-07), a window with Play, installations and 1.7.10-1.12.2 (08-12), Microsoft sign-in (13-15, 35 and 37), mods, loaders and modpacks (16-25 and 31), a local server with players (26-29 and 32-34) and release builds (30 and 38). Briefs 15, 24 and 25 wait in blocked/ on the Mojang approval or the CurseForge key. Each brief's number, one-line scope and what it needs; one builder at a time; the owner's steps. Read before picking the next brief.
updated: 2026-12-30
---

# Status

**2026-12-29:** briefs 01 to 14, 16 to 21, 26, 30 to 32 and 35 to 38 are done, and milestones 1 and 2 with them. 01: the Cargo workspace, its gate, the core's base (data
folder, settings, errors, safe writes, lock, logs) and the dev CLI's `paths`. 02: jobs, the HTTP client,
the endpoints and the download engine. 03: Mojang's version list and version files, the rules, the
`inheritsFrom` merge, the saved copies, the recorded test files and the dev CLI's `versions`. 04: Windows
builds from WSL with llvm-mingw, and the dev CLI and the core's tests run on Windows by `cargo xtask win`.
05: the game files of 1.13 and newer (client jar, libraries, natives, assets, logging config) and the dev
CLI's `install`. 06: Mojang's Java runtimes and the dev CLI's `java`. 07: the command line, the offline profile, the running
game and its output, and the dev CLI's `launch`; the owner hasn't played yet. 13: the sign-in chain and its refresh,
proven against a fake, and the dev CLI's `sign-in`; no real account has signed in. 08: the window will be Slint's
([decisions.md](decisions.md)); nothing was measured. 12: 1.7.10 to 1.12.2 install and get their
command line; none of them has been started. 09: the window with its sidebar and the Play screen, which is gone while
the game runs. Its screens were drawn in memory only: the owner opens the first real window. 10: installations, each with its own
version, worlds and memory, their screen, the Settings screen's first settings, and the dev CLI's `installation`; no game
was started from one yet. 11: why the game crashed, read from what it left behind, on the Play screen and in the dev CLI;
no real crash has gone through it. 14: accounts, their refresh tokens in the system's password store (tried on Windows), the
refresh before a launch, and the dev CLI's `accounts`; brief 35 put it on the screen. 30: `cargo xtask dist`, the Windows zip and the
Linux archive with their licences, the icon and the version in the Windows program ([releasing.md](releasing.md)); built with
a made-up client ID, so the first real release is still the owner's. 36: Slint's published window backend, in place of a copy
without `zbus`. 16: Fabric and Quilt, picked in an installation's form or with the dev CLI's `--loader`; Fabric on 1.21.1 and
Quilt on 1.20.1 reached the title screen on Linux, and nobody has played either on Windows ([mod-loaders.md](mod-loaders.md)).
35: the Accounts screen with its sign-in dialog and the sidebar's chip; no real account has signed in through it. 17: the
Mods screen and the dev CLI's `mods`; Fabric API added this way loaded on Linux. 26: vanilla servers from the dev CLI
([servers.md](servers.md)); none has run past Mojang's EULA yet. 20 and 31: Forge from 1.17 and every NeoForge, installed and
played; Forge 1.20.1 reached the title screen on Linux, and the others were read, not started
([mod-loaders-forge.md](mod-loaders-forge.md)). 21: Forge on 1.13 to 1.16.5, with 1.16.5 and 1.14.4 started on Linux. 37 and
38: a crash file is opened as a masked copy when it held the sign-in, and the archives' notices name Rust's library and the
Windows runtime; the two release archives were not built again for it. 18: Find mods, which searches Modrinth for the installation and installs a
mod with what it needs. 19: Add a modpack, which installs a Modrinth pack or an `.mrpack` file as a new installation. 32: the
Servers screen with its console, settings and Join; no real server has been joined from it.
Every other brief below is filed and not built. A brief starts only when everything in its "Needs"
column is in `done/`. Several builders may work side by side, each in a worktree of its own on its own branch;
this page is written at the merge, because every brief owns a row of it.

The plan was reviewed against the owner's request on 2026-12-21 and reworked: Windows builds moved to
04, milestone 1 covers 1.13 and newer, the offline profile reaches dev builds of the app so the
window can play before Mojang approves sign-in, and the large briefs were split. A second review, of
briefs 16 to 30, split four more the same day: 20, 26, 27 and 28 each gave part of their scope to the
new briefs 31 to 34. A review of briefs 01 to 15 split 14 the same day: its Accounts screen became
brief 35. Numbers follow the filing order; the tables below follow the build order.

## Milestone 1: vanilla 1.13 and newer from the dev CLI

Ends with the owner typing one command, on Linux or on the Windows PC, that downloads and starts a
vanilla version.

| # | Brief | Scope | Needs |
|---|---|---|---|
| 01 | Workspace, quality gates and the data folder | Cargo workspace (core, dev CLI, app stub, xtask), toolchain 1.100.1, lints, `cargo xtask check`, data folder, settings, lock, logging. **Built 2026-12-22** | |
| 02 | The HTTP client and the download engine | One client and User-Agent, endpoints, jobs with progress and cancel, bounded parallel downloads, hash then rename, retries, resume. **Built 2026-12-22** | 01 |
| 03 | Versions, version files and rules | `Platform`, Mojang's manifest, version JSON, rules, `inheritsFrom` merge, cached metadata, fixtures, `versions` in the dev CLI. **Built 2026-12-22** | 02 |
| 04 | Windows builds from this machine | A route that needs no sudo, time-boxed; the dev CLI built for Windows runs `versions` on Windows through interop. **Built 2026-12-22** | 03 |
| 05 | Game files for 1.13 and newer | Client jar, libraries, both natives styles, assets, logging config; `install` in the dev CLI. **Built 2026-12-22** | 03 |
| 06 | Java runtimes from Mojang | The runtime index and manifests, files, links, executable bits, the component a version names; `java` in the dev CLI. **Built 2026-12-22** | 03 |
| 07 | Launch vanilla from the dev CLI | Modern arguments, classpath, the offline profile, spawn, the game's output into a capped file; plays on Linux (WSLg) and Windows. **Built 2026-12-22** | 04, 05, 06 |

## Milestone 2: a window with Play

| # | Brief | Scope | Needs |
|---|---|---|---|
| 08 | UI toolkit spike: Slint or iced | The same screen in both; Slint 1.19.1 picked without the measuring, which the owner dropped. **Closed 2026-12-27** | 01, 04 |
| 09 | The app shell and the Play screen | Sidebar, version picker, Play, progress, plain-words errors, window gone while the game runs, About; the `dev-offline` feature. **Built 2026-12-27**, no window opened yet | 07, 08 |
| 10 | Installations and Settings | Create, edit, delete; own game folder and memory; the Installations and Settings screens. **Built 2026-12-27**, no game started from one yet | 09 |
| 11 | When the game crashes | Detect a crash, say why in plain words, open the crash report and the output file. **Built 2026-12-27**, no real crash seen yet | 09 |
| 12 | Versions 1.7.10 to 1.12.2 | `minecraftArguments`, LWJGL 2 natives, Java 8 (`jre-legacy`); the picker lists 1.7.10 and newer. **Closed 2026-12-27**, none started yet | 07 |
| 36 | Slint's own window backend again | The copy of Slint's window backend is gone: zbus 5.19.1 has the fix, and the published crate takes it. On Linux the app reads the desktop's settings again, and stays dark. **Built 2026-12-28**, not seen on a Linux desktop | 14 |

## Milestone 3: sign-in

| # | Brief | Scope | Needs |
|---|---|---|---|
| 13 | The sign-in chain against a local fake | Microsoft (PKCE on loopback, device code fallback), Xbox, XSTS, Minecraft login, entitlements, profile, refresh; every step against a fake; `sign-in` in the dev CLI. **Built 2026-12-22** | 02 |
| 14 | Accounts and the keyring | Several accounts, refresh tokens in the OS keyring (checked on Windows), the release offline rule, the refresh before a launch with the offline fallback, token masking; `accounts` in the dev CLI. **Built 2026-12-28**, no real account yet | 09, 13 |
| 35 | The Accounts screen | The Accounts screen, the sign-in dialog (browser and code), the sidebar chip; offline profiles moved from the Play screen to the Accounts list. **Built 2026-12-29**, played on Linux on a virtual display, no real account signed in and not started on Windows | 09, 14 |
| 15 | First real sign-in and online play *(blocked)* | The approved client ID, a real sign-in, a join on an online-mode server (a local one through 32, if it is done) | 14, 35, Mojang's approval |
| 37 | A crash file the launcher opens holds no token | Java's crash file can hold the access token of the game it ended; the launcher opens a masked copy, and Java's own file stays. Built before 15, which brings the first real token. **Built 2026-12-29**: a crash file that holds the token or the profile ID is offered as a masked copy, `logs/launcher-crash.log`; tried with a made-up token on Java 8 and 25 |  |

## Milestone 4: mods

| # | Brief | Scope | Needs |
|---|---|---|---|
| 16 | Fabric and Quilt | Loader components, profile merge, choosing a loader for an installation, launch; `loaders` in the dev CLI. **Built 2026-12-28**, started on Linux only | 10 |
| 17 | The Mods screen | List mods from their jar metadata, switch on and off, remove, add from a file; `mods` in the dev CLI. **Built 2026-12-29**: Fabric API added this way loaded in Fabric 1.21.1 on Linux, and nobody has used the screen or the file dialog in a real window yet | 16 |
| 18 | Mods from Modrinth | Search filtered to the installation, install with required dependencies; the files cache in the download engine. **Built 2026-12-29**: Find mods searches Modrinth for the installation on Play and installs a mod with what it needs, all or nothing; a real install and launch seen on Linux, and nobody has used it in a real window or on Windows yet | 17 |
| 19 | Modrinth modpacks | Browse and install `.mrpack` as a new installation, or open a file; a pack needing a loader not built yet says so. **Built 2026-12-29**: a real Fabric 1.21.1 pack reached the title screen's first page on Linux with all its mods; nobody has used the screen in a real window, and nothing was started on Windows | 18 |
| 20 | Installing Forge and NeoForge | Installer spec 1 (Forge 1.17+, every NeoForge): version lists, the installer, the processors and their done marker; `loaders install` in the dev CLI. **Built 2026-12-29**: four real installs on Linux, none on Windows, no game started with one; the app offers neither until 31 | 16 |
| 31 | Playing Forge and NeoForge | Launch changes (loader placeholders, the vanilla jar's name, the `@argfile`), Forge and NeoForge in the loader choice with Forge's support link. **Built 2026-12-29**: Forge 1.20.1 reached the title screen on Linux; Forge 26.4.1 and NeoForge read, not started; nothing started on Windows | 20 |
| 21 | Forge 1.13 to 1.16.5 | Installer spec 0 with processors. **Built 2026-12-29**: Forge 1.13 to 1.16.5 (installer spec 0, Java 8); 1.16.5 and 1.14.4 reached the title screen on Linux; 1.13.2 read only, nothing started on Windows | 31 |
| 22 | Forge 1.7.10 to 1.12.2 | The legacy installer format and late 1.12.2's spec 0 without processors; launchwrapper. **Built 2026-12-29**, never started: Forge 1.7.10 to 1.12.2 can be picked and installs from installers of the old format on local servers in the tests, six snapshots hold its commands, and one live check read the library lists of four real builds; no real installer ran and no game started, on Linux or on Windows | 12, 21, 31 |
| 23 | Mod updates from Modrinth | Find updates by file hash, update one or all. **Built 2026-12-29**: the Mods screen checks for updates by file hash when asked, and updates one mod or all with the new mods they need; a real update seen on Linux through the dev CLI, no game started with it, and nobody has used it in a real window or on Windows yet | 19 |
| 24 | CurseForge mods *(blocked)* | Search and install, the manual-download list | 18, the CurseForge key |
| 25 | CurseForge modpacks *(blocked)* | Install a pack zip as a new installation | 19, 24 |

## Milestone 5: a local server

| # | Brief | Scope | Needs |
|---|---|---|---|
| 26 | A vanilla server from the dev CLI | Create, the owner's own EULA acceptance, properties, Log4Shell arguments, start and stop in the foreground with the console, ports. **Built 2026-12-29**: a vanilla server from 1.7.10 on, made, set up, started and stopped from the dev CLI; 1.21.1 and 1.16.5 ran up to Mojang's EULA, none past it yet | 10 |
| 32 | The Servers screen and joining | The Servers screen, the properties form and console view, join from the launcher, the address friends on the network use, the firewall note. **Built 2026-12-29**: tested with a script in Java's place; 1.21.1 tried to join an empty port on Linux; no real server joined yet, not started on Windows | 09, 10, 26 |
| 27 | Fabric and Quilt servers with mods | Loader servers, mods from an installation or a `.mrpack`, client-only mods left out. **Built 2026-12-29**: servers with Fabric or Quilt, new, from an installation or from an `.mrpack`, with a Mods view; a Fabric and a Quilt 1.21.1 server prepared with real files and a script in Java's place; none started yet, nobody has used it in a real window or on Windows | 19, 26, 32 |
| 28 | Forge and NeoForge servers, 1.17 and newer | Installer spec 1 on the server side: Forge 1.17+ and every NeoForge, 1.20.1 included. **Built 2026-12-30**: such a server is made by the installer's own programs and started from their argument files, and a failed setup leaves the world as it was; tested with a made-up installer and a script in Java's place; Forge's and NeoForge's servers couldn't be reached, so no real server was made or started | 27, 31 |
| 33 | Forge servers, 1.7.10 to 1.16.5 | Spec 0 and the legacy installer format on the server side. **Built 2026-12-30**: a Forge server from 1.7.10 up, started from Forge's own jar; tested with made-up installers and a script in Java's place; no real server was made or started | 21, 22, 28 |
| 34 | When a modded server won't start | Read the crash, name the client-only mod and offer to switch it off, for Fabric, Quilt, Forge and NeoForge. **Built 2026-12-30**: tested on hand-written logs, with no real crash | 27, 33 |
| 29 | Managing players | Whitelist (on by default since 26.3), operators, bans, kicks, who is online; names to UUIDs; `server players` in the dev CLI. **Built 2026-12-29**: tested with a script in the server's place and one live name lookup; no real server's answers read yet, nobody has used it in a real window or on Windows | 26, 32 |

Friends from outside the home network: left for later by the owner (2026-12-21), a blocked todo
([open-questions.md](open-questions.md)).

## Milestone 6: release

| # | Brief | Scope | Needs |
|---|---|---|---|
| 30 | Release builds | `cargo xtask dist`: the Windows zip and the Linux archive, third-party notices, no `dev-offline` | 09 |
| 38 | The notices name Rust's library and the Windows runtime | Rust's own licences in both archives, and the texts of the runtime linked into the Windows program. **Built 2026-12-29**: Rust's library page in both archives, the runtime's licences in the Windows notices; the two release archives are still to be built once and looked into |  |

## What the owner does

- **Now:** register the Azure app and send Mojang's review form ([sign-in.md](sign-in.md)); apply for a
  CurseForge API key, asking whether an open-source launcher may ship it inside release builds
  ([mod-platforms-curseforge.md](mod-platforms-curseforge.md)). Both take days to weeks.
- **When each arrives:** tell the controller, which unblocks brief 15 or briefs 24 and 25.
- **After briefs 07, 09, 12, 22 and 32:** play once on the Windows PC (a dev build) and say how it felt.
- **Mojang's EULA for servers:** the owner accepted it on 2026-12-29, for the scratch servers of these
  briefs. No test accepts it or opens its page: a test build opens nothing outside the launcher
  (`crates/app/src/outside.rs`). A real start, stop and join haven't been run yet; briefs 26 and 32 list
  them under Owner steps. A builder writes the acceptance into a scratch server (`server accept-eula`)
  only when its order says so. Briefs 29, 27, 28 and 34 each need such a server.
- **Before brief 04: answered 2026-12-22.** The owner doesn't accept the license for Microsoft's MSVC CRT
  and Windows SDK. Windows builds use llvm-mingw ([decisions.md](decisions.md)).
- **Before briefs 07, 09 to 12 and 35:** the controller tells the owner first, since their Windows checks
  open Minecraft, with sound, on the owner's desktop.

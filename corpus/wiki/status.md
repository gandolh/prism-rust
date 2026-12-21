---
summary: Where Prism Rust stands and the order to build it in, as of 2026-12-21. No code yet; 27 briefs filed in six milestones, each ending in something the owner can run - vanilla from the dev CLI (01-06), a window with Play (07-11), Microsoft sign-in (12-13), mods, loaders and modpacks (14-22), a local server with players (23-26) and release builds (27). Briefs 13, 21 and 22 wait in blocked/ on the Mojang approval or the CurseForge key. Each brief's number, one-line scope and what it depends on; the owner's steps. Read before picking the next brief.
updated: 2026-12-21
---

# Status

**2026-12-21:** the repo holds the README, the license and this corpus. No code. Every brief below is
filed; none is built. Build in this order. A brief starts only when everything in its "Needs" column
is in `done/`.

## Milestone 1: vanilla from the dev CLI

Ends with the owner typing one command that downloads and starts a vanilla version.

| # | Brief | Scope | Needs |
|---|---|---|---|
| 01 | Workspace, quality gates and the data folder | Cargo workspace (core, dev CLI, app), lints, one check command, the data folder layout, settings file, logging | |
| 02 | Versions, version files and rules | Mojang's manifest, version JSON models, rule evaluation, cached metadata, fixtures from every era | 01 |
| 03 | The download engine | One HTTP client, bounded parallel downloads, hash check then rename, retries, progress and cancel | 01 |
| 04 | Game files | Client jar, libraries, natives, assets (legacy layouts too), logging config | 02, 03 |
| 05 | Java runtimes from Mojang | The runtime manifest, files, links, executable bits; the component a version names | 03 |
| 06 | Launch vanilla from the dev CLI | Arguments of every era, classpath, an offline dev profile behind a flag, spawn, logs | 04, 05 |

## Milestone 2: a window with Play

| # | Brief | Scope | Needs |
|---|---|---|---|
| 07 | Windows builds from this machine | A reproducible Windows build of the dev CLI and the app, run and checked on Windows | 06 |
| 08 | UI toolkit spike: Slint or iced | The same screen in both, measured on Windows and Linux; the rule picks one | 01, 07 |
| 09 | The app shell and the Play screen | Sidebar, version picker, Play, progress, errors in plain words, window gone while the game runs, About | 06, 08 |
| 10 | Installations | Create, edit, delete; own game folder and memory; the Installations screen; Settings | 09 |
| 11 | When the game crashes | Detect a crash, say why in plain words, open the crash report and the log | 10 |

## Milestone 3: sign-in

| # | Brief | Scope | Needs |
|---|---|---|---|
| 12 | Microsoft sign-in against a local fake | The whole chain tested against a fake of every endpoint, keyring storage, refresh, the Accounts screen, the offline rule | 10 |
| 13 | First real sign-in and online play *(blocked)* | The approved client ID, a real sign-in, a join on an online-mode server | 12, Mojang's approval |

## Milestone 4: mods

| # | Brief | Scope | Needs |
|---|---|---|---|
| 14 | Fabric and Quilt | Loader components, profile merge, launch | 10 |
| 15 | The Mods screen | List mods from their jar metadata, switch on and off, remove, add from a file, per-mod metadata | 14 |
| 16 | Mods from Modrinth | Search filtered to the installation, install with required dependencies | 15 |
| 17 | Mod updates from Modrinth | Find updates by file hash, update one or all | 16 |
| 18 | Forge and NeoForge | Run the installer's processors in the client, launch | 14 |
| 19 | Forge 1.7.10 to 1.12.2 | The legacy universal jar and launchwrapper path | 18 |
| 20 | Modrinth modpacks | Browse and install `.mrpack` as a new installation, or open a file | 16, 18 |
| 21 | CurseForge mods *(blocked)* | Search and install, the manual-download list | 16, the CurseForge key |
| 22 | CurseForge modpacks *(blocked)* | Install a pack zip as a new installation | 20, 21 |

## Milestone 5: a local server

| # | Brief | Scope | Needs |
|---|---|---|---|
| 23 | A vanilla server | Create, the player's own EULA click, basic properties, start and stop, console | 10 |
| 24 | Servers with loaders and mods | Fabric, Quilt, Forge and NeoForge servers, mods from an installation or a `.mrpack`, client-only mods left out | 18, 20, 23 |
| 25 | Playing on your server | Join from the launcher, the address friends on the network use | 23 |
| 26 | Managing players | Whitelist, operators, bans, kicks; names to UUIDs | 23 |

Letting friends from outside the home network join is left for later by the owner (2026-12-21); it
waits as a blocked todo ([open-questions.md](open-questions.md)).

## Milestone 6: release

| # | Brief | Scope | Needs |
|---|---|---|---|
| 27 | Release builds | A local `xtask` that builds the Windows zip and the Linux archive, with version and licenses | 09 |

## What the owner does

- **Now:** register the Azure app and send Mojang's review form ([sign-in.md](sign-in.md)); apply for
  a CurseForge API key ([mod-platforms.md](mod-platforms.md)). Both take days to weeks.
- **When each arrives:** tell the controller, which unblocks brief 13 or briefs 21 and 22.
- **After milestones 1, 2 and 5:** play once on the Windows PC and say how it felt.

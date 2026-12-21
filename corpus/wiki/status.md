---
summary: Where Prism Rust stands and the order to build it in, as of 2026-12-21. No code yet; 30 briefs filed in six milestones, each ending in something the owner can run - vanilla 1.13+ from the dev CLI on Linux and Windows (01-07), a window with Play, installations and 1.7.10-1.12.2 (08-12), Microsoft sign-in (13-15), mods, loaders and modpacks (16-25), a local server with players (26-29) and release builds (30). Briefs 15, 24 and 25 wait in blocked/ on the Mojang approval or the CurseForge key. Each brief's number, one-line scope and what it needs; what can run in parallel; the owner's steps. Read before picking the next brief.
updated: 2026-12-21
---

# Status

**2026-12-21:** the repo holds the README, the license and this corpus. No code. Every brief below is
filed; none is built. A brief starts only when everything in its "Needs" column is in `done/`. Briefs
whose needs are met may run side by side when they own different crates (08 beside 05 to 07, for
example), one builder per crate.

The plan was reviewed against the owner's request on 2026-12-21 and reworked: Windows builds moved to
04, milestone 1 covers 1.13 and newer, the offline profile reaches dev builds of the app so the
window can play before Mojang approves sign-in, and the large briefs were split.

## Milestone 1: vanilla 1.13 and newer from the dev CLI

Ends with the owner typing one command, on Linux or on the Windows PC, that downloads and starts a
vanilla version.

| # | Brief | Scope | Needs |
|---|---|---|---|
| 01 | Workspace, quality gates and the data folder | Cargo workspace (core, dev CLI, app stub, xtask), toolchain 1.100.1, lints, `cargo xtask check`, data folder, settings, lock, logging | |
| 02 | The HTTP client and the download engine | One client and User-Agent, endpoints, jobs with progress and cancel, bounded parallel downloads, hash then rename, retries, resume, the files cache | 01 |
| 03 | Versions, version files and rules | `Platform`, Mojang's manifest, version JSON, rules, `inheritsFrom` merge, cached metadata, fixtures, `versions` in the dev CLI | 02 |
| 04 | Windows builds from this machine | A route that needs no sudo, time-boxed; the dev CLI built for Windows runs `versions` on Windows through interop | 03 |
| 05 | Game files for 1.13 and newer | Client jar, libraries, both natives styles, assets, logging config; `install` in the dev CLI | 03 |
| 06 | Java runtimes from Mojang | The runtime index and manifests, files, links, executable bits, the component a version names; `java` in the dev CLI | 03 |
| 07 | Launch vanilla from the dev CLI | Modern arguments, classpath, the offline profile, spawn, the game's output into a capped file; plays on Linux (WSLg) and Windows | 04, 05, 06 |

## Milestone 2: a window with Play

| # | Brief | Scope | Needs |
|---|---|---|---|
| 08 | UI toolkit spike: Slint or iced | The same screen in both, measured; the rule in ui-toolkit.md picks; the loser is deleted | 01, 04 |
| 09 | The app shell and the Play screen | Sidebar, version picker, Play, progress, plain-words errors, window gone while the game runs, About; the `dev-offline` feature | 07, 08 |
| 10 | Installations and Settings | Create, edit, delete; own game folder and memory; the Installations and Settings screens | 09 |
| 11 | When the game crashes | Detect a crash, say why in plain words, open the crash report and the output file | 09 |
| 12 | Versions 1.7.10 to 1.12.2 | `minecraftArguments`, LWJGL 2 natives, Java 8 (`jre-legacy`); the picker lists 1.7.10 and newer | 07 |

## Milestone 3: sign-in

| # | Brief | Scope | Needs |
|---|---|---|---|
| 13 | The sign-in chain against a local fake | Microsoft (PKCE on loopback, device code fallback), Xbox, XSTS, Minecraft login, entitlements, profile, refresh; every step against a fake; `sign-in` in the dev CLI | 02 |
| 14 | Accounts, the keyring and the offline rule | The Accounts screen, several accounts, refresh tokens in the OS keyring (checked on Windows), the release offline rule | 09, 13 |
| 15 | First real sign-in and online play *(blocked)* | The approved client ID, a real sign-in, a join on an online-mode server | 14, Mojang's approval |

## Milestone 4: mods

| # | Brief | Scope | Needs |
|---|---|---|---|
| 16 | Fabric and Quilt | Loader components, profile merge, choosing a loader for an installation, launch | 10 |
| 17 | The Mods screen | List mods from their jar metadata, switch on and off, remove, add from a file | 16 |
| 18 | Mods from Modrinth | Search filtered to the installation, install with required dependencies | 17 |
| 19 | Modrinth modpacks | Browse and install `.mrpack` as a new installation, or open a file; a pack needing a loader not built yet says so | 18 |
| 20 | Forge 1.17+ and NeoForge | Installer spec 1: run the processors in the client, launch; Forge's support link | 16 |
| 21 | Forge 1.13 to 1.16.5 | Installer spec 0 with processors | 20 |
| 22 | Forge 1.7.10 to 1.12.2 | The legacy installer format and late 1.12.2's spec 0 without processors; launchwrapper | 12, 21 |
| 23 | Mod updates from Modrinth | Find updates by file hash, update one or all | 19 |
| 24 | CurseForge mods *(blocked)* | Search and install, the manual-download list | 18, the CurseForge key |
| 25 | CurseForge modpacks *(blocked)* | Install a pack zip as a new installation | 19, 24 |

## Milestone 5: a local server

| # | Brief | Scope | Needs |
|---|---|---|---|
| 26 | A vanilla server, and playing on it | Create, the player's own EULA click, basic properties, start and stop, console, join from the launcher, the address friends on the network use | 10 |
| 27 | Fabric and Quilt servers with mods | Loader servers, mods from an installation or a `.mrpack`, client-only mods left out | 19, 26 |
| 28 | Forge and NeoForge servers | Installer processors on the server side, legacy Forge servers | 22, 27 |
| 29 | Managing players | Whitelist (on by default since 26.3), operators, bans, kicks; names to UUIDs | 26 |

Friends from outside the home network: left for later by the owner (2026-12-21), a blocked todo
([open-questions.md](open-questions.md)).

## Milestone 6: release

| # | Brief | Scope | Needs |
|---|---|---|---|
| 30 | Release builds | `cargo xtask dist`: the Windows zip and the Linux archive, third-party notices, no `dev-offline` | 09 |

## What the owner does

- **Now:** register the Azure app and send Mojang's review form ([sign-in.md](sign-in.md)); apply for a
  CurseForge API key, asking whether an open-source launcher may ship it inside release builds
  ([mod-platforms-curseforge.md](mod-platforms-curseforge.md)). Both take days to weeks.
- **When each arrives:** tell the controller, which unblocks brief 15 or briefs 24 and 25.
- **After briefs 07, 09, 12, 22 and 26:** play once on the Windows PC (a dev build) and say how it felt.
  Brief 26's first real server start needs the owner's own click on Mojang's EULA.
- **If brief 04 finds no route without admin rights:** install rustup on Windows (the brief says how).

---
summary: What Prism Rust is and who it is for, as settled with the owner on 2026-12-21. A Minecraft Java Edition launcher in Rust for a casual player - play vanilla, sign in, add mods and modpacks, run a local server with mods and manage its players - with screens in the style of the official launcher, Prism Launcher as the reference for concepts, and resource use as a feature. Lists the screens, the platforms, what is left out and why, and the two approvals only the owner can get. Read before proposing a feature or a screen.
updated: 2026-12-21
---

# Overview

Prism Rust is a launcher for Minecraft: Java Edition, written from zero in Rust. Its player is
casual: someone who wants to start the game, try a few mods or a popular modpack, and run a small
server on their own computer so friends can join. It has to stay light enough for any computer the
game itself runs on, including old laptops with weak graphics.

The owner's words, 2026-12-21: keep it simple, fit for a casual player who wants to start, play some
local vanilla or add mods, with a local server; then creating a server, hosting it and managing its
players. Those are the main functions, and nothing beyond them gets built.

## What the player can do

1. **Play vanilla.** Pick a Minecraft version (1.7.10 and newer), press Play. The launcher downloads the game, its
   libraries, its assets and the right Java runtime from Mojang, and starts it.
2. **Sign in** with the Microsoft account that owns the game, so online play works.
3. **Keep separate installations.** Each installation is its own folder with its own worlds, mods,
   settings and memory limit, the way Prism keeps instances.
4. **Add a mod loader:** Fabric, Quilt, Forge or NeoForge, chosen when making an installation.
5. **Add mods** from Modrinth (search, install with required dependencies, update) or from a file,
   and switch them on and off. CurseForge follows once its API key is approved.
6. **Install a modpack** from Modrinth, or from CurseForge once the key is approved, as a new
   installation.
7. **Run a local server:** create it, accept Mojang's EULA with their own click, start and stop it,
   read its console and type commands. It can carry the same loader and mods as an installation.
8. **Play on it and let friends in:** join from the launcher, see the address friends on the same
   network use.
9. **Manage players:** whitelist, operators, bans and kicks.

## The screens

The look follows the official Minecraft launcher, not Prism's grid of instances: a sidebar, and a
Play screen with an installation picker, a large Play button and a progress bar. The sidebar holds
Play, Installations, Mods (for the selected installation), Servers, Accounts and Settings. The art is
our own; no Mojang art appears in the app. The window closes itself while the game runs and comes back
when the game exits, so the launcher costs almost nothing during play.

## Platforms

Windows and Linux are first-class: built, run and checked. macOS code paths are written where the
game needs them (for example the `-XstartOnFirstThread` flag) but nobody can test them yet, so macOS is
best-effort.

## Left out, on purpose

| Left out | Why |
|---|---|
| News and patch notes on the Play screen | Not needed to play; the feeds exist if the owner asks later |
| Skins | Not in the owner's list; needs the approved sign-in anyway |
| Importing Prism, MultiMC or other launchers' instances | Extra work; a player can re-create an installation or install the modpack again |
| FTB, Technic and ATLauncher modpacks | Modrinth and CurseForge hold the popular packs |
| Versions older than 1.7.10 (old alpha, beta, 1.0 to 1.6) | Legacy asset layouts and old launch formats for versions no modpack uses |
| Forge older than 1.7.10, and LiteLoader | Too old for today's casual packs ([mod-loaders.md](mod-loaders.md)) |
| Updating a modpack in place | A player reinstalls the new version as a new installation |
| Per-mod metadata files (Prism's `.index`) | Updates are found by file hash ([mod-files.md](mod-files.md)) |
| Friends outside the home network | Left for later by the owner on 2026-12-21; friends on the same network join |
| Detecting a Java already on the computer | Mojang's own runtimes are the right version every time |
| The launcher updating itself, a store, analytics | Not needed; the player downloads a new build |
| Hosting in the cloud, a server panel for remote machines | The server runs on the player's own computer |
| Other languages than English | Later, if ever |
| Screen reader support | Not yet, by the owner on 2026-12-22; it doesn't count in brief 08's toolkit choice |

## What only the owner can do

Two approvals take days to weeks, and the briefs that need them wait in `briefs/blocked/`:

1. **Microsoft sign-in:** register an app in Azure (personal Microsoft accounts) and send Mojang's
   review form for Minecraft API access ([sign-in.md](sign-in.md)). Until Mojang approves it, the last
   call of the sign-in chain fails with 403.
2. **CurseForge:** apply for an API key ([mod-platforms.md](mod-platforms.md)).

Neither the client ID nor the key is ever committed: the build reads them from the environment.

## Where to read next

How the work is ordered: [status.md](status.md). The calls behind the stack:
[decisions.md](decisions.md). The words the code and the screens use: [glossary.md](glossary.md).

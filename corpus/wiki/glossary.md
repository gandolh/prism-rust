---
summary: Prism Rust's vocabulary, settled 2026-12-21. Installation, game folder, data folder, version, component, loader, mod, modpack, Java runtime, account, offline profile, dev build, dev CLI, manual-download list, server, whitelist, operator, each with the words it replaces. Code, screens and briefs use these words.
updated: 2026-12-21
---

# Glossary

Code, screens and briefs use these words. Where the game itself names a thing (whitelist,
operator), the launcher uses the game's word.

**Installation.** A self-contained setup the player can launch: a game version, an optional loader,
its own game folder, its own memory limit. The official launcher's word; Prism calls it an instance.
_Avoid_: instance, profile.

**Game folder.** The folder an installation runs the game in: worlds (`saves/`), `mods/`, `config/`,
resource packs, logs. Each installation has its own.
_Avoid_: .minecraft, instance folder.

**Data folder.** The launcher's own folder: settings, cached metadata, the shared libraries, assets,
Java runtimes, and every installation and server.
_Avoid_: launcher folder, app dir.

**Version.** A Minecraft version id from Mojang's manifest, such as `1.20.1` or `26.4.1`, and its type:
release, snapshot, old beta, old alpha.
_Avoid_: game version (except where an API calls it that).

**Component.** One entry in an installation's ordered list of what it is made of: the game version
first, then a loader and its version. Changing a loader version changes one component. Prism's idea.
_Avoid_: patch, layer.

**Loader.** Fabric, Quilt, Forge or NeoForge: what lets the game load mods.
_Avoid_: mod loader (fine in prose for players), modloader, API.

**Mod.** A jar in an installation's or a server's `mods/` folder. A disabled mod keeps its file with
a `.disabled` suffix.
_Avoid_: plugin, addon.

**Modpack.** A set of mods, settings and files installed together as a new installation, from a
Modrinth `.mrpack` or a CurseForge zip.
_Avoid_: pack (alone, in code), profile.

**Java runtime.** One of Mojang's Java builds, named by component (`jre-legacy`, `java-runtime-delta`
and so on), downloaded into the data folder.
_Avoid_: JRE, JDK, Java install.

**Account.** A Microsoft account that owns the game, signed in through the Microsoft, Xbox and
Minecraft services chain.
_Avoid_: profile, user, login.

**Offline profile.** A player name with a derived UUID and no account: in the dev CLI and dev builds,
and in release builds only after the player has added an account that owns the game.
_Avoid_: cracked, offline account, demo.

**Dev build.** A build of the app with the `dev-offline` feature, which adds an offline profile;
used for the owner's play-tests and never released.
_Avoid_: debug build (that is about optimisation), test build.

**Dev CLI.** The command-line binary that drives the core library without a window; used by
builders and tests.
_Avoid_: CLI app, console mode.

**Manual-download list.** The list of CurseForge files a player must download in a browser because
their authors block launchers, shown with a link per file.
_Avoid_: blocked mods (in the UI).

**Server.** A Minecraft server the launcher creates and runs on the player's own computer.
_Avoid_: realm, host, world (a server has worlds).

**Whitelist.** The players allowed on a server when the whitelist is on; the game's own word and
file (`whitelist.json`).
_Avoid_: allowlist.

**Operator.** A player with command rights on a server (`ops.json`).
_Avoid_: admin, mod (for a person).

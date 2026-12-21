---
summary: A map of Prism Launcher's source and ideas for Prism Rust builders, checked against Prism commit 4ecd732 (2026-12-20). For each feature (data folder, installations and instance.cfg, components and mmc-pack.json, the meta index, downloads, launch steps, Java, accounts, mods and .index, Modrinth, CurseForge and the blocked-mods dialog, modpacks, logs and crashes, settings) it names the files to read, the idea to take and what we do differently. Lists Prism's launch steps, what we leave out and the license rules for ported code.
updated: 2026-12-21
---

# Prism reference

Prism Launcher is the reference for concepts and behaviour, not a code base to port. Paths below are inside Prism's repository and were checked to exist at commit 4ecd732. Read them for behaviour; write our own Rust. Our words: "installation" for Prism's instance, official-launcher screens, no meta server, Mojang's Java only ([decisions.md](decisions.md), [glossary.md](glossary.md)). Mojang's JSON is read directly by us; Prism reads its own converted files ([launching.md](launching.md)).

## Data folder

- Read: `launcher/Application.cpp` (settings registration around lines 640 to 770, the `HttpMetaCache` bases near line 1023), `launcher/FileSystem.cpp`.
- Layout in Prism: `instances/`, `libraries/`, `assets/`, `meta/`, `java/`, `cache/`, `icons/`, `mods/` (a central mods folder), `metacache` (a JSON index of cached downloads), `instgroups.json`, the settings file, `accounts.json`. Portable mode: a `portable.txt` or `UserData` folder next to the executable.
- Take: one root with fixed sub-folders, shared libraries and assets across installations, portable mode by a marker file.
- Differ: our layout is in [architecture.md](architecture.md); no icons, no groups, no central mods folder (mods live per installation), no migration code.

## Installations and instance.cfg

- Read: `launcher/BaseInstance.cpp` and `launcher/minecraft/MinecraftInstance.cpp` (settings registered in the constructor, near lines 190 to 280), `launcher/InstanceList.cpp` (scan of folders holding `instance.cfg`, line 523; load at 708), `launcher/settings/INISettingsObject.cpp`, `launcher/settings/OverrideSetting.cpp`.
- An instance is a folder with `instance.cfg` (INI), `mmc-pack.json`, optional `patches/`, and a game folder named `minecraft` or `.minecraft` (`MinecraftInstance.cpp` line 374). Keys: `name`, `iconKey`, `notes`, `lastLaunchTime`, `totalTimePlayed`, `OverrideMemory` with `MinMemAlloc` and `MaxMemAlloc`, `OverrideJavaArgs`, `OverrideWindow`, `JoinServerOnLaunch`, `UseAccountForInstance`. The pattern that matters: each group of per-instance values has an `Override...` boolean that decides whether the instance or the global value applies.
- Take: a folder per installation, a plain config file, a per-installation override over global settings, a scan of the folder at start.
- Differ: TOML ([engineering.md](engineering.md)), only name, game version, loader, memory, JVM options and window size at first; no icons, notes, playtime, wrapper or pre/post commands, no shortcuts, no instance copy or export, no "use latest version" mode. Their `.minecraft` versus `minecraft` fallback is a legacy trap we avoid by choosing one name.

## Components and mmc-pack.json

- Read: `launcher/minecraft/PackProfile.cpp` (file format near lines 100 to 170: `formatVersion` 1, `components[]`; path at 274), `launcher/minecraft/Component.cpp`, `launcher/minecraft/ComponentUpdateTask.cpp`, `launcher/minecraft/LaunchProfile.cpp`, `launcher/minecraft/VersionFile.cpp`.
- A component is `uid` (`net.minecraft`, `net.minecraftforge`, `net.neoforged`, `net.fabricmc.fabric-loader`, `org.quiltmc.quilt-loader`, ...), `version`, and flags `dependencyOnly`, `important`, `disabled`, plus cached name, version and requires/conflicts so the UI works offline. A launch folds the components, in order, into one `LaunchProfile` (libraries, main class, arguments, traits).
- Take: an ordered list of components, one per thing the game is made of; changing a loader version changes one entry; dependencies between components (Fabric needs an intermediary) resolved by a task.
- Differ: we keep the version JSON from Mojang untouched and merge a loader profile with the `inheritsFrom` rules ([mod-loaders.md](mod-loaders.md)). No `patches/` overrides, no custom components, no jar mods, no agents, no LWJGL switching. The merge is our code, tested on fixtures.

## The meta index

- Read: `launcher/meta/Index.cpp`, `launcher/meta/VersionList.cpp`, `launcher/meta/BaseEntity.cpp` (download, validate, cache), `launcher/meta/JsonFormat.cpp`; the URL is `Launcher_META_URL` in the top-level `CMakeLists.txt` (line 205).
- Prism's meta server publishes an `index.json` of uids and a file per version, converted from Mojang, Forge and others; the launcher checks hashes and falls back to its cache offline.
- Take: nothing of the server. Take the cache discipline: hash-checked files, an offline fallback, one entity type with "load from cache, then update".
- Differ: no meta server. We read Mojang's manifest, Fabric's and Quilt's meta, Forge's and NeoForge's installers directly ([decisions.md](decisions.md)). Never call Prism's meta URL.

## Downloading and caching

- Read: `launcher/net/NetJob.cpp`, `launcher/net/Request.cpp`, `launcher/net/FileSink.cpp`, `launcher/net/ChecksumValidator.h`, `launcher/net/HttpMetaCache.cpp`, `launcher/net/MetaCacheSink.cpp`, `launcher/ExponentialSeries.h`, `launcher/tasks/ConcurrentTask.cpp`.
- Ideas: a job of many requests with a concurrency cap (setting `NumberOfConcurrentDownloads` 6, `RequestTimeout` 15 seconds, line 658 of `Application.cpp`), sinks that write to a temp file then move it, validators for sha1, retry with growing delay, an ETag/MD5-backed cache index with a per-purpose base folder (`libraries`, `asset_indexes`, `meta`, `java`, `cache/...`).
- Differ: hash-and-size from the JSON is the cache key, so no separate index; a bounded task pool, a cancel token, `reqwest` ([engineering.md](engineering.md)). No proxy page.

## Launch steps

Prism builds a `LaunchTask` of ordered steps in `MinecraftInstance::createLaunchTask` (`launcher/minecraft/MinecraftInstance.cpp`, line 1144); the framework is `launcher/launch/LaunchTask.cpp`, `LaunchStep.cpp`, `TaskStepWrapper.cpp`; step classes sit in `launcher/launch/steps/` and `launcher/minecraft/launch/`.

| # | Prism step | We need it? |
|---|---|---|
| 1 | `TextPrint` (header) | no; a log line |
| 2 | `CreateGameFolders` (game folder, `server-resource-packs`) | yes |
| 3 | `LookupServerAddress` (SRV record for a join target) | later, for a typed server address; localhost and LAN need none |
| 4 | `LaunchCommand` pre-load | no |
| 5 | `MinecraftLoadAndCheck` (load the component metadata) | yes, as "resolve versions" |
| 6 | `AutoInstallJava`, `CheckJava`, `VerifyJavaInstall` | yes, reduced to "ensure Mojang's runtime" ([java-runtime.md](java-runtime.md)) |
| 7 | `ClaimAccount` plus the update tasks (`LibrariesTask`, `AssetUpdateTask`, `FoldersTask` in `launcher/minecraft/update/`) | yes: refresh the token, download libraries and assets |
| 8 | `EnsureOfflineLibraries` | no; offline play checks files present |
| 9 | `ModMinecraftJar` | no (jar mods) |
| 10 | `ScanModFolders` | no; our mod list is read when the screen opens |
| 11 | `EnsureAvailableMemory` (warn on low RAM) | yes, as a warning before the start |
| 12 | `LaunchCommand` pre-launch | no |
| 13 | `PrintInstanceInfo` | no |
| 14 | `ExtractNatives` | yes, for versions up to 1.18.2 |
| 15 | `ReconstructAssets` (legacy `virtual` and `resources` copies) | yes, for old versions |
| 16 | `LauncherPartLaunch` (spawn, pipe output, map exit to crash) | yes |
| 17 | `LaunchCommand` post-exit, `QuitAfterGameStop` | no; our window comes back by itself |

Each step reports success or a failure with a message; the controller stops at the first failure. Take that shape as a list of named steps with progress and cancel.

## Java

- Read: `launcher/minecraft/launch/AutoInstallJava.cpp`, `launcher/java/download/ManifestDownloadTask.cpp` (Mojang's file manifest, sha1, executable flag), `launcher/java/download/SymlinkTask.cpp`, `launcher/java/JavaUtils.cpp` (system search), `launcher/java/JavaChecker.cpp`, `launcher/SysInfo.cpp` (default memory), `launcher/minecraft/launch/EnsureAvailableMemory.cpp`.
- Prism offers Mojang, Adoptium and Azul runtimes through meta uids `net.minecraft.java`, `net.adoptium.java`, `com.azul.java` (`launcher/ui/java/InstallJavaDialog.cpp`) and also searches the system for Javas.
- Take: the Mojang manifest download with per-file sha1 and the executable bit; a memory sanity check.
- Differ: only Mojang's runtimes, read from Mojang's index; no system search, no Java picker, no checker that runs `java -version`.

## Microsoft accounts

- Read: `launcher/minecraft/auth/AuthFlow.cpp`, `launcher/minecraft/auth/steps/` (`MSAStep`, `MSADeviceCodeStep`, `XboxUserStep`, `XboxAuthorizationStep`, `LauncherLoginStep`, `EntitlementsStep`, `MinecraftProfileStep`), `launcher/minecraft/auth/AccountData.cpp`, `MinecraftAccount.cpp`, `AccountList.cpp`, `launcher/ui/dialogs/MSALoginDialog.cpp`.
- Take: the chain as separate steps, each with its own error, a device-code fallback, an account list with a selected account, token refresh before launch.
- Differ: our chain and its approvals are in [sign-in.md](sign-in.md). Prism's client ID lives in its public `CMakeLists.txt` (`Launcher_MSA_CLIENT_ID`); never reuse it, or the CurseForge key next to it. Tokens go to the OS keyring, not a file.

## Mods folder and per-mod metadata

- Read: `launcher/minecraft/mod/ModFolderModel.cpp`, `ResourceFolderModel.cpp` (`indexDir()` is `<mods>/.index`, line 83 of the header), `Resource.cpp` (the `.disabled` suffix, line 61), `launcher/minecraft/mod/tasks/LocalModParseTask.cpp` (jar metadata), `LocalResourceUpdateTask.cpp` (creates `.index`), `launcher/modplatform/packwiz/Packwiz.cpp`, `launcher/modplatform/helpers/HashUtils.cpp`.
- A mod is a file in `mods/`; disabling renames to `.jar.disabled`. Updates and origin live in `mods/.index/<slug>.pw.toml` in packwiz format: `name`, `filename`, `side`, `[download]` (`mode`, `hash-format`, `hash`, url), and `[update.modrinth]` (`mod-id`, version) or `[update.curseforge]` (`file-id`, `project-id`). On Windows the folder gets the hidden attribute.
- Take: the suffix for disable, the per-mod record next to the file, matching local files to platform versions by hash. Details in [mod-files.md](mod-files.md).
- Differ: no resource-pack, shader, data-pack or world managers, no central mods folder, no dependency solver beyond required dependencies.

## Modrinth

- Read: `launcher/modplatform/modrinth/ModrinthAPI.cpp`, `ModrinthPackIndex.cpp`, `ModrinthCheckUpdate.cpp`, `ModrinthInstanceCreationTask.cpp`, `launcher/modplatform/ResourceAPI.cpp`, `launcher/ui/pages/modplatform/ModPage.cpp`, `ModModel.cpp`, `launcher/ui/dialogs/ResourceDownloadDialog.cpp`.
- Take: search with filters (version, loader), pick a version, required dependencies, update by file hash. Our contract: [mod-platforms.md](mod-platforms.md).
- Differ: a single flat list on the Mods screen of the selected installation, not a page per resource type; a User-Agent that names us and a contact (Prism sets one in `Application.cpp`, line 1952).

## CurseForge ("flame") and the blocked-mods dialog

- Read: `launcher/modplatform/flame/FlameAPI.cpp`, `FlameModIndex.cpp`, `FileResolvingTask.cpp`, `launcher/modplatform/flame/FlameInstanceCreationTask.cpp` (blocked list built near line 600), `PackManifest.cpp`, `launcher/ui/dialogs/BlockedModsDialog.cpp`, `BlockedModsDialog.h`.
- When a file's author forbids third-party downloads, the API gives no download URL. Prism collects those into a list with a page link for each, watches the downloads folder (and the mods folder) for new files, hashes each new file and matches it to the wanted hash, then moves it in. The folder is the `DownloadsDir` setting.
- Take: the idea whole: list, link, watch, hash-match, move. We call it the manual-download list ([glossary.md](glossary.md), [mod-platforms-curseforge.md](mod-platforms-curseforge.md)).
- Differ: plain wording; our own API key, applied for and never committed.

## Modpack installs

- Read: `launcher/modplatform/modrinth/ModrinthInstanceCreationTask.cpp`, `launcher/modplatform/flame/FlameInstanceCreationTask.cpp`, `launcher/InstanceTask.cpp`, `InstanceImportTask.cpp`, `launcher/modplatform/helpers/OverrideUtils.cpp`, `launcher/ui/pages/modplatform/OptionalModDialog.cpp`.
- Flow: read the pack index, create an installation in a staging folder, set its components, download files, copy `overrides`, move the folder into place. A failed install leaves nothing behind. Optional files are listed for the player to pick.
- Take: staging then rename, overrides last, a managed-pack marker for later updates.
- Differ: Modrinth `.mrpack` first, CurseForge zip later; no FTB, Technic, ATLauncher, packwiz, no import of other launchers' instances.

## Logs and crashes

- Read: `launcher/LoggedProcess.cpp` (line-by-line stdout/stderr with state), `launcher/logs/LogParser.cpp` (the `[time] [thread/LEVEL]` regex, line 339, and the `log4j:Event` XML), `launcher/minecraft/launch/LauncherPartLaunch.cpp` (non-zero exit means "Game crashed", lines 172 to 190), `launcher/launch/LogModel.cpp`, `launcher/logs/AnonymizeLog.cpp`, `launcher/ui/pages/instance/LogPage.cpp`, `OtherLogsPage.cpp`.
- `MinecraftInstance.cpp` line 1088 lists the places Prism looks: `crash-reports/`, `logs/` and the game folder.
- Take: a log model with levels, a censor filter that hides the access token, a crash as "exit code not zero", the newest report shown.
- Differ: plain-language cause for the common crashes (out of memory, wrong Java, a bad mod) from [launching.md](launching.md); no log upload; no console window by default. Prism has no server runner: `launcher/ui/pages/instance/ServersPage.cpp` edits `servers.dat` and `ServerPingTask.cpp` and `McResolver.cpp` ping a server; we do not copy those.

## Settings

- Read: `launcher/settings/SettingsObject.cpp`, `Setting.cpp`, `OverrideSetting.cpp`, `PassthroughSetting.cpp`; pages `launcher/ui/pages/global/JavaPage.cpp`, `LauncherPage.cpp`.
- Take: a typed setting with a default and one place that registers all; instance values layered over global.
- Differ: a handful of settings (memory, JVM options, close-on-launch behaviour, downloads folder, theme) behind one Settings screen; no proxy, API or external-tools pages.

## What Prism has that we leave out

News feed, skins and capes (`launcher/minecraft/skins/`), instance import of Prism, MultiMC and others, FTB, Technic and ATLauncher packs, legacy Forge below 1.7.10 and LiteLoader, system Java detection, the self-updater (`launcher/updater/`), analytics, icons and groups, screenshots page, world manager, resource, shader and texture pack managers, pre/post commands and wrapper commands, MangoHud, gamemode and Zink options, translations, proxy settings, shortcuts. Reasons: [overview.md](overview.md).

## License

Prism Launcher is GPL-3.0-only with parts under Apache-2.0 from MultiMC (`COPYING.md` in Prism's repository lists them, along with bundled libraries under LGPL, MIT and others). Prism Rust is GPL-3.0-only too.
- Ideas, formats and behaviour are not copyrightable; reading Prism and writing our own code is clean.
- Code translated or ported keeps Prism's file header: the SPDX line, the copyright lines, and for MultiMC-derived files the Apache notice. Say in the file that it derives from the named Prism file.
- Never copy Prism's metadata, its MSA client ID or its CurseForge key; those are Prism's identities.
- Prism asks forks and projects built on its ideas not to look like it or imply its endorsement: the name stays Prism Rust, no Prism logo.

## Sources

- Prism Launcher, shallow clone at commit 4ecd732 (2026-12-20), read 2026-12-21; every `launcher/...` path above was listed in that tree.
- Prism `COPYING.md` and `LICENSE`.
- Related pages: [launching.md](launching.md), [mod-loaders.md](mod-loaders.md), [servers.md](servers.md).

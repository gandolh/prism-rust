---
summary: How to install and launch a vanilla Minecraft version from Mojang's own metadata, exact enough to build from - manifest, version JSON and inheritsFrom, the rule engine, libraries and natives in both eras, client jar, assets including the legacy layouts, logging config, every argument placeholder, classpath, spawning, crash detection, the offline development profile, Quick Play, a test set of versions and the traps found. Checked on 2026-12-21 against all 936 live version JSONs and Prism's source; 26.4.1 and 1.16.5 were launched on 2026-12-22, with the log lines that show they reached the title screen; 1.7.10 to 1.12.2 are installed and their command line is built since 2026-12-23, and none of them has been started yet. The Java runtime part is in java-runtime.md, sign-in in sign-in.md.
updated: 2026-12-29
---
# Launching a vanilla version

Every claim below was checked on 2026-12-21 against Mojang's live metadata (all 936 version JSONs, sha1-verified, and all 58 asset indexes) and Prism Launcher's source (commit of 2026-12-20). On 2026-12-22 core started 26.4.1 on Linux and Windows and 1.16.5 on Linux from these rules ([Reaching the title screen](#reaching-the-title-screen)); no other version has been started. Since 2026-12-23 core also installs 1.7.10 to 1.12.2 and builds their command line. Runtimes: [java-runtime.md](java-runtime.md). Accounts: [sign-in.md](sign-in.md).

Prism is a weak model for this part: it never reads Mojang's JSON at launch. Its metadata server flattens `arguments` into a `minecraftArguments` string plus "traits", drops `--clientId`/`--xuid` and JVM rules, and patches libraries. Its `Rule.cpp` checks only the OS name. This launcher reads Mojang's JSON directly, so it needs the full rule engine below.

## The pipeline

1. Manifest: find the version, note its `sha1`.
2. Version JSON: download, verify sha1, merge any `inheritsFrom` parent (loaders, later).
3. Java runtime for `javaVersion.component` ([java-runtime.md](java-runtime.md)); its architecture feeds the rules.
4. Libraries: evaluate rules, download, verify; extract old-style natives.
5. Client jar `versions/<id>/<id>.jar`.
6. Asset index and objects; build `virtual` or `resources` copies for old versions.
7. Logging config file.
8. Arguments: evaluate rules and features, split, substitute.
9. Spawn java in the game folder, read output, detect a crash.

## Version manifest

`GET https://piston-meta.mojang.com/mc/game/version_manifest_v2.json`: `latest.release`, `latest.snapshot`, and `versions[]` with `id`, `type`, `url`, `time`, `releaseTime`, `sha1`, `complianceLevel`. On 2026-12-21: 105 `release`, 770 `snapshot`, 26 `old_beta`, 35 `old_alpha`; `latest.release` and `latest.snapshot` were both `26.4.1`, so `latest.snapshot` can name a release. Ids are not path-safe by assumption: twelve contain spaces (`1.14 Pre-Release 1`, `3D Shareware v1.34`). Mojang republishes old JSONs (1.21.x got new files on 2026-12-17), so cache a version JSON by the manifest's `sha1` and refetch when it changes.

**The floor:** core plays every `release` and `snapshot` whose `releaseTime` is 1.7.10's (`2014-05-14T17:29:23+00:00`) or later, and refuses the rest with "Prism Rust plays Minecraft 1.7.10 and newer." The first snapshot in is 14w20a; 14w19a and the 1.7.10 pre-releases came out before 1.7.10. Checked in all 936 version files: the file's `type` and `releaseTime` give the same answer as the manifest's, and each version from the floor on has either `arguments` or `minecraftArguments`, never both or neither. A loader's file can't be asked: Forge's for 1.7.10 has the `releaseTime` `1960-01-01T00:00:00-0700`, so core skips the check on a file with `inheritsFrom`.

## Version JSON

Fields that matter: `id`, `type`, `mainClass`, `libraries`, `downloads.client` (`sha1`, `size`, `url`; present in all 936), `assetIndex` (`id`, `sha1`, `size`, `totalSize`, `url`), `assets` (always equals `assetIndex.id`), `javaVersion`, `logging.client`, and either `minecraftArguments` (349 versions, through 1.12.2) or `arguments` (587 versions, from 17w43a). `minimumLauncherVersion`, `complianceLevel` and `releaseTime` are informational.

Missing fields: no `javaVersion` and no `complianceLevel` in 18 versions (13w24a to 13w38c, so 1.6 to 1.6.4); no `logging` in 114 (everything before 13w39a). The 26.1 line adds `arguments.default-user-jvm`.

`inheritsFrom` (loader profiles, not vanilla): load the parent, then merge. As minecraft-launcher-lib implements it (the official launcher is closed source, so unverified): child libraries first, then the parent libraries whose `group:artifact` the child doesn't have. Compare with the child only: the recorded releases from 1.13 to 1.18.2 list each LWJGL module a second time, under the same name, for its natives, and both entries have to survive. Lists inside `arguments` are parent first, then child; every other key takes the child's value (`mainClass`, `id`). Key the dedupe on `group:artifact` plus classifier, never on the full name with version.

## Rules

A rule list decides whether a library or argument applies. With no `rules`, it applies. Otherwise start at disallow; for each rule whose conditions all match, set the result to its `action`; the last match wins. Conditions:

- `os.name`: `windows`, `osx`, `linux`. Map from the host, not from Java.
- `os.arch`: only `x86` occurs; it means a 32-bit x86 runtime. Match against the chosen runtime's architecture.
- `os.version`: a regex tested against the OS version. Occurs as `^10\.` (Windows, 17w43a to 23w17a, so 1.13 to 1.19.4) and `^10\.5\.\d$` (macOS 10.5, old LWJGL). Use `10.0.<build>` on Windows (read via `RtlGetVersion`; plain version APIs lie without a manifest) and the product version on macOS.
- `os.versionRange` (`min`, `max`, dotted numbers): only in 26.x `default-user-jvm`, Windows only. One range has only `min`, the other only `max`, both `10.0.17134`. Compare numerically per part. Whether the bounds are inclusive is unverified; take `min` inclusive and `max` exclusive so exactly one branch matches.
- `features`: a map of name to bool; it matches when every listed feature equals the launcher's value, and an unknown feature counts as false. Features in vanilla: `is_demo_user`, `has_custom_resolution`, `has_quick_plays_support`, `is_quick_play_singleplayer`, `is_quick_play_multiplayer`, `is_quick_play_realms`.

## Libraries

Path: `libraries/<downloads.artifact.path>`; URL, `sha1` and `size` sit beside it (no vanilla library lacks a sha1 or url, and none uses a bare `url` field; Forge does). Without `downloads`, derive the path from the maven name: `group` dots to slashes, then `artifact/version/artifact-version[-classifier].jar`, where a trailing `@ext` changes the extension (loaders only).

Old style, until 22w19a (every release up to 1.18.2): a library may carry `natives` (OS name to classifier key) and `downloads.classifiers`. Pick `natives[os]`, replace `${arch}` with `64` or `32` (the runtime's bitness; occurs in 1.7.10's Twitch natives), download `downloads.classifiers[key]`, and unzip it into the natives folder, skipping entries that start with any `extract.exclude` prefix (always `META-INF/`). The classifier jar is never on the classpath. Some entries have only classifiers, no artifact (`jinput-platform`, and `lwjgl-platform` in 1.7.10): nothing to put on the classpath. 1.12.2's `lwjgl-platform` 2.9.4 has both, so its plain jar is on the classpath, and its 2.9.2 for macOS has only classifiers. 22w18a and 22w19a use the value `linux-x86_64` for netty.

New style, from 1.19-pre1 (22w18a on Windows ARM): natives are ordinary libraries named `group:artifact:version:natives-<platform>`, gated by OS name only, so on Windows all of `natives-windows`, `-windows-x86` and `-windows-arm64` pass, and on macOS both `-macos` and `-macos-arm64`. Put them on the classpath and extract nothing: LWJGL 3, netty and JNA unpack themselves into the folders the JVM arguments name. LWJGL picks the right architecture inside the jar. Skipping jars whose suffix names another architecture saves downloads (Prism's metadata does this); the plain `natives-<os>` jar is x86_64.

Natives folder: one per launch inside the installation, emptied before and deleted after the game exits (Prism keeps `natives/` in the instance and deletes it after the run). From 26.2-snapshot-1 the JVM args point at `${natives_directory}/java`, `/jna`, `/lwjgl` and `/netty`: create all four first.

ARM gaps: vanilla never ships Linux ARM natives; macOS and Windows ARM natives exist only from 1.19. Prism fills the gap with a library patch list that adds community and build.lwjgl.org natives for `linux-arm64`, `linux-arm32` and `osx-arm64`, and maps classifiers by `os-arch`. Under "Mojang runtimes only", older versions on ARM Macs and Windows run on the x64 runtime under emulation, and Linux ARM is unsupported ([java-runtime.md](java-runtime.md)).

On macOS, core renames extracted `.jnilib` files to `.dylib`, as Prism does for Java 8 and up. In 1.7.10 that is `liblwjgl` and `libjinput-osx`; in 1.12.2 only the latter, since LWJGL 2.9.2's jar has `.dylib` already. None of these jars holds one name with both endings.

## Assets

Download `assetIndex.url` to `assets/indexes/<id>.json` and verify it. Each `objects` entry is `"<name>": {"hash", "size"}`; fetch `https://resources.download.minecraft.net/<hash[0..2]>/<hash>` to `assets/objects/<hash[0..2]>/<hash>`, once per hash: most indexes map several names to one hash (`legacy` has 506 shared hashes). The newest index (`36`) has 5,404 entries.

| Index | Flag | Used by | Extra step | `${game_assets}` |
|---|---|---|---|---|
| `pre-1.6` | `map_to_resources: true` | rd-132211 to 13w23b (to 1.5.2) | copy each object to `<game folder>/resources/<name>` | that `resources` folder |
| `legacy` | `virtual: true` | 13w24a to 13w48b (1.6 to 1.7.2) | copy to `assets/virtual/legacy/<name>` | `assets/virtual/legacy` |
| all others | none | 1.7.3 on | none | not used |

## Logging config

`logging.client` = `{argument: "-Dlog4j.configurationFile=${path}", file: {id, sha1, size, url}, type: "log4j2-xml"}`. Store the file in `assets/log_configs/<id>` and add the argument with `${path}` set to its absolute path. Ids: `client-1.7.xml` (13w39a to 17w14a), `client-1.12.xml` (17w15a to 24w36a), `client-1.21.2.xml` (24w37a on). Always pass it: the JSONs of 1.7 to 1.18.1 still list log4j 2.0-beta9, 2.8.1 or 2.14.1, which Log4Shell affects, and these files are Mojang's fix (1.7 file: a `RegexFilter` denying `${`; later files: `%msg{nolookups}`). 1.18.2 ships 2.17.0. Prism swaps the log4j jars instead. Tried on 2026-12-23 with each version's own classpath and Java 8, without the game: 1.7.10 drops a line with `${jndi:...}` in it, 1.12.2 prints it as it is, and neither looks it up. 1.12.2's file needs `LegacyXMLLayout`, a class in `com.mojang:patchy`: on a classpath without that jar log4j falls back to a layout that does look it up. The files also make the game print each log line to stdout as a `<log4j:Event logger level timestamp thread><log4j:Message><![CDATA[...]]>` element (Prism's `LogParser` reads these); lines outside an event are plain text.

## Arguments

Final command: `java`, then the evaluated `default-user-jvm`, then the evaluated JVM arguments, then the memory, then the logging argument, then `mainClass`, then the game arguments. Split every template into tokens first and substitute per token, so values with spaces (paths, ids) stay one argument; never build a shell string.

Modern (`arguments`): `jvm` and `game` are arrays of strings or `{rules, value}` objects, `value` a string or array; `default-user-jvm` also has an object with a `value` and no `rules`, which always applies. `default-user-jvm` (26.1-snapshot-2 on) holds the official launcher's default for its editable JVM field: in 26.4.1 `-XX:ErgoHeapSizeLimit=4G -XX:MaxRAMPercentage=25 -XX:+UseCompactObjectHeaders -XX:+AlwaysPreTouch -XX:+UseStringDeduplication`, plus `-XX:+UseZGC` or a G1 set chosen by Windows build. Memory (since 2026-12-27): the list always goes on the command line, first. A size somebody chose, the installation's or the settings' default, adds `-Xmx<N>M` after the version's JVM arguments: `-Xmx` wins over `ErgoHeapSizeLimit` and `MaxRAMPercentage`, and the collector and the other flags stay. Without a size, a version with the list gets no `-Xmx`, and any other version gets `-Xmx` with Prism's rule: 4,096 MB, or two thirds of the memory of a computer with less than 6 GB.

Legacy (`minecraftArguments`): one space-separated game string; no JVM list. Core takes 1.13's list, in its order, then the memory flag as for any version without a default of its own. The list comes without `-XstartOnFirstThread`, which LWJGL 2 versions must not get: `-XX:HeapDumpPath=MojangTricksIntelDriversForPerformance_javaw.exe_minecraft.exe.heapdump` (Windows), `-Dos.name=Windows 10` and `-Dos.version=10.0` (Windows, under the `os.version` `^10\.` rule; Mojang's Windows `jre-legacy` is Java 8u51, older than Java 8's own Windows 10 detection), `-Xss1M` (x86), `-Djava.library.path=${natives_directory}`, `-Dminecraft.launcher.brand=${launcher_name}`, `-Dminecraft.launcher.version=${launcher_version}`, `-cp ${classpath}`. Versions up to 1.5.2 take two positional values (`${auth_player_name} ${auth_session}`) and use `net.minecraft.launchwrapper.Launch`.

| Placeholder | Fill with | Seen in |
|---|---|---|
| `auth_player_name` | profile name | all |
| `auth_uuid` | profile id, 32 hex digits | 13w36a on |
| `auth_access_token` | Minecraft access token | 13w38a on |
| `auth_session` | `token:<access token>:<uuid>`, or `-` without a token | rd-132211 to 13w41b |
| `user_type` | `msa` (Prism sends `offline` for offline) | 1.7.4 to 1.21.8 |
| `user_properties` | `{}` | 13w47a to 1.8.9 |
| `auth_xuid`, `clientid` | drop the flag and value (Prism does); see [sign-in.md](sign-in.md) | 21w38a on |
| `version_name` / `version_type` | `id` / `type` of the version JSON | 13w23a on / 16w05b on |
| `game_directory` | absolute game folder | all but the earliest |
| `game_assets` | see the assets table | to 13w48b |
| `assets_root` / `assets_index_name` | absolute `assets` / `assetIndex.id` | 13w49a on |
| `natives_directory` | absolute per-launch natives folder | JVM, 17w43a on |
| `launcher_name` / `launcher_version` | the app's name / version | JVM, 17w43a on |
| `classpath` | joined classpath | JVM, 17w43a on |
| `resolution_width`, `resolution_height` | window size, with `has_custom_resolution` | 17w43a on |
| `quickPlayPath`, `quickPlaySingleplayer`, `quickPlayMultiplayer`, `quickPlayRealms` | see Quick Play | 23w14a on |
| `library_directory`, `classpath_separator` | absolute `libraries`, `;` or `:` | loader profiles only |

An unknown placeholder becomes an empty string with a logged warning (Prism does the same). `--userType` left the JSON in 25w31a (1.21.9); `--demo` comes from the `is_demo_user` rule; for legacy versions add `--demo` yourself.

## Classpath and spawning

Classpath: every applying library with an artifact, in merged order, duplicates removed by path (1.5.2 lists `jinput-platform` twice; 1.16.5 lists `org.lwjgl:lwjgl:3.2.2` twice, once plain, once with natives: keep one classpath entry, still extract the natives), then the client jar last. Separator `;` on Windows, `:` elsewhere.

Spawn the runtime's `java` (`javaw.exe` on Windows) with the working directory set to the game folder; the game writes `logs/`, `crash-reports/` and `hs_err_pid<pid>.log` relative to it. Pass arguments as an array. On macOS, `-XstartOnFirstThread` comes from the JSON rule for LWJGL 3 versions only. Pipe stdout and stderr, and keep reading both, or the game blocks on a full pipe.

## Logs and crash detection

The launcher's window is gone while the game runs ([overview.md](overview.md)), so nothing shows the log live: keep reading the pipes into a capped file beside `logs/latest.log`. Prism counts any non-zero exit code, or a kill by signal, as a crash, and stops there. Exit codes seen on 2026-12-22: 0 when 26.4.1's window was closed on Windows, 143 after a TERM signal on Linux (Java exits by itself, with a code and not by the signal), 1 when 26.4.1 lost its display.

After the exit `crates/core/src/launch/crash.rs` reads the last 2 MiB of the output, of the newest `crash-reports/crash-*.txt` and of the newest `hs_err_pid*.log`, Java's own report. Only files from 2 s before the start or later count. The one it offers to open never holds the sign-in: Java's report repeats the command line, so a file with the token or the profile ID in it is left alone and a masked copy, `logs/launcher-crash.log`, is offered. The first line that fits is the reason (built 2026-12-27; no real crash has gone through it yet):

| What was found | Reason |
|---|---|
| exit code 0 and no new crash report | a normal end |
| `java.lang.OutOfMemoryError` in any of the three, or a Java report that opens with "There is insufficient memory for the Java Runtime Environment" | out of memory |
| "Could not reserve enough space for" or "Invalid maximum heap size" in the output | the heap asked for is too large |
| killed by signal 9 | the system stopped it, most often for memory |
| a Java report | Java crashed; in the graphics driver when the module in the brackets under "Problematic frame:" is one (`nvoglv`, `atio6axx`, `libnvidia` and others) |
| a mod named in the crash report | that mod |
| anything else | a crash, with a hint at mods when `mods/` holds a jar |

How a crash report names a mod, read in the sources on 2026-12-27:

- **Forge** (`CrashReportAnalyser.java`, the same in 1.20.1 and 26.4) writes a line into every report: `Suspected Mods: NONE`, or `Suspected Mod: ` for one and `Suspected Mods: ` for more, with nothing after it. Each mod has a line under it, `<tab>Name (id), Version: 1.0`, and its issue tracker and the place in its code two tabs deep.
- **NeoForge** has no such line: that class isn't in its 1.20.2 and 26.4 branches. A mod that fails to load gets a section of its own, titled `-- Mod loading issue for: <id> --` (26.4) or `-- MOD <id> --` (1.20.2). A mod that crashes the running game is named only by its classes in the stack trace, so the reason is the plain one with the hint at mods.

## Reaching the title screen

Nothing in the game's log names the title screen, so a launch counts as good when all of this holds:

- this start's `logs/latest.log` has `Setting user: <name>` and at least one line with `Created: ` and `minecraft:textures/atlas/` (1.14.4 names it otherwise: `Created: 512x512 textures-atlas`);
- there is no new file in `crash-reports/` (the folder doesn't exist before the first crash) and no `hs_err_pid*.log`;
- the game was still running when it was asked to stop.

The lines seen on 2026-12-22, in this order, each after `[<time>] [Render thread/INFO]: `:

| 1.16.5, Linux | 26.4.1, Linux and Windows |
|---|---|
| `Setting user: Steve` | `Setting user: Steve` |
| `Backend library: LWJGL version 3.2.2 build 10` | `Backend library: LWJGL version 3.4.3+4` |
| | `Using graphics backend Vulkan, ...` (Windows) or `OpenGL, ...` (WSLg), then `Created window using SDL video driver: windows` or `x11` |
| `Reloading ResourceManager: Default` | `Reloading ResourceManager: vanilla, vanilla` |
| | `Sound engine started` |
| ten lines, from `Created: 1024x1024x4 minecraft:textures/atlas/blocks.png-atlas` to `Created: 256x128x0 minecraft:textures/atlas/mob_effects.png-atlas` | twelve lines, from `Created: 512x256x0 minecraft:textures/atlas/particles.png-atlas` to `Created: 512x512x0 minecraft:textures/atlas/shulker_boxes.png-atlas` |

- With a mod loader the same lines come, after the loader's own list of mods ([mod-loaders.md](mod-loaders.md)).
- Without a sound device both print `Error starting SoundSystem. Turning off sounds & music` (an ERROR line) and go on.
- An offline profile's token makes both log failed sign-ins (`Status: 401`, `Could not authorize you against Realms server`). They mean nothing.
- Under WSLg, 26.4.1 finds only a CPU Vulkan device, skips it and uses OpenGL 4.2. WSLg's compositor crashed once while the game played sound, and the game lost its display (exit code 1); `PULSE_SERVER=unix:/nonexistent` in front of the command starts the game without sound.

## Offline development profile

Name: what the developer types. UUID: Java's `UUID.nameUUIDFromBytes("OfflinePlayer:" + name)`: MD5 of the UTF-8 bytes, then `b[6] = b[6] & 0x0f | 0x30` and `b[8] = b[8] & 0x3f | 0x80` (version 3, IETF variant), no namespace, so not the `uuid` crate's `new_v3`. Test vectors: `Steve` gives `5627dd98-e6be-3c21-b8a8-e92344183641`, `Alex` gives `36532b5e-c442-3dbb-a24c-c7e55d0f979a`. Fills `auth_player_name`, `auth_uuid` (no dashes), `auth_access_token` `0`, `auth_session` `-`, `user_type` `offline`, `user_properties` `{}`. Prism's demo launch uses the same name, UUID, token and session, plus `--demo`; Prism's offline account sends `token:0:<uuid>` as the session instead. Neither matters in singleplayer. When it is allowed: [decisions.md](decisions.md) and [sign-in.md](sign-in.md).

## Quick Play

- 23w14a (1.20) on: set `is_quick_play_singleplayer` and fill `quickPlaySingleplayer` with the world's folder name, or set `is_quick_play_multiplayer` with `host:port`. Realms takes a Realm id. From 25w19a (1.21.6) the world name may be empty (last played world). Detect support from the merged `arguments.game` containing the feature, as Prism does.
- In a game folder without an `options.txt`, 1.21.1 didn't join in five minutes. With `onboardAccessibility:false` in that file it tried at once: the log says `Connecting to localhost, 25999` (both seen 2026-12-29 on Linux, against a port nothing listened on). So its accessibility welcome page seems to hold the join until the player leaves it (inferred: nobody looked at the screen).
- `has_quick_plays_support` turns on `--quickPlayPath`, a file relative to the game folder where the game writes a JSON log of what it joined. Leave it off.
- 13w16a to 23w13a: append `--server <host> --port <port>` to the game arguments (Prism does). 1.19.4's file lists neither argument and has no such feature, so the feature's absence is what decides. No singleplayer equivalent. Older versions: unverified, offer nothing.

## Test set

| Version | Exercises |
|---|---|
| `b1.7.3` | `old_beta`, launchwrapper, positional args, `pre-1.6` resources copy |
| `1.5.2` | `osx` version-regex rules, classifier-only natives, duplicate library |
| `1.6.4` | no `javaVersion`, no `logging`, `legacy` virtual assets, `--session` |
| `1.7.10` | `client-1.7.xml`, `${user_properties}`, `natives-windows-${arch}`, Linux-disallow rule |
| `1.12.2` | last legacy release, macOS-only LWJGL 2.9.2 entries, `--versionType` |
| `1.16.5` | `arguments` with Windows `^10\.` rule, duplicate plain-and-natives LWJGL, `jre-legacy` |
| `1.17.1`, `1.18.2` | alpha and beta runtimes: x64 fallback on ARM |
| `1.20.1` | split natives, `--clientId`/`--xuid`, Quick Play features, gamma |
| `1.21.1` | delta, last era with `--userType` (to 1.21.8) |
| `26.4.1` | epsilon, `default-user-jvm`, `versionRange`, natives subfolders |
| `1.14 Pre-Release 1` | an id with spaces |

## Traps

- Hashes: verify sha1 and size of every file; compare against the merged JSON, since Mojang republishes. A cheap launch-time check is existence plus size; full hashing on install and repair (index `36` alone is 5,404 files).
- Duplicate libraries and shared asset hashes: dedupe by path and by hash, or parallel downloads race on one file. Write to a temp name, then rename.
- Natives: old style extracts, new style does not; a missing extract gives `UnsatisfiedLinkError: no lwjgl in java.library.path`.
- Windows: the command line limit is 32,767 characters. 26.4.1's 75 Windows classpath entries are about 5,000 characters plus 75 data-folder prefixes, and Forge 1.20.1's whole command is 12,640 when the data folder's path has 53. Past 30,000 core puts Java's own arguments in `java-arguments.txt`, in the natives folder, and passes `@<file>`. The game's arguments stay on the command line, so the access token is never in a file. Java 8 doesn't read such a file, and Java reads it in the system's code page, so for Java 8 or a path with letters outside ASCII a launch past 32,000 is refused in plain words. Keep the data folder path short.
- Old JSONs lack fields; treat every field but `id`, `mainClass` and `libraries` as optional.
- `old_alpha`/`old_beta` and snapshots are versions like any other; `${version_type}` passes the type through.
- Never substitute before splitting; never join args with spaces.

## Sources

- https://piston-meta.mojang.com/mc/game/version_manifest_v2.json, every version JSON it links and every asset index (fetched 2026-12-21, sha1-verified); the three log4j XML files.
- Minecraft Wiki: https://minecraft.wiki/w/Client.json, https://minecraft.wiki/w/Java_Edition_client_command_line_arguments, https://minecraft.wiki/w/Quick_Play, https://minecraft.wiki/w/Version_manifest.json, https://minecraft.wiki/w/.minecraft, https://minecraft.wiki/w/Crash, https://minecraft.wiki/w/Minecraft_Wiki:Projects/wiki.vg_merge/Game_files
- Prism Launcher source, commit of 2026-12-20: `launcher/minecraft/MinecraftInstance.cpp`, `LaunchProfile.cpp`, `Library.cpp`, `Rule.cpp`, `AssetsUtils.cpp`, `launcher/minecraft/launch/ExtractNatives.cpp`, `launcher/minecraft/auth/MinecraftAccount.cpp`, `launcher/LoggedProcess.cpp`, `launcher/logs/LogParser.cpp`, `launcher/RuntimeContext.h`. Prism meta generator (Ms-PL, read only): `meta/run/generate_mojang.py`, `meta/common/mojang-library-patches.json`.
- minecraft-launcher-lib `_helper.py` (`inherit_json`), read only.

---
summary: How to install and launch Forge from 1.7.10 to 1.12.2, where installers carry the old install and versionInfo format (or spec 0 with no processors, for late 1.12.2 builds) and the game starts through launchwrapper on Java 8. Covers the format, library sourcing, the launch arguments, the local server layout and the traps. What core does with it since brief 22 is here too. Read when a 1.7.10 or 1.12.2 launch fails, or before the older servers' brief.
updated: 2026-12-29
---

# Legacy Forge installers (1.7.10 to 1.12.2)

Checked on 2026-12-21 against real installers (Forge 1.7.10-10.13.4.1614-1.7.10, 1.8.9-11.15.1.2318-1.8.9, 1.10.2-12.18.3.2511, 1.11.2-13.20.1.2588, 1.12.2-14.23.5.2838 and 2847 in the old format; 1.12.2-14.23.5.2851, 2854 and 2859 in spec 0), the `1.x` branch of the Forge installer source and live URL probes. Core installs it since 2026-12-29, tested against recorded installers and local servers; **no real one was installed or started yet**. Range and the reasons for it: [mod-loaders.md](mod-loaders.md). The modern installer and the shared steps: [mod-loaders-forge.md](mod-loaders-forge.md).

## Which builds use which format

Tell the format apart by keys, never by version number ([mod-loaders-forge.md](mod-loaders-forge.md) has the table):

- `install` and `versionInfo` at the top of `install_profile.json`: the old format. Every Forge build for 1.7.10 to 1.12.1 checked, and 1.12.2 up to build 2847.
- `spec: 0` with a sibling `version.json`: 1.12.2 from build 2851. Builds 2848 to 2850 do not exist in the Forge maven metadata, so the cut is clean.
- Version strings carry an optional branch suffix (`1.7.10-10.13.4.1614-1.7.10`, `1.8.9-11.15.1.2318-1.8.9`, but `1.10.2-12.18.3.2511`). Build every URL from the exact string in `maven-metadata.xml`.

## The old install_profile.json

Trimmed from 1.12.2-14.23.5.2847:

```json
{
  "install": {
    "target": "1.12.2-forge1.12.2-14.23.5.2847",
    "path": "net.minecraftforge:forge:1.12.2-14.23.5.2847",
    "filePath": "forge-1.12.2-14.23.5.2847-universal.jar",
    "minecraft": "1.12.2", "modList": "none"
  },
  "versionInfo": {
    "id": "1.12.2-forge1.12.2-14.23.5.2847",
    "inheritsFrom": "1.12.2", "jar": "1.12.2",
    "mainClass": "net.minecraft.launchwrapper.Launch",
    "minecraftArguments": "--username ${auth_player_name} ... --tweakClass net.minecraftforge.fml.common.launcher.FMLTweaker --versionType Forge",
    "libraries": [
      { "name": "net.minecraftforge:forge:1.12.2-14.23.5.2847", "url": "https://maven.minecraftforge.net/" },
      { "name": "net.minecraft:launchwrapper:1.12", "serverreq": true },
      { "name": "org.jline:jline:3.5.1", "url": "https://maven.minecraftforge.net/",
        "checksums": ["..."], "serverreq": true, "clientreq": false }
    ]
  },
  "optionals": []
}
```

- `versionInfo` is the loader profile: a version JSON in the pre-1.13 form, with `inheritsFrom` and `jar` naming the vanilla version, so the vanilla client jar is used as is.
- `optionals` was empty in every build checked and `modList` was `none`. Treat a non-empty `optionals` as unsupported and say so, rather than guess.
- No `processors`, no `data`: nothing is patched at install time. FML patches classes at runtime.

## Client install steps

1. Install the vanilla version first: version JSON, client jar, libraries, assets and the `jre-legacy` Java runtime ([launching.md](launching.md), [java-runtime.md](java-runtime.md)).
2. The Forge jar. The first library names `net.minecraftforge:forge:<v>`, but the plain-named file is 404 on the maven (checked for 1.7.10-10.13.4.1614-1.7.10 and 1.12.2-14.23.5.2847). Take it from the installer (the zip entry named by `install.filePath`) or download `forge-<v>-universal.jar` from the maven (200 for both), and store it under the plain name at the maven path of `install.path`, inside the shared `libraries/` folder. This is what the old installer does (`VersionInfo.getLibraryPath`).
3. Every other library in `versionInfo.libraries`: the maven path of `name` under `url` when present, else under `https://libraries.minecraft.net/`. All URLs probed answered 200 on 2026-12-21, including launchwrapper 1.12, asm-all 5.0.3, lzma 0.0.1, guava 17.0, jopt-simple 4.5 and 5.0.3, vecmath 1.5.2, trove4j 3.0.3, jna 4.4.0 and the two scala-continuations jars.
4. Take every library, whatever its `clientreq`. The old installer fetched only `clientreq: true` entries and left the rest to the vanilla launcher, which (as far as we know; not checked) ignores `clientreq` and puts every listed library on the classpath. Prism's profile for 1.12.2 build 2859 keeps jline on the classpath too.
5. Hashes. `checksums` is a list of SHA-1 values (two for most scala jars); a file is valid when its SHA-1 matches any entry. Some entries have no `checksums`: the installer accepted them after download, and so must we, with a size check if the server sends a length. Never ask for `.pack.xz` variants: the Forge maven no longer has them (checked for scala-library).
6. Store `versionInfo` with the installation as the loader profile and merge it onto vanilla at launch ([mod-loaders.md](mod-loaders.md)).

Spec 0 builds for 1.12.2 (2851 and newer) follow the modern steps with zero processors: `install_profile.json` has empty `data` and `processors` and two libraries (an `mcp_config` zip and Forge); `version.json` lists Forge with `url: ""` and a SHA-1, so the jar is copied from the installer's `maven/` folder. Core fetches the `mcp_config` zip (421 kB) too, though nothing reads it. Forge's own installer doesn't: without processors it leaves out the libraries of `install_profile.json` (`PostProcessors.getLibraries` in 2859's jar, read on 2026-12-29).

## What core does

`loader/forge/legacy.rs` reads the old format, and `installer.rs` sends a list there by its keys. Late 1.12.2 builds go the way of 1.13 to 1.16.5 (`spec0.rs`). The rest is shared: the version lists, the installer kept in `libraries/`, one install of a version at a time.

- **The profile** is `versionInfo` under its own `id`, such as `versions/1.12.2-forge1.12.2-14.23.5.2847/`. One entry differs from the installer's: Forge's own library gets a `downloads` with an empty `url`, which means that the installer brings it, so nothing asks the server for the plain name (trap 1).
- **Forge's jar** comes out of the installer, or else from `-universal.jar` on the maven. No list has its checksum. One of another size than the installer's is replaced.
- **The other libraries** arrive without a checksum in the download engine, which takes one a file, and are compared with their `checksums` afterwards. One that matches none is deleted and the install fails as damaged. At every start those with `checksums` are read and compared again, about 28 MB, and a damaged one is downloaded again.
- **No marker and no log**, because no program runs.

## Launch

- Main class `net.minecraft.launchwrapper.Launch`, with the legacy `minecraftArguments` string from the Forge profile. It replaces the vanilla string whole; it is not appended to it.
- The tweaker is in that string: `cpw.mods.fml.common.launcher.FMLTweaker` on 1.7.10, `net.minecraftforge.fml.common.launcher.FMLTweaker` on 1.8.9 to 1.12.2 (checked on 1.8.9, 1.10.2, 1.11.2 and 1.12.2). Prism's own profiles move it to a `+tweakers` list; with the installer's string we pass it as written.
- 1.7.10 asks for `--userProperties ${user_properties}`. Pass `{}`, an empty JSON object: Prism always does (`AuthSession::serializeUserProperties` has its property loop commented out).
- Java 8 only. Mojang's version JSONs name `jre-legacy` (major 8) for every version checked from 1.7.10 to 1.16.5. Launchwrapper 1.12 casts the system class loader to `URLClassLoader`, which fails on Java 9 and newer; this is widely reported, not tested here. Do not let an installation override the Java runtime upward for these versions without a warning.
- Library clashes with vanilla are expected: Forge 1.7.10 brings guava 17.0 and commons-lang3 3.3.2 where vanilla 1.7.10 has 15.0 and 3.1. The child-first merge rule and Prism's keep-higher rule give the same result for every pair checked.
- `jre-legacy` has no ARM64 build: Apple silicon and ARM64 Windows run these versions on the x64 runtime under emulation, and ARM64 Linux has no Mojang runtime at all ([java-runtime.md](java-runtime.md)). Their LWJGL 2 natives are x86 and x64 builds as well (widely known, not checked file by file).

## Server

Old format (1.7.10 to 1.12.2 build 2847), from `ServerInstall.java` and the universal jar's manifest:

1. Server folder R. Download the vanilla server jar from the version JSON's `downloads.server` (present for 1.7.10, checked) to `R/minecraft_server.<mc>.jar`, exactly that name.
2. Every library with `serverreq: true` into the `libraries/` folder in R, at its maven path. For 1.12.2 that includes jline and jna, which the client side marks `clientreq: false`.
3. Extract the universal jar into R under its `filePath` name: `R/forge-<v>-universal.jar`.
4. Start it with `java -jar forge-<v>-universal.jar nogui`, working folder R. The manifest's `Main-Class` is `cpw.mods.fml.relauncher.ServerLaunchWrapper` (1.7.10) or `net.minecraftforge.fml.relauncher.ServerLaunchWrapper` (1.12.2; 1.8.9 to 1.11.2 not checked), and its `Class-Path` lists each library by relative path plus `minecraft_server.<mc>.jar`.

What core does (`server/forge_legacy.rs`, since 2026-12-30): steps 1 to 3 as above, the libraries through `loader/forge/legacy.rs` with their checksum lists, after all but the `serverreq` ones are dropped from the version file. Step 4 gets the memory and the Log4Shell flag before `-jar`. There is no marker: every start checks each file again and puts back what is missing, and a failed setup deletes only what it wrote. The universal jar's name (`filePath`) must be a plain `.jar` file name. Tested with made-up installers and a script in Java's place; no real server was set up or started.

The `Class-Path` is fixed at build time: a library at another version or path, or a renamed vanilla jar, fails at boot with a missing class. Spec 0 servers (1.12.2 from 2851) put `forge-<v>.jar` in R with the same `ServerLaunchWrapper` main class ([mod-loaders-forge.md](mod-loaders-forge.md)).

## Older than 1.7.10

Out of range. Forge 1.3.2 to 1.5.2 load extra FML libraries at launch that no installer lists (Prism keeps a hard-coded list per game version and a download location for them), and 1.6.x is a different launchwrapper era with no packs a casual player asks for. The full reasoning: [mod-loaders.md](mod-loaders.md).

## Traps

1. The plain-named Forge jar is 404 on the maven for old-format builds; the `-universal` file or the installer's copy is the only source, stored under the plain name.
2. 1.12.2 alone holds two formats. Dispatch on keys.
3. Launching with Java 9 or newer fails inside launchwrapper; the error does not mention Java.
4. `minecraftArguments` replaces the vanilla string. Merging it as a list duplicates `--username` and friends.
5. The old format lists `scala-continuations-*:1.0.2`; Prism's profile uses `1.0.2_mc`, and so does the installer of 1.12.2 build 2859. Both download (200); which one FML expects at runtime is not tested. Follow the installer.
6. The server's `Class-Path` names exact files. Library sourcing for a server must use the same versions as the installer, never the merged client list.
7. `checksums` may hold two values; checking only the first rejects good files.

## Sources

- Forge installers listed above, from `maven.minecraftforge.net`, read with `unzip` and never run; Forge `maven-metadata.xml` and `promotions_slim.json`.
- Forge installer source, branch `1.x` (commit 1e9c66d, 2022-11-21): `ClientInstall.java`, `ServerInstall.java`, `VersionInfo.java`, `LibraryInfo.java`, `DownloadUtils.java`.
- Mojang version JSON for 1.7.10 (`downloads.server`, `javaVersion`, library versions).
- Prism Launcher source (commit 4ecd732, 2026-12-20): `launcher/minecraft/MinecraftInstance.cpp`, `launcher/minecraft/update/LegacyFMLLibrariesTask.cpp`; Prism's meta profile for Forge 14.23.5.2859.

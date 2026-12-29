---
summary: How the launcher installs Fabric, Quilt, Forge and NeoForge for clients and local servers, which versions to support and why, and how a loader profile merges onto the vanilla version. Fabric and Quilt are covered in full here; modern Forge/NeoForge and legacy Forge have their own linked pages. What core does with Fabric and Quilt since brief 16 is here too. Read before any brief that adds a loader, lists loader versions, launches a modded installation or sets up a modded server.
updated: 2026-12-29
---

# Mod loaders

Four loaders: Fabric, Quilt, Forge, NeoForge. Each has one install path that serves both the client and a local server.

- Fabric and Quilt: read their official meta servers, which return ready launcher profiles.
- Forge and NeoForge: download the installer jar from the official maven, read its JSON and run its processors ourselves with a Mojang Java runtime. The installer's own main class is never run. Details: [mod-loaders-forge.md](mod-loaders-forge.md) (1.13 and newer, all NeoForge) and [mod-loaders-forge-legacy.md](mod-loaders-forge-legacy.md) (1.12.2 and older).
- No metadata server of our own and no use of Prism's meta server ([decisions.md](decisions.md)).
- Java: the runtime named by the vanilla version's `javaVersion.component` ([java-runtime.md](java-runtime.md)): 1.16.5 and older `jre-legacy` (8), 1.17.1 `java-runtime-alpha` (16), 1.20.1 `java-runtime-gamma` (17), 1.20.5 and 1.21.1 `java-runtime-delta` (21), 26.4.1 `java-runtime-epsilon` (25). The same runtime runs Forge processors; every processor main class checked is Java 8 bytecode (class file version 52).
- Owner call: every Forge `install_profile.json` carries `_comment_`: "Please do not automate the download and installation of Forge. Our efforts are supported by ads from the download page. If you MUST automate this, please consider supporting the project through" Patreon. Prism, MultiMC and the CurseForge app automate it anyway. Suggest a "support Forge" link in the loader picker.

## Supported range (recommendation)

| Loader | Range | Why |
|---|---|---|
| Fabric | every game version its meta lists (1.14 and newer) | meta gives a finished profile; nothing per version |
| Quilt | every game version its meta lists | same |
| NeoForge | everything: `net.neoforged:forge` 1.20.1-47.1.x, `net.neoforged:neoforge` 20.2 to 26.x | one installer shape (spec 1) for all of it |
| Forge | 1.7.10 to the newest | 1.12.2 holds many popular old packs (RLCraft era); 1.7.10 is the oldest Forge with long-lived packs; 1.13+ share one processor engine |
| Forge 1.6.4 and older | no | 1.3.2 to 1.5.2 need extra FML libraries fetched by the launcher at launch (Prism keeps a hard-coded list per game version); 1.6.x is a different launchwrapper era with no packs a casual player asks for |

Build order, each step reusing the previous: (1) spec 1 installers (Forge 1.17+, all NeoForge), which cover current packs; (2) spec 0 (Forge 1.13 to 1.16.5 and 1.12.2 builds 2851+); (3) the legacy format (1.7.10 to 1.12.2 build 2847, which packs still pin). Step 3 is small once vanilla 1.7.10 launches ([launching.md](launching.md) covers LWJGL 2 natives and legacy assets): the Forge part is one more JSON shape and a tweak class.

Platform limit: `jre-legacy` (Java 8, needed by Forge 1.16.5 and older) has no arm64 build, so those run on Apple silicon and Windows arm64 only through the x64 runtime fallback, and never on Linux arm64 ([java-runtime.md](java-runtime.md)). Not tested with Forge.

## Fabric

Base `https://meta.fabricmc.net/v2`. All endpoints are plain GETs, no key.

| Path | Returns |
|---|---|
| `/versions/game` | `[{version, stable}]`, newest first (548 entries, newest `26.4.1`) |
| `/versions/loader` | `[{separator, build, maven, version, stable}]` (newest stable `0.20.1`) |
| `/versions/loader/{game}` | `[{loader, intermediary, launcherMeta}]` newest first. For a game version with no loader (1.12.2), Fabric answers HTTP 400 with the body `[]` and Quilt HTTP 404 (`{"code":"not_found",...}`); both mean "no loader for this version" (checked 2026-12-28). `stable` is `true` for one entry only, the newest finished version (`0.20.1`); the 254 others say `false`, finished or not. So the flag picks the default, and a `-` in the version tells a beta |
| `/versions/loader/{game}/{loader}/profile/json` | client launcher profile |
| `/versions/loader/{game}/{loader}/server/json` | server profile (`mainClass` `...knot.KnotServer`) |
| `/versions/loader/{game}/{loader}/{installer}/server/jar` | executable server launcher jar |
| `/versions/installer` | installer versions; pick `stable: true` (`1.1.2`; 2.0.x are unstable) |

Client profile (trimmed):

```json
{"id": "fabric-loader-0.20.1-1.20.1", "inheritsFrom": "1.20.1",
 "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
 "arguments": {"game": [], "jvm": ["-XX:+UnlockDiagnosticVMOptions",
   "-XX:-UseBASE64Intrinsics", "-DFabricMcEmu= net.minecraft.client.main.Main "]},
 "libraries": [{"name": "net.fabricmc:intermediary:1.20.1", "url": "https://maven.fabricmc.net/"},
   {"name": "net.fabricmc:fabric-loader:0.20.1", "url": "https://maven.fabricmc.net/"}]}
```

Libraries are maven coordinates plus a repository `url`; the path follows maven layout. Most entries carry `sha1`, `sha256`, `sha512`, `size`; `intermediary` and `fabric-loader` carry none, so check those against the repository's `.sha1` file (`<url>.sha1` answers 200 for both). The set is asm (5 jars), `sponge-mixin`, `intermediary` and `fabric-loader`. For 26.x the meta reports intermediary `0.0.0` and the profile has no intermediary library, because 26.x game jars ship unobfuscated.

## Quilt

Base `https://meta.quiltmc.org/v3`, same paths as Fabric for `/versions/game`, `/versions/loader`, `/versions/loader/{game}`, `/profile/json` and `/server/json`. Differences:

- No `/server/jar` (404).
- `/versions/loader/{game}` is not sorted (for 1.20.1 it starts `0.20.0-beta.9, 0.20.0-beta.7, 0.20.0-beta.8`) and has no `stable` flag. Sort by semver; treat pre-release suffixes (`-beta.N`) as unstable. `/versions/loader` (all versions) is newest first.
- The `/versions/loader/{game}` entries carry `hashes` (sha1/sha256/sha512) and `file_size` for the loader jar only. Profile libraries carry no hash at all (each is only `{name, url}`): fetch `<url>.sha1` for every one (both the Fabric and the Quilt maven serve them; checked 2026-12-21).
- A listed version can have no profile: `0.30.2` is on 26.4.1's list, and its `/profile/json` there answers 404 (2026-12-28), while `0.30.1` has one. It is the newest, so it is also the default until Quilt's server has it. An unknown version answers 404 too; Fabric answers 400.
- Profile libraries add `org.quiltmc:hashed:<game>`, `quilt-json5`, `quilt-config` and Fabric's `intermediary`; repositories are both the Fabric and the Quilt maven.
- The server JSON adds `launcherMainClass: org.quiltmc.loader.impl.launch.server.QuiltServerLauncher` next to `mainClass` (KnotServer).

## What core does with the two

`loader/fabric_like.rs` is both; the differences are the server, `v2` or `v3`, and the prefix of the profile's id.

- **Lists** are kept at `meta/fabric-loader/<game>.json` and `meta/quilt-loader/<game>.json`, and used from there when the server can't be reached. They are big, about 600 KB from Fabric and 900 KB from Quilt, and neither server answered 304. So the app asks only when a player opens the loader picker or has picked a loader.
- **The profile** is stored at `versions/<id>/<id>.json` with a `sha1` that core adds to each library the server gave no hash for, from the repository's `.sha1` file. After that an installation starts with no network. A library without a checksum stops the install, and so does a profile whose `inheritsFrom` is another version of the game.
- **The client jar** stays the game's own, at `versions/<game>/<game>.jar`, for every loader and version of one. `${version_name}` is the profile's id.
- **At each start** `loader::install` runs before the version is read: it checks what is there by size, and fetches what is missing.

Seen on Linux on 2026-12-28, with `--offline`: Fabric 0.20.1 on 1.21.1 lists `- fabricloader 0.20.1` in the game's log, Quilt 0.30.2 on 1.20.1 has a table with `quilt_loader` in it, and both reach the title screen.

## Merging a loader profile onto vanilla

The base rule lives in [launching.md](launching.md) (`inheritsFrom`): child libraries first, then parent libraries whose group, artifact and classifier are not already present; `arguments` lists parent first, then child; every other key takes the child's value. What loaders add:

1. `mainClass`: the loader's (KnotClient, BootstrapLauncher, launchwrapper `Launch`).
2. `minecraftArguments` (pre-1.13 string form, legacy Forge): the child string replaces the parent's whole string, which is why legacy Forge repeats every vanilla argument plus `--tweakClass`.
3. Libraries: the child wins a group/artifact/classifier clash. Prism instead keeps the higher version (`launcher/minecraft/LaunchProfile.cpp`, `applyLibrary`). The two rules disagree on real data: Forge 26.4.1 pins `guava:33.6.0-jre` while vanilla 26.4.1 ships `33.8.0-jre`. In the other profiles compared the loader pins the newer jar (NeoForge 26.3 `jspecify` 1.0.1 over 1.0.0; Forge 1.12.2 and 1.16.5 log4j 2.15.0 over 2.8.1) and both rules agree. Keep the child rule (what the official installer plus launcher produce), put Forge 26.4.1 in the launch test set, and never keep both jars on one classpath.
4. `jar` (legacy Forge `"jar": "1.12.2"`): take the client jar from that version.
5. Substitute `${library_directory}`, `${classpath_separator}` and `${version_name}`, which only loader profiles use.

The installation records the loader and its version as a component; the loader profile itself is stored once in the data folder at `versions/<profile id>/<profile id>.json` (the official layout), shared by every installation that uses it, and merged at launch. (Corrected 2026-12-21: this line said to store the profile with the installation.)

## Server side: Fabric and Quilt

Fabric:

1. Download `/versions/loader/{game}/{loader}/{installer}/server/jar` into the server dir as `fabric-server-launch.jar`. It contains `install.properties` (`fabric-loader-version`, `game-version`); manifest Main-Class `net.fabricmc.installer.ServerLauncher`.
2. On first start it installs into a `.fabric` folder, `server` inside it: the vanilla server as `<game>-server.jar` and the loader libraries, then launches. Loader 0.12 or newer is required.
3. To keep downloads in Rust, pre-place the vanilla server jar (sha1 from Mojang's version JSON) at `.fabric/server/<game>-server.jar` in the server folder, or pass `-Dfabric.installer.server.gameJar=<path>`.
4. Start with cwd = server dir: `<java> -Xmx<N> -jar fabric-server-launch.jar nogui`.

Quilt has no ready jar. Its installer (`install server <game> [loader] --download-server`) does the following, and we can do the same without Java:

1. Fetch `/versions/loader/{game}/{loader}/server/json`.
2. Download each library into `libraries/` in maven layout.
3. Write `quilt-server-launch.jar`: a zip holding only `META-INF/MANIFEST.MF` with `Main-Class` = `launcherMainClass` and `Class-Path` = space-separated library paths relative to the jar.
4. Download the vanilla server to `server.jar` next to it.
5. Start: `<java> -jar quilt-server-launch.jar nogui`.

What core does (`crates/core/src/server/loaders.rs`), when a server is made and again before each start, with no network when all is right:

- **Fabric:** the newest stable installer comes from `/v2/versions/installer`, kept at `meta/fabric-installers.json`. Nobody publishes a hash of the server jar, so it is checked by the sums inside the zip and by its `install.properties`, which must name this game and this loader. A wrong one is downloaded again. The loader's own libraries are fetched by Fabric's jar at the first start, not by us.
- **Quilt:** the server JSON, with a `sha1` added to each library from its repository's `.sha1`, is kept at `meta/quilt-loader/server-<game>-<loader>.json`. The launch jar's manifest wraps at 72 bytes a line, as Java wants it.
- A loader version older than 0.12 is refused for Fabric. `support(kind, Side::Server, game)` decides which loaders the form offers. `--initSettings` runs the game's own jar, so no mod loads before the player has accepted the EULA.

## How Prism does Forge, and why we do not

- Prism's meta publishes one converted component per Forge/NeoForge build: `mainClass` `io.github.zekerzhayard.forgewrapper.installer.Main`; `libraries` = Prism's ForgeWrapper fork (`io.github.zekerzhayard:ForgeWrapper:prism-2026-08-01`) plus the loader runtime jars; `mavenFiles` = the installer jar (`...:installer`) and every processor library, downloaded but kept off the classpath.
- At every launch ForgeWrapper finds the installer jar, reads its `version.json` for JVM args and the real main class, runs the installer's own processor code in-process when outputs are missing, adds the module path from inside the running JVM, then calls the real main class.
- Legacy Forge (1.12.2) in Prism's meta is a plain launchwrapper component (`+tweakers: [FMLTweaker]`), without ForgeWrapper.

We do not copy this because: it needs a converted metadata feed, which we ruled out; it injects the module path after JVM start through JDK internals, so launches depend on ForgeWrapper keeping up with each Java release; it runs install code on every launch; and it only covers the client. Running processors once at install time is the same code a server install needs anyway.

## Traps

- Fabric's JVM arg `-DFabricMcEmu= net.minecraft.client.main.Main ` contains spaces. Pass it as one argv element; never build a shell string or split on spaces.
- An empty Fabric/Quilt loader list means "loader not available for this game version", not an error. It doesn't arrive as `200 []`: Fabric sends HTTP 400 with `[]`, Quilt HTTP 404. Map both to an empty list before any generic HTTP error handling.
- 26.x is unobfuscated: no intermediary for Fabric, no mapping processors for Forge 26.x. Never hard-code mapping steps.
- Version strings differ per loader: Forge `1.7.10-10.13.4.1614-1.7.10` has a branch suffix; NeoForge 26.x has four parts (`26.3.0.119`); NeoForge for 1.20.1 is `net.neoforged:forge:1.20.1-47.1.106`. A list needs the game version from the number, because it gives nothing else ([mod-loaders-forge.md](mod-loaders-forge.md)); an install checks it against the profile (`inheritsFrom` and `minecraft`) and stops when they differ.
- Forge 26.x JVM args include `-XX:+UseCompactObjectHeaders`, which older runtimes reject at JVM start. Always launch with the vanilla version's runtime component.
- Duplicate libraries across parent and child: dedupe (merge rule 3), or the classpath order silently decides which version loads.

## Sources

- Fabric meta, fetched 2026-12-21 and again 2026-12-28: https://meta.fabricmc.net/v2/versions/game, `/v2/versions/loader/1.20.1`, `/v2/versions/loader/26.4.1/0.20.1/profile/json`, `/server/json`, `/server/jar`
- Quilt meta, fetched 2026-12-21 and again 2026-12-28: https://meta.quiltmc.org/v3/versions, `/v3/versions/loader/1.20.1`, `/profile/json`, `/server/json`
- Fabric installer source (ServerLauncher.java): https://github.com/FabricMC/fabric-installer
- Quilt installer source (InstallServer.java): https://github.com/QuiltMC/quilt-installer; server guide: https://quiltmc.org/en/install/server/
- Mojang version manifest and Java runtime list: https://piston-meta.mojang.com/mc/game/version_manifest_v2.json, https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json
- Forge and NeoForge installer jars, see [mod-loaders-forge.md](mod-loaders-forge.md)
- Prism Launcher at commit 4ecd732 (2026-12-20): https://github.com/PrismLauncher/PrismLauncher/blob/4ecd732a012a914871bb7ef59c49fdb2f705ddb4/launcher/minecraft/LaunchProfile.cpp
- Prism meta components: https://meta.prismlauncher.org/v1/net.minecraftforge/47.4.32.json, `/14.23.5.2859.json`, https://meta.prismlauncher.org/v1/net.neoforged/26.3.0.119.json
- ForgeWrapper: https://github.com/ZekerZhayard/ForgeWrapper (README and installer/Main.java)

---
summary: Exact steps to install Forge 1.13 and newer and every NeoForge build by reading the installer jar and running its processors with a Mojang Java runtime, for an installation and for a local server. Covers version lists, the three installer shapes, install_profile.json fields, data entry forms and placeholders, processor sides and outputs, where libraries come from, when to re-run, launch-time needs and the server run scripts. Read before building the Forge or NeoForge installer, or when a Forge launch fails on missing patched jars.
updated: 2026-12-30
---

# Forge and NeoForge installers (1.13 and newer)

Checked on 2026-12-21 against real installers (Forge 26.4.1-68.0.1, 1.20.1-47.4.32, 1.18.2-40.3.0, 1.17.1-37.1.1, 1.16.5-36.2.34, 1.13.2-25.0.223; NeoForge 26.3.0.119, 21.1.268, 1.20.1-47.1.106) and the installer sources (Forge `Installer` branch 2.0, NeoForge `LegacyInstaller`). On 2026-12-29 core installed four of them on Linux for the client side: Forge 26.4.1-68.0.1 and 1.20.1-47.4.32, NeoForge 26.3.0.119 and 1.20.1-47.1.106; what differed from this page is corrected in it. Forge 1.20.1-47.4.32 was also played to the title screen on Linux that day; the other three were not started. The same day it installed Forge 1.16.5-36.2.34 and 1.14.4-28.2.26 on Linux and played both to the title screen; 1.13.2 was read and not installed. Core sets up servers for spec 1 and spec 0 since 2026-12-30, tested with a script in Java's place: no real server was set up or started. Overview and range: [mod-loaders.md](mod-loaders.md). Legacy format: [mod-loaders-forge-legacy.md](mod-loaders-forge-legacy.md).

## Version lists

- Forge: `https://maven.minecraftforge.net/net/minecraftforge/forge/maven-metadata.xml` (5,134 versions on 2026-12-29, not sorted) and `https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json`, whose `promos` maps `"<mc>-recommended"` / `"<mc>-latest"` to a Forge version (`1.20.1-recommended: 47.4.32`, `26.4.1-latest: 68.0.2`). The maven version is `<mc>-<forge>`, and up to 1.12.2 some have a third part, a branch.
- NeoForge: `https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge` returns `{"isSnapshot": false, "versions": [...]}` (1,926 on 2026-12-29). `21.1.x` is 1.21.1, `20.4.x` is 1.20.4, `21.0.x` is 1.21; from 2026 four parts: `26.3.0.x` is 26.3, `26.1.2.x` is 26.1.2. A `-beta` suffix is unstable, and a new version of the game has only betas for a while (26.4.1 on that day). A version from before the game's release says which one after a `+`: `26.1.0.0-alpha.10+snapshot-6` is for `26.1-snapshot-6`, not for 26.1. NeoForge for 1.20.1 is the artifact `net.neoforged:forge` (`1.20.1-47.1.x`); its list also has a bare `47.1.82`, whose installer answers 404. Confirm the game version from the downloaded profile's `minecraft` field.
- Installer: `<maven>/<group as path>/<artifact>/<v>/<artifact>-<v>-installer.jar` (Forge base `https://maven.minecraftforge.net/`, NeoForge `https://maven.neoforged.net/releases/`). Both serve its SHA-1 at the same address with `.sha1` after it.

## Installer contents

`install_profile.json`, `version.json`, `data/client.lzma` and `data/server.lzma` (binary patches), from 1.17 the server files `data/run.sh`, `run.bat`, `user_jvm_args.txt`, `unix_args.txt`, `win_args.txt`, and a `maven/` tree of artifacts shipped inside. NeoForge 21.1 and 26.3 have no `maven/` tree; NeoForge 26.3 has no `server.lzma` (its server `BINPATCH` points at `/data/client.lzma`).

## Three shapes, told apart by keys

| Shape | Keys | Seen in |
|---|---|---|
| legacy | `install`, `versionInfo` | Forge 1.7.10 to 1.12.2 build 2847 |
| spec 0 | `spec: 0`, `json`, `path`, `processors`, `data` | Forge 1.12.2 build 2851+, 1.13.2, 1.14.4, 1.16.5 |
| spec 1 | `spec: 1`, `serverJarPath` | Forge 1.17.1+, every NeoForge |

Detect by keys, never by game version: 1.12.2 has two shapes. For a player's game, spec 0 and spec 1 say the same under the same names. Build 2860 for 1.12.2 is spec 0 with an empty `data` and no processors.

## install_profile.json (spec 0 and 1)

- `minecraft`: the game version. `version`: id of the produced profile (`1.20.1-forge-47.4.32`, `neoforge-26.3.0.119`). NeoForge for 1.20.1 says `1.20.1-forge-47.1.106`, and nine of its versions from 47.1.5 to 47.1.28 have the same id as a Forge version. `json`: `/version.json`, a path inside the jar.
- `path`: maven coordinate of a jar the server install extracts to the server folder: `net.minecraftforge:forge:26.4.1-68.0.1:shim`; `net.minecraftforge:forge:1.16.5-36.2.34`; `null` in Forge 1.20.1; absent in NeoForge.
- `serverJarPath`: where the vanilla server jar goes, with tokens: `{LIBRARY_DIR}/net/minecraft/server/{MINECRAFT_VERSION}/server-{MINECRAFT_VERSION}.jar` (Forge 26.x adds `-bundled`). When absent: `{ROOT}/minecraft_server.{MINECRAFT_VERSION}.jar`.
- `libraries`: what the processors need, in Mojang library format. `processors`, `data`: below. `icon`, `logo`, `welcome`, `mirrorList`, `hideExtract`: installer UI only.

## The data entries

Each key maps to `{"client": value, "server": value}`; take the side being installed. Three value forms:

- `[group:artifact:version[:classifier][@ext]]`: absolute path of that artifact in the libraries folder (`ext` defaults to `jar`), e.g. `MC_SLIM: [net.minecraft:client:1.20.1-20230612.114412:slim]`.
- `'text'`: the literal text, used for hashes: `MC_SLIM_SHA: "'de86b035d2da0f78940796bb95c39a932ed84834'"`.
- `/path`: a file inside the installer jar; extract it to a temp folder and use that path (`BINPATCH: /data/client.lzma`).

Built-ins added after `data`: `SIDE` (`client` or `server`), `MINECRAFT_JAR` (vanilla client jar, or the server jar at `serverJarPath`), `MINECRAFT_VERSION`, `ROOT` (client: the folder whose `libraries/` is the libraries folder; server: the server folder), `INSTALLER` (the installer jar), `LIBRARY_DIR`.

Token syntax (`Util.replaceTokens`): `{KEY}` is a data value, and a missing key is an error; `'text'` inside an argument is literal text; `\` escapes the next character. An argument that is `[...]` as a whole is an artifact path. The same applies to `outputs` keys and values. A value isn't read for tokens again.

A key can name a file that no processor of the side makes: `MC_UNPACKED` has a client value in every installer read, and only server processors use it.

## Processors

```json
{"sides": ["client"], "jar": "net.minecraftforge:jarsplitter:1.1.4",
 "classpath": ["net.sf.jopt-simple:jopt-simple:5.0.4", "net.minecraftforge:srgutils:0.4.3"],
 "args": ["--input", "{MINECRAFT_JAR}", "--slim", "{MC_SLIM}", "--extra", "{MC_EXTRA}",
          "--srg", "{MERGED_MAPPINGS}"],
 "outputs": {"{MC_SLIM}": "{MC_SLIM_SHA}", "{MC_EXTRA}": "{MC_EXTRA_SHA}"}}
```

- `sides` absent means both sides. `jar` and `classpath` are artifacts in the libraries folder, all listed in `libraries`.
- Tasks seen: installertools `EXTRACT_FILES` (server scripts), `BUNDLER_EXTRACT` (1.18+ servers: unpack the bundled server jar, `--libraries` then `--jar-only`), `MCP_DATA`, `DOWNLOAD_MOJMAPS` (downloads Mojang's mappings, so it needs the network), `MERGE_MAPPING`; `CREATE_PARENTS` (1.13.2: makes the folder SpecialSource writes to); jarsplitter; SpecialSource (1.13 to 1.16), vignette (1.17.1), ForgeAutoRenamingTool or NeoForge AutoRenamingTool (1.18+); binarypatcher. Forge 26.x only binpatches (26.x is unobfuscated). NeoForge 26.x has one step, installertools `PROCESS_MINECRAFT_JAR` with `--extract-libraries-to {ROOT}/libraries/ --apply-patches {BINPATCH}`, on both sides.

## Running the processors with a downloaded Java

1. Inputs: libraries folder L, game jar M, root R, side S, a temp folder T, the vanilla version's Java runtime J ([java-runtime.md](java-runtime.md)).
2. Build the data map for S as above (extract `/path` entries into T), then add the built-ins.
3. For each processor whose `sides` is absent or contains S, in file order:
   1. Resolve `outputs`: key to a path, value to a sha1. If there are outputs and every one exists with a matching sha1, skip this processor. Delete any output whose sha1 is wrong.
   2. Open `L/<jar path>` as a zip and read `Main-Class` from `META-INF/MANIFEST.MF`. Seen: `net.minecraftforge.installertools.ConsoleTool`, `net.minecraftforge.binarypatcher.ConsoleTool`, `net.minecraftforge.jarsplitter.ConsoleTool`, `net.minecraftforge.fart.Main`, `net.neoforged.installertools.ConsoleTool`.
   3. Classpath: the jar, then each `classpath` artifact, joined with `:` (`;` on Windows). A missing file fails the install before anything runs.
   4. Arguments: `[...]` becomes an artifact path; everything else goes through the token rule.
   5. Spawn `J/bin/java -cp <classpath> <Main-Class> <args>` as an argv array (no shell), working folder R, stdout and stderr to the install log. A non-zero exit fails the install.
   6. Check every output's sha1; a mismatch fails the install and deletes the file.

The official installer runs every processor inside its own JVM, each through a fresh `URLClassLoader` whose parent is the platform class loader, and sets it as the thread context class loader. A child process per processor is equivalent (the `Install.java` comment says external tools may run the jar with `java -jar`) and isolates failures. Forge 1.20.1 runs six processors on the client, nine on the server.

## When to re-run

- Only when the check below fails. `loader::install` makes it on every Play, and repair reads the files again.
- Where `outputs` exist (Forge 1.16.5 jarsplitter and binarypatcher, 1.20.1 jarsplitter, 26.4.1 both binpatch steps), the sha1 check decides.
- Where they don't (every NeoForge processor seen, Forge 1.20.1's final binarypatcher, `MCP_DATA`, `MERGE_MAPPING`): use a `*_SHA` literal in `data` for the produced artifact if one exists (Forge 1.20.1 has `PATCHED_SHA`), otherwise our own marker written after a full run: installer sha1, side, and the sha1 of every file the run produced. Re-run all processors for the side when the marker is missing, the installer changed, or any recorded file is missing or different.
- Installers for one version of the game write some of the same files: Forge and NeoForge for 1.20.1 share six of seven, with the same bytes. So one run at a time in the whole launcher, and a file whose time alone changed is read before it counts as different.

## What core does

`loader/forge/`: `versions.rs` (the lists), `installer.rs` (the jar, its two JSON files, the libraries), `spec0.rs` (the list of 1.13 to 1.16.5), `legacy.rs` (the one of 1.7.10 to 1.12.2), `processors.rs` (the run and the marker). A server's part is in `server/forge.rs`, below.

- **Lists** are kept in `meta/forge/` and `meta/neoforge/` and used from there without a connection. Recommended: Forge's promoted version, NeoForge's newest that isn't a beta, else the newest.
- **The installer** stays at its maven path in `libraries/` with its `.sha1` beside it, so an installed version needs no network.
- **The marker** is `versions/<profile id>/processors-client.toml`: the installer's SHA-1, the side, and for each file its path under `libraries/`, size, time and SHA-1. A file is recorded when a processor of the side names it in `[...]`, when it is an `outputs` key, or when `version.json` lists it with an empty `url`.
- **Before a run** the files it makes are deleted, unless their SHA-1 is known and right: a program that wrote over one would change it under a game that has it open. After a failure or a cancel they are deleted again, with the marker.
- **What a run prints** is in `logs/<profile id>.log`, with each command and each step's exit status.
- jarsplitter leaves `<output>.cache` files beside its outputs. No marker names them.

## Libraries

Install every library in `version.json` plus, when the side has processors, every library in `install_profile.json` (the installer's rule). For a player's game core takes the second list always, which adds one zip for late 1.12.2 builds ([mod-loaders-forge-legacy.md](mod-loaders-forge-legacy.md)). Per library:

1. File present with the right sha1: keep it (no sha1 given: keep it).
2. The installer has `maven/<path>`: extract it and check sha1.
3. Otherwise download `downloads.artifact.url` and check sha1.
4. `url` is `""` and the installer has no copy: a processor makes it (Forge 26.4.1 `forge:26.4.1-68.0.1:client`, whose sha1 equals `PATCHED_SHA`; the only one in the eleven installers read). Skip the download; it is checked after the processors.

Forge 1.13.2, 1.14.4 and 1.16.5 ship their universal and main jars only in `maven/` (`url: ""`), and `version.json` doesn't name the patched client, which the processors make; Forge 1.20.1 and 26.4.1 have a URL and a `maven/` copy; NeoForge downloads everything. Forge 1.20.1 lists `fmlcore`, `javafmllanguage`, `lowcodelanguage` and `mclanguage` only in `install_profile.json`, yet FML loads them from the libraries folder at launch, so never treat that list as processor-only scratch.

## Installation (client) steps

1. Vanilla version installed: version JSON, client jar, libraries, Java runtime ([launching.md](launching.md)).
2. Download the installer; read `install_profile.json` and `version.json`.
3. Libraries, then processors for `client` with M = the vanilla client jar and R = the data folder whose `libraries/` is L.
4. Keep `version.json` as the loader profile and merge it onto vanilla at launch ([mod-loaders.md](mod-loaders.md)).

Launch-time needs:

- Forge 1.13 to 1.16.5: main class `cpw.mods.modlauncher.Launcher` on Java 8, a plain classpath with the game's own jar last under its own name, and `--launchTarget fmlclient` with four `--fml.*` arguments. There is no ignore list and no loader placeholder. FML finds the patched client in the libraries folder by itself. 1.16.5 also has `--add-exports` and `--add-opens`, which Java 8 doesn't know, and `-XX:+IgnoreUnrecognizedVMOptions` in front makes it skip them. Java 8 reads no argument file, so the whole command has to fit on Windows: 7,819 characters for 1.16.5, with a user's name of 20 letters.
- Forge 1.17 to 1.20.x and NeoForge up to 21.x: main class `cpw.mods.bootstraplauncher.BootstrapLauncher`, JVM args with a `-p` module path, `-DlibraryDirectory=${library_directory}` and `-DignoreList=...,${version_name}.jar`. FML finds the patched client, the universal jar and the language jars by maven path under `libraryDirectory`, so it must be the same L the processors wrote to.
- The ignore list expects the vanilla client jar on the classpath under the file name `<version id>.jar` (the official launcher's `versions/<id>/<id>.jar`). So the launch gives it that name when the list asks for `${version_name}.jar`, and only then: `versions/<merged id>/<merged id>.jar` is a hard link to the game's own jar, or a copy where linking fails. Forge 1.20.1 reaches the title screen this way.
- Any other name, or no jar at all: read in BootstrapLauncher 1.1.2, not tried. It leaves a file out when its name starts with an entry of the list. `1.20.1.jar` starts with none, so it would become a module beside the patched client, with the same packages. Without the jar the list has nothing to leave out, and FML looks for the patched client under `libraryDirectory`, so the game should start; nothing here depends on it.
- Forge 26.x: `net.minecraftforge.bootstrap.ForgeBootstrap`; NeoForge 26.x: `net.neoforged.fml.startup.Client` with a plain classpath. Neither has an ignore list, so the game's jar keeps its own name. Read in the jars, not started: NeoForge 26.3 takes `minecraft-client-patched` from `libraryDirectory` and leaves the unmodified client jar unloaded; Forge 26.4.1 has its patched client and the vanilla jar both on the classpath, the patched one first.

## Server steps

1. Server folder D, libraries in its `libraries/` folder.
2. If `path` is set, extract `maven/<path>` from the installer to `D/<file name>` (`forge-26.4.1-68.0.1-shim.jar`, `forge-1.16.5-36.2.34.jar`).
3. Download the vanilla server jar to `serverJarPath` and check it against `downloads.server.sha1` in Mojang's version JSON.
4. Libraries, then processors for `server` with M = that server jar, R = D. `EXTRACT_FILES` writes `run.sh`, `run.bat`, `user_jvm_args.txt` (`--optional`: kept if it exists) and `libraries/<group path>/<artifact>/<v>/unix_args.txt` and `win_args.txt`.
5. Start, 1.17 and newer, working folder D: `J/bin/java @user_jvm_args.txt @libraries/net/minecraftforge/forge/<v>/unix_args.txt nogui` (`win_args.txt` on Windows; NeoForge under `libraries/net/neoforged/neoforge/<v>/`). `run.sh` calls bare `java`, so we pass the same files to our runtime instead of running the script. Forge 26.x `run.sh` first runs `java -jar <shim> --onlyCheckJava`, and its `unix_args.txt` is only JVM flags plus `-jar forge-26.4.1-68.0.1-shim.jar`.
6. Start, 1.13 to 1.16.5: `J/bin/java -jar forge-<v>.jar nogui`. Its manifest has `Main-Class: net.minecraftforge.server.ServerMain`, a `Class-Path` into `libraries/`, and the FML arguments in `ServerLaunchArgs`.

Memory goes into `user_jvm_args.txt` as `-Xmx`; Forge's template suggests 4G for a modded server.

What core does (`crates/core/src/server/forge.rs`, steps 1 to 5):

- **The argument file's place** is the `--to` that belongs to `--from data/unix_args.txt` (or `win_args.txt`) of `EXTRACT_FILES`. The tool pairs the first `--from` with the first `--to` (read in both installertools, 2026-12-30). An installer without it, or one that writes outside D or to `server.toml`, `eula.txt` or `world`, is refused before anything runs.
- **Own lines in `user_jvm_args.txt`:** `-Xms`, `-Xmx` and the Log4Shell flag stand between `# prism-rust begin` and `# prism-rust end` at the end of the file, where they win over earlier ones. They are written before every start, and every other line stays, byte for byte.
- **The marker** is `processors-server.toml` in D. Beside what a player's marker names it has the argument file and the libraries that the tools unpack from Mojang's jar (`META-INF/libraries.list`), so a deleted one comes back at the next start. A library that the processors themselves run with is left out: it is downloaded, and a run deletes what it is about to make.
- **The patched client** that Forge 26.x's `version.json` lists without a URL is no part of a server, and no server processor makes it.
- **A failed or cancelled setup** deletes what it wrote: new and changed files in `libraries/`, and by name the shim, the vanilla jar, the marker and what `EXTRACT_FILES` wrote. It looks at nothing else in D.
- **The settings** are written by Mojang's jar at `serverJarPath` with `--initSettings`, so no mod loads before the EULA. That unpacks a `versions/` folder which Forge doesn't use.
- **The log** is `logs/<profile id>-server.log` in the data folder.

For spec 0 (step 6, `server/forge_legacy.rs`, then the same install as above):

- **Mojang's jar** goes to `minecraft_server.<mc>.jar`, `path`'s jar comes out of `maven/` into D, and the start is `-Xms`, `-Xmx`, the Log4Shell flag, `-jar forge-<v>.jar nogui`. No file with arguments is written.
- **Without processors** (late 1.12.2) no marker or log is written. Every start checks each file again against the installer and the downloads, and puts back what is missing.

## Traps

- Never assume `server.lzma` exists; read `BINPATCH` for the side.
- NeoForge 26.x writes to `{ROOT}/libraries/` on the client too: R's `libraries/` must be L.
- `DOWNLOAD_MOJMAPS` (1.17 to 1.21.x) fails offline; say so in the error.
- `serverJarPath` on 1.18+ points at the bundler jar; `BUNDLER_EXTRACT` unpacks it. Never put the bundler on a classpath.
- Processor arguments hold paths with spaces on Windows and macOS: argv only, never a shell string.
- A failed processor leaves partial outputs: delete outputs and the marker, then re-run the whole side.
- Forge 26.x JVM flags (`-XX:+UseCompactObjectHeaders`) need its Java 25 runtime on the server too.

## Sources

- Installer jars from https://maven.minecraftforge.net/net/minecraftforge/forge/ and https://maven.neoforged.net/releases/net/neoforged/ (versions above), read 2026-12-21; four of them installed 2026-12-29, and Forge 1.20.1 started; 1.16.5-36.2.34, 1.14.4-28.2.26, 1.13.2-25.0.223 and 1.12.2-14.23.5.2860 read again that day, the first two installed and started
- https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json, https://maven.minecraftforge.net/net/minecraftforge/forge/maven-metadata.xml
- https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge and the same path for `net.neoforged:forge`
- Forge installer source, branch 2.0 at 87803a7: https://github.com/MinecraftForge/Installer (`PostProcessors.java`, `Util.java`, `Install.java` and `InstallV1.java` in the `json` package, `DownloadUtils.java`, `ServerInstall.java`, `ClientInstall.java`)
- NeoForge installer source at b8e9393: https://github.com/neoforged/LegacyInstaller (`PostProcessors.java`)
- Processor jars read for `Main-Class` and class file version: installertools 1.4.6, binarypatcher 1.3.4, jarsplitter 1.1.4, ForgeAutoRenamingTool 0.1.22, NeoForge installertools 4.0.17

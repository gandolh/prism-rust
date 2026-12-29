---
summary: How the launcher reads a mod jar (fabric.mod.json, quilt.mod.json, META-INF/mods.toml, META-INF/neoforge.mods.toml, mcmod.info), switches mods on and off with the .disabled suffix, what core's mods module does with both, and why there are no per-mod update records. Ends with the traps that cost players a crash: client-only mods on a server, loader mismatches, duplicates and dependency loops. Read before building the mods list, mods from a file or servers with mods.
updated: 2026-12-29
---

# Mod files: metadata, the mods folder and update records

Checked on 2026-12-21 against Prism Launcher's parser (`launcher/minecraft/mod/tasks/LocalModParseTask.cpp`), the Fabric and Quilt metadata specs and the Forge and NeoForge docs. Platform APIs: [mod-platforms.md](mod-platforms.md) and [mod-platforms-curseforge.md](mod-platforms-curseforge.md). Vocabulary (mod, installation, game folder): [glossary.md](glossary.md).

## Reading a jar

Open the zip's central directory and read only the metadata entries; never extract the jar. Prism looks for these, and so do we. The NeoForge cut was checked on NeoForge's own jars: 20.4.251 has `META-INF/mods.toml`, 20.5.21-beta, 20.6.139 and 21.1.268 have `META-INF/neoforge.mods.toml`.

| Entry | Loader | Fields worth reading |
|---|---|---|
| `META-INF/neoforge.mods.toml` | NeoForge 20.5 (game 1.20.5) and newer | `[[mods]]` `modId`, `version`, `displayName`, `description`, `logoFile`, `authors`; `[[dependencies.<modId>]]` |
| `META-INF/mods.toml` | Forge 1.13 and newer, NeoForge up to 20.4 | the same, plus Forge's `mandatory` and top-level `clientSideOnly` |
| `fabric.mod.json` | Fabric (and Quilt, which loads Fabric mods) | `id`, `version`, `name`, `description`, `authors`, `icon`, `environment`, `depends`, `jars` |
| `quilt.mod.json` | Quilt | `quilt_loader.id`, `.version`, `.metadata`, `.depends`, `.provides`, `.jars`; `minecraft.environment` |
| `mcmod.info` | Forge 1.7.10 to 1.12.2 | `modid`, `name`, `version`, `mcversion`, `description`, `authorList`, `requiredMods` |

A jar can hold more than one of these (a mod built for several loaders). Show it once, under the installation's loader. A jar with none is still a mod: show its file name.

What core does with them (`crates/core/src/mods/jar_meta.rs`):

- The order when the installation's loader has no file in the jar: `fabric.mod.json`, `quilt.mod.json`, `mods.toml`,
  `neoforge.mods.toml`, `mcmod.info`. A Quilt installation takes a jar's Quilt words before its Fabric words.
- `mods.toml` is NeoForge's when one of its dependencies has the `modId` `neoforge`, or else Forge's.
- Every value is read alone. One of another kind is only missing, and a file that can't be parsed at all still says which
  loader the mod is for.
- A name that is missing becomes the id, and a missing id the file's name.
- A metadata file over 1 MiB is cut off, so it says nothing. Real ones are a few kB.

### mods.toml and neoforge.mods.toml

```toml
modLoader = "javafml"
loaderVersion = "[47,)"
license = "MIT"
[[mods]]
modId = "examplemod"
version = "${file.jarVersion}"
displayName = "Example Mod"
[[dependencies.examplemod]]
modId = "forge"          # NeoForge: type = "required" | "optional" | "incompatible" | "discouraged"
mandatory = true         # Forge
versionRange = "[47,)"
ordering = "NONE"
side = "BOTH"            # BOTH | CLIENT | SERVER
```

- `version = "${file.jarVersion}"` means "read `Implementation-Version` from `META-INF/MANIFEST.MF`". Prism does exactly that. Only the manifest's first part
  counts, up to the first empty line, and a line that starts with a space goes on with the one before.
- Ranges are Maven ranges: `[47,)`, `[1.20.1,1.21)`.
- Forge's top-level `clientSideOnly = true` makes Forge skip every mod in that file on a dedicated server. NeoForge has no such key; a client-only NeoForge mod says so in code (`@Mod(dist = Dist.CLIENT)`), which the launcher cannot see without reading classes.
- Prism ignores dependencies on `forge`, `neoforge` and `minecraft`, and counts a dependency when `mandatory = true` (Forge) or `type = "required"` (NeoForge).

### fabric.mod.json and quilt.mod.json

```json
{ "schemaVersion": 1, "id": "examplemod", "version": "1.2.0", "environment": "client",
  "depends": { "fabricloader": ">=0.15", "fabric-api": "*", "minecraft": "~1.20.1" },
  "jars": [{ "file": "META-INF/jars/inner.jar" }] }
```

- `id` matches `^[a-z][a-z0-9-_]{1,63}$`. `environment` is `*`, `client` or `server`.
- `depends`, `recommends`, `suggests`, `conflicts`, `breaks` map a mod id to a range string or an array of them (any one matches). Prism skips `fabricloader`, `minecraft` and `fabric-*` (Fabric API modules) when listing dependencies.
- `jars` lists nested jars (jar-in-jar). They are loaded by the loader; the launcher only lists them if asked.
- `quilt.mod.json` uses `schema_version: 1`, puts everything under `quilt_loader`, writes `depends` as an array of ids or `{id, versions, optional, unless}` objects, and puts the side in `minecraft.environment`: `*`, `client` or `dedicated_server`. Prism skips `minecraft` and `quilt_*` dependencies.

### mcmod.info

A JSON array of mod objects, or an object `{"modListVersion": 2, "modList": [...]}`; `authorList` is sometimes `authors`, `requiredMods` sometimes `dependencies`. Many are hand-written with trailing commas or raw newlines: core tries it as it is, then without trailing commas and with the line breaks inside strings escaped, then falls back to the file name. The same is done for the two other JSON files. Prism logs the bad text and moves on.

## Switching mods off and on

A disabled mod keeps its file with `.disabled` appended: `sodium.jar` becomes `sodium.jar.disabled` ([glossary.md](glossary.md)). Current loaders skip files that do not end in `.jar`, so the rename is the whole switch; old Forge is said to load `.zip` mods too, and that it skips a `.disabled` file is still unverified: brief 22 built it without a start of the game, so try both in a 1.7.10 or 1.12.2 folder before relying on it there.

- Enabling strips exactly the last `.disabled`. Asking for what a file is already changes nothing; Prism calls it an error.
- When the other name is taken: Prism picks a unique name. We refuse and name both files instead; two copies of one mod usually mean a mistake.
- A file whose name starts with a dot is not a mod: Fabric skips it, and it is where a copy that isn't finished lives.
- Hashes and fingerprints are of the bytes, so a disabled mod still matches its platform version for updates.
- The same suffix works for resource packs and shader packs.
- Never rename while the game runs: some loaders hold the jar open, and on Windows the rename fails.

## No update records

Prism keeps a record per mod: a packwiz-format TOML file, `mods/.index/<slug>.pw.toml`, with where the file came from, its
hash and the ids to look for updates with. Its extra keys start with `x-prismlauncher-`.

We write none and read none. Updates are found by the file's hash, which Modrinth looks up in one request for all mods
([mod-platforms.md](mod-platforms.md)); a hidden folder would be one more thing that can disagree with the folder itself.
This page used to recommend the same files as Prism's; [overview.md](overview.md) leaves them out.

## Traps

1. **Client-only mods on a server.** A mod with `environment: client` (Fabric), `minecraft.environment: client` (Quilt) or `clientSideOnly = true` (Forge) crashes or is skipped on a dedicated server; a `side = "CLIENT"` dependency is only needed on the client. When building a server from an installation, leave them out and list what was left out. Platform data (`environment`, `env.server`) is the better source; jar metadata is the fallback ([mod-platforms.md](mod-platforms.md)).
2. **Loader mismatch.** Quilt loads Fabric mods; NeoForge for 1.20.1 loads most Forge 1.20.1 mods. These are Prism's rules (`PackProfile::getSupportedModLoaders`), not tested here. Any other mismatch (a Forge mod in a Fabric installation) gets a question on add, not a silent copy. A jar that doesn't say what it is for is copied without one.
3. **Duplicates.** Two jars with the same mod id crash the loader. Check by mod id, not file name, when adding a mod or applying an update, and remove the old jar once the new one is in place. `Sodium.jar` and `sodium.jar` are one file on Windows: the new one takes the old one's spelling, or deleting the old one would delete it.
4. **Dependency loops.** Resolve with a visited set and a depth limit; a loop is not an error, the mod is already being installed.
5. **Version strings.** Mod metadata uses ranges (`~1.20.1`, `[1.20.1,1.21)`), platforms use exact versions. Never parse ranges to filter downloads; use the platform's own filters.
6. **Unexpanded placeholders.** `${version}`, `@VERSION@` or `${file.jarVersion}` without a manifest value means a development build, or a mod whose build never filled it in: the list says "unknown version".
7. **Big folders.** A 300-mod folder is read 16 files to a blocking task, and each file is remembered for the session by its name, size and modification time, so only a new or changed one is opened again. Nothing watches the folder.

## Sources

- Prism Launcher source (commit 4ecd732, 2026-12-20): `launcher/minecraft/mod/tasks/LocalModParseTask.cpp`, `launcher/minecraft/mod/Resource.cpp`, `launcher/minecraft/mod/ResourceFolderModel.h`, `launcher/modplatform/packwiz/Packwiz.cpp`, `launcher/minecraft/PackProfile.cpp`.
- Fabric wiki, `fabric.mod.json` specification; Quilt RFC 0002, `quilt.mod.json`.
- Forge documentation (mods.toml, `clientSideOnly`) and NeoForge documentation (`neoforge.mods.toml`, dependency `type`).

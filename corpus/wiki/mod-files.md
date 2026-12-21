---
summary: How the launcher reads a mod jar (fabric.mod.json, quilt.mod.json, META-INF/mods.toml, META-INF/neoforge.mods.toml, mcmod.info), switches mods on and off with the .disabled suffix, and could keep per-mod update records the way Prism does with packwiz-style .pw.toml files. Ends with the traps that cost players a crash: client-only mods on a server, loader mismatches, duplicates and dependency loops. Read before building the mods list, mods from a file or servers with mods.
updated: 2026-12-21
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

- `version = "${file.jarVersion}"` means "read `Implementation-Version` from `META-INF/MANIFEST.MF`". Prism does exactly that.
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

A JSON array of mod objects, or an object `{"modListVersion": 2, "modList": [...]}`; `authorList` is sometimes `authors`, `requiredMods` sometimes `dependencies`. Many are hand-written with trailing commas or raw newlines: parse leniently and fall back to the file name. Prism logs the bad text and moves on.

## Switching mods off and on

A disabled mod keeps its file with `.disabled` appended: `sodium.jar` becomes `sodium.jar.disabled` ([glossary.md](glossary.md)). Current loaders skip files that do not end in `.jar`, so the rename is the whole switch; old Forge is said to load `.zip` mods too, so check a 1.7.10 or 1.12.2 folder before relying on it there.

- Enabling strips exactly the last `.disabled`. A file that is "disabled" without the suffix is an error, as in Prism.
- Disabling when `x.jar.disabled` already exists: Prism picks a unique name. We refuse and show both files instead; two copies of one mod usually mean a mistake.
- Hashes and fingerprints are of the bytes, so a disabled mod still matches its platform version for updates.
- The same suffix works for resource packs and shader packs.
- Never rename while the game runs: some loaders hold the jar open, and on Windows the rename fails.

## Update records

Modrinth updates work from hashes alone ([mod-platforms.md](mod-platforms.md)). A small record per mod still helps: it keeps the platform, the ids and the installed version, so an update check needs no hash lookup first, CurseForge files stay updatable without fingerprint calls, and a mod can be locked against updates.

Prism keeps these records as packwiz-format TOML files in a hidden `.index` folder inside each resource folder (`mods/.index/<slug>.pw.toml`). Its test file, which predates the CurseForge download rules:

```toml
name = "Screenshot to Clipboard (Fabric)"
filename = "screenshot-to-clipboard-1.0.7-fabric.jar"
side = "both"

[download]
url = "https://edge.forgecdn.net/files/3509/43/screenshot-to-clipboard-1.0.7-fabric.jar"
hash-format = "murmur2"
hash = "1781245820"

[update.curseforge]
file-id = 3509043
project-id = 327154
```

- `[download]` holds `url`, or for CurseForge files `mode = "metadata:curseforge"` with no stored URL (what Prism writes today, in line with CurseForge's terms), then `hash-format` and `hash`. Prism prefers SHA-512 for Modrinth, and SHA-1, MD5 or murmur2 for CurseForge.
- `[update.modrinth]` holds `mod-id` and `version`; `[update.curseforge]` holds `project-id` and `file-id`.
- Prism's extra keys: `x-prismlauncher-loaders`, `-mc-versions`, `-release-type`, `-version-number`, `-dependencies` (`[{addonId, type, version}]`) and `-lock-update`.

Recommendation: write the same files. A game folder copied from Prism then keeps its update data, and packwiz users can read ours. The extra keys are only read when present; unknown keys are kept on rewrite ([engineering.md](engineering.md)). The `x-prismlauncher-` prefix is Prism's name inside a file format, not branding shown to players, but whether to reuse it or add our own prefix is a call for the mods brief.

## Traps

1. **Client-only mods on a server.** A mod with `environment: client` (Fabric), `minecraft.environment: client` (Quilt) or `clientSideOnly = true` (Forge) crashes or is skipped on a dedicated server; a `side = "CLIENT"` dependency is only needed on the client. When building a server from an installation, leave them out and list what was left out. Platform data (`environment`, `env.server`) is the better source; jar metadata is the fallback ([mod-platforms.md](mod-platforms.md)).
2. **Loader mismatch.** Quilt loads Fabric mods; NeoForge for 1.20.1 loads most Forge 1.20.1 mods. These are Prism's rules (`PackProfile::getSupportedModLoaders`), not tested here. Any other mismatch (a Forge mod in a Fabric installation) gets a warning on add, not a silent copy.
3. **Duplicates.** Two jars with the same mod id crash the loader. Check by mod id, not file name, when adding a mod or applying an update, and remove the old jar in the same step.
4. **Dependency loops.** Resolve with a visited set and a depth limit; a loop is not an error, the mod is already being installed.
5. **Version strings.** Mod metadata uses ranges (`~1.20.1`, `[1.20.1,1.21)`), platforms use exact versions. Never parse ranges to filter downloads; use the platform's own filters.
6. **Unexpanded placeholders.** `${version}` or `${file.jarVersion}` without a manifest value means a development build; show the file name.
7. **Big folders.** A 300-mod folder is read in parallel on a worker pool, cached by file size and modification time, never on the UI thread.

## Sources

- Prism Launcher source (commit 4ecd732, 2026-12-20): `launcher/minecraft/mod/tasks/LocalModParseTask.cpp`, `launcher/minecraft/mod/Resource.cpp`, `launcher/minecraft/mod/ResourceFolderModel.h`, `launcher/modplatform/packwiz/Packwiz.cpp`, `launcher/minecraft/PackProfile.cpp`, and its packwiz test data (`screenshot-to-clipboard-fabric.pw.toml`).
- Fabric wiki, `fabric.mod.json` specification; Quilt RFC 0002, `quilt.mod.json`.
- Forge documentation (mods.toml, `clientSideOnly`) and NeoForge documentation (`neoforge.mods.toml`, dependency `type`).

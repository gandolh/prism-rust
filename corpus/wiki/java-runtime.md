---
summary: How to pick, download, verify and run Mojang's own Java runtimes for a version: the component names, the per-platform index and file manifests, file/directory/link entries, LZMA entries, executable bits, where the java binary sits, and which platforms have no runtime. Read it before building the runtime installer or the launch step that chooses the java executable.
updated: 2026-12-22
---
# Java runtime

The launcher uses only Mojang's runtimes; it never looks for a system Java. Everything here was checked against the live index and seven file manifests on 2026-12-21. Nothing was launch-tested. The launch pipeline that calls this is in [launching.md](launching.md).

## Choosing the component

- Read `javaVersion.component` and `javaVersion.majorVersion` from the merged version JSON.
- 18 versions have no `javaVersion` at all: 13w24a to 13w38c, which includes 1.6 to 1.6.4. Use `jre-legacy` (Java 8) for them.
- Components seen across all 936 versions in the manifest:

| Component | Java | Versions |
|---|---|---|
| `jre-legacy` | 8 | rd-132211 to 21w18a (everything up to 1.16.5) |
| `java-runtime-alpha` | 16 | 21w19a to 1.18-pre1 (1.17, 1.17.1) |
| `java-runtime-beta` | 17 | 1.18-pre2 to 22w17a (1.18 to 1.18.2) |
| `java-runtime-gamma` | 17 | 22w18a to 24w14potato (1.19 to 1.20.4) |
| `java-runtime-gamma-snapshot` | 17 | 23w35a to 1.20.2-pre4 (five snapshots) |
| `java-runtime-delta` | 21 | 24w14a to 1.21.11 |
| `java-runtime-epsilon` | 25 | 26.1-snapshot-1 to 26.4.1 |

Treat the component as an opaque key; new names will appear. Never map by major version alone except in the fallback below.

## The index

`GET https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json`

Top-level keys are platforms: `gamecore`, `linux`, `linux-i386`, `mac-os`, `mac-os-arm64`, `windows-arm64`, `windows-x64`, `windows-x86`. Each maps component name to a list. Take the first entry:

```json
{ "availability": {"group": 1158, "progress": 100},
  "manifest": {"sha1": "475a63d0...", "size": 83629, "url": "https://piston-meta.mojang.com/v1/packages/<sha1>/manifest.json"},
  "version": {"name": "21.0.13.1-1", "released": "2026-11-30T12:06:29+00:00"} }
```

`availability` looks like a staged-rollout control; every entry had `progress: 100` on 2026-12-21, so ignore it (unverified what the official launcher does below 100). Verify the manifest's sha1. An empty list means "not available here".

## Platform gaps

What each platform offered on 2026-12-21:

| Platform | Components present |
|---|---|
| `linux`, `mac-os`, `windows-x64` | all seven |
| `mac-os-arm64`, `windows-arm64` | gamma, gamma-snapshot, delta, epsilon (no legacy, alpha, beta) |
| `windows-x86` | legacy, alpha, beta, gamma, gamma-snapshot (no delta, epsilon) |
| `linux-i386` | legacy only |
| Linux ARM64 | no key at all |

Fallback rule:

1. Map the host to a key: Windows x86_64 `windows-x64`, Windows aarch64 `windows-arm64`, Windows x86 `windows-x86`, macOS x86_64 `mac-os`, macOS aarch64 `mac-os-arm64`, Linux x86_64 `linux`, Linux x86 `linux-i386`.
2. If the component list is missing or empty on `mac-os-arm64`, use `mac-os` (runs under Rosetta 2). On `windows-arm64`, use `windows-x64` (x64 emulation, Windows 11 only).
3. Otherwise report "this version cannot run on this computer" (Linux ARM64 always; Java 21 and 25 versions on 32-bit Windows; anything past Java 8 on 32-bit Linux).

The fallback lines up with the natives: arm64 natives only exist from 1.19 (macOS 1.19-pre1, Windows 22w18a), and the arm64 runtimes start at gamma, which is also 22w18a. So a version that lacks an arm64 runtime also lacks arm64 natives, and the x64 runtime plus x64 natives is a consistent pair. Remember which architecture the chosen runtime has: the rule engine in [launching.md](launching.md) must match natives against the runtime's architecture, not the host's.

Prism fills these gaps differently: its metadata server adds Adoptium and Azul builds, and patches LWJGL with community ARM builds. That breaks the "Mojang runtimes only" rule, so this project does not copy it.

## The file manifest

```json
{ "files": {
  "bin/java": { "type": "file", "executable": true,
    "downloads": { "raw":  {"sha1": "...", "size": 12384, "url": "https://piston-data.mojang.com/v1/objects/<sha1>/java"},
                   "lzma": {"sha1": "...", "size": 2738,  "url": "..."} } },
  "lib": { "type": "directory" },
  "legal/java.compiler/LICENSE": { "type": "link", "target": "../java.base/LICENSE" } } }
```

- `file`: `raw` is always present; `lzma` is optional. Download `lzma` when present (smaller), decompress, then check the result against `raw.sha1` and `raw.size`. The `lzma.sha1` is the hash of the compressed bytes.
- The LZMA entries are the legacy "LZMA alone" format (header `5d 00 00 80 00` then an unknown-size marker of eight `ff` bytes), not `.xz`. Checked by decoding one entry and matching its raw sha1. Core decodes with `lzma-rust2`'s `LzmaReader::new_mem_limit(reader, 65_536, None)` (64 MiB at most; Mojang's dictionary is 8 MiB). A packed file that arrives damaged, or unpacks to other bytes, is downloaded raw instead.
- `executable: true`: set mode 0755 on Unix after writing. Ignore on Windows.
- `directory`: create it. Do not rely on these entries: the `mac-os` `jre-legacy` manifest has 179 files and zero directory entries, so always create parent folders before writing a file.
- `link`: a symlink whose `target` is relative to the link's own folder. Linux and macOS manifests have them (205 in Linux epsilon, all under `legal/`; 3 in Linux jre-legacy, one of them `<runtime>/lib/amd64/server/libjsig.so`). None appeared in the Windows manifests checked; if one ever does, copy the target file instead of linking.
- Write each file to a temporary name and rename it into place, so an interrupted install never leaves a truncated `java`.

## Where the java binary is

| Platform | Executable inside the runtime folder |
|---|---|
| Windows | `<runtime>/bin/javaw.exe` (also `<runtime>/bin/java.exe`) |
| Linux | `<runtime>/bin/java` |
| macOS | `<runtime>/jre.bundle/Contents/Home/bin/java` |

Use `javaw.exe` on Windows: it opens no console window, and its stdout and stderr can still be piped to the launcher (Prism does this). If `java.exe` is ever needed, spawn it with `CREATE_NO_WINDOW`.

## Layout and reuse

As built (`crates/core/src/java/`):

```text
runtimes/<component>/<platform key>/           the runtime's files
runtimes/<component>/<platform key>.toml       format_version, manifest_sha1, version_name
runtimes/<component>/<platform key>.new/       a newer one being installed
runtimes/<component>/<platform key>.new.toml   the same fields: .new/ is whole
runtimes/<component>/<platform key>.old/       the replaced one, until it is deleted
meta/java-runtime-index.json                   the index, with its ETag
meta/java-runtime/<component>-<platform key>.json   the file list
```

- One runtime serves every installation and server that needs that component.
- On each launch, the marker's `manifest_sha1` must equal the index entry and the executable must exist. Files are hashed only on install and on `--repair`: there are 150 to 500 per runtime.
- A newer manifest is installed into `.new/` and renamed into place once whole, so a running game keeps working. Windows refuses the rename while a file in the folder is open; the current runtime is then used, and the next start finishes the swap.
- Downloaded and unpacked on 2026-12-22: Linux `java-runtime-epsilon` 82 MB for 116 MB of files, Linux `jre-legacy` 63 MB for 235, windows-x64 `java-runtime-epsilon` 81 MB for 106.

The official launcher uses `runtime/<component>/<platform>/<component>/` plus a `<component>.sha1` file listing every file's hash (per the Minecraft Wiki game-files page).

## Traps

- Platform key names differ from the OS names used in version JSON rules (`mac-os` here, `osx` there).
- Java 8 from Mojang is old: `8u51` on Windows, `8u74` on macOS, `8u202` on Linux. Old Java 8 builds miss newer root certificates; this matters only if the game itself makes HTTPS calls (unverified whether any vanilla version breaks on it).
- `windows-x64` also lists `minecraft-java-exe`, a single `MinecraftJava.exe`. It is the official launcher's wrapper, not a Java runtime; skip it.
- `gamecore` has the eight component names as keys, each with an empty list (2026-12-22, the recorded index); skip unknown platforms instead of failing.
- The index lives on the older `launchermeta.mojang.com` host while the manifests it points to live on `piston-meta`; both hosts answered on 2026-12-21. Use the URL above as given.

## Sources

- Live index: https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json and manifests for linux epsilon and jre-legacy, windows-x64 epsilon, jre-legacy and minecraft-java-exe, mac-os jre-legacy, mac-os-arm64 epsilon (fetched 2026-12-21, sha1 verified).
- All 936 version JSONs from https://piston-meta.mojang.com/mc/game/version_manifest_v2.json (component census).
- Minecraft Wiki, wiki.vg merge "Game files" (Java version section): https://minecraft.wiki/w/Minecraft_Wiki:Projects/wiki.vg_merge/Game_files
- Minecraft Wiki, client.json: https://minecraft.wiki/w/Client.json
- Prism Launcher source (GPL-3.0), commit of 2026-12-20: `launcher/java/download/ManifestDownloadTask.cpp` (raw only, links, exec bits), `launcher/SysInfo.cpp`; Prism meta generator `meta/run/generate_java.py`.

---
summary: What the CurseForge briefs need once the API key is approved: how the key is obtained and the terms that come with it, the API base, header and ids, search and file calls, files whose authors block launcher downloads (null downloadUrl) and the manual-download list, the murmur2 fingerprint with a tested Rust version, the July 2026 CDN key change, and the modpack manifest.json. Read before building the CurseForge briefs or before applying for the key.
updated: 2026-12-21
---

# CurseForge

Checked on 2026-12-21 against the CurseForge for Studios API documentation, the third-party API terms (support article modified 2024-08-14), CurseForge's blog post of 2026-06-10, keyless probes and Prism Launcher's source. No key was available, so no keyed call was made: every answer shape below comes from the docs or Prism's parser. Modrinth and `.mrpack`: [mod-platforms.md](mod-platforms.md). The briefs wait on the key ([decisions.md](decisions.md), [open-questions.md](open-questions.md)).

## The key

- Third-party launchers apply through the form linked from the docs page ("Not a game developer? ... apply for a key"). Accounts that are not game developers and did not request a key are deleted.
- The key is a build-time secret: read from the environment when the release is built, never committed, logged or printed ([engineering.md](engineering.md)). Prism does the same with a CMake cache value.
- Every API call without a key answers 403 (observed on 2026-12-21).

The terms that matter, quoted from the third-party terms:

- The key "is non-transferable and may not be shared with any third party"; the developer "may not disclose the API Key to any third party". A shipped binary contains the key, as Prism's does. Forks and source builds must bring their own key.
- Prohibited: "conceal your identity or geographic location when accessing the API, including accessing the API through a proxy server or VPN". We run no proxy; the launcher calls the API from the player's machine.
- Prohibited: "save or cache any data obtained through the API or SDK". So CurseForge answers are not kept in the HTTP cache the way Modrinth's are; an installation keeps only the project and file ids it needs to update.
- No use "in order build any product or service that competes, directly or indirectly, with CF". Prism holds a key, so launchers are evidently accepted, but this is worth naming in the application.
- Above a usage quota CurseForge may require a written licence.

Ask CurseForge, in the application, whether an open-source launcher that embeds the key in its release builds is acceptable; that is the owner's call to make and to send.

## API basics

- Base URL `https://api.curseforge.com`, header `x-api-key: <key>`, JSON answers wrapped in `{"data": ..., "pagination": ...}`.
- Ids, as Prism uses them (not confirmed live, keyless calls are refused): game Minecraft `432`; classes mods `6`, modpacks `4471`, resource packs `12`, worlds `17`, shaders `6552`, data packs `6945`.
- `ModLoaderType`: 0 Any, 1 Forge, 2 Cauldron, 3 LiteLoader, 4 Fabric, 5 Quilt, 6 NeoForge.
- `FileReleaseType`: 1 Release, 2 Beta, 3 Alpha. `HashAlgo`: 1 SHA-1, 2 MD5.
- `FileRelationType`: 1 EmbeddedLibrary, 2 OptionalDependency, 3 RequiredDependency, 4 Tool, 5 Incompatible, 6 Include.

| Call | Use |
|---|---|
| `GET /v1/mods/search?gameId=432&classId=6&gameVersion=1.20.1&modLoaderType=4&searchFilter=<text>&sortField=2&sortOrder=desc&index=0&pageSize=50` | Search; `modLoaderType` needs `gameVersion`; `pageSize` at most 50 and `index + pageSize` at most 10,000 |
| `GET /v1/mods/{modId}`, `POST /v1/mods` with `{"modIds": [...]}` | One or many projects |
| `GET /v1/mods/{modId}/files?gameVersion=...&modLoaderType=...` | A project's files |
| `GET /v1/mods/{modId}/files/{fileId}`, `POST /v1/mods/files` with `{"fileIds": [...]}` | One or many files |
| `POST /v1/fingerprints/432` with `{"fingerprints": [...]}` | Identify local jars ([fingerprints](#the-fingerprint)) |
| `GET /v1/minecraft/version`, `GET /v1/minecraft/modloader` | Game versions and loader builds as CurseForge names them |

A file object carries `id`, `modId`, `displayName`, `fileName`, `releaseType`, `fileDate`, `fileLength`, `downloadUrl`, `hashes` (`[{value, algo}]`), `gameVersions`, `dependencies` (`[{modId, relationType}]`), `fileFingerprint`, `isServerPack` and `serverPackFileId`. `gameVersions` mixes game versions with loader names and the words `Client` and `Server`; Prism sorts them by whether they contain a dot (`launcher/modplatform/flame/FlameModIndex.cpp`).

## Files the launcher may not download

Authors can opt out of third-party distribution. Then the mod's `allowModDistribution` is `false` (it can also be `null`) and the file's `downloadUrl` is `null`.

1. Never build a CDN URL for such a file by hand (the `edge.forgecdn.net/files/<id / 1000>/<id % 1000>/<name>` pattern). It overrides the author's choice and breaks the terms.
2. Try Modrinth by hash first: `POST /v2/version_files` with the CurseForge SHA-1 values (Prism does this; its `FallbackMRBlockedMods` setting is on by default). A hit installs from Modrinth.
3. The rest go on the manual-download list ([glossary.md](glossary.md)): name, a link to `<project websiteUrl>/download/<fileId>`, and the expected hash. The launcher watches the player's Downloads folder and the target folder, hashes new files, and moves each match into place. Prism's dialog does exactly this, with an option to watch Downloads recursively.
4. Our rule: a pack install waits until the list is empty or the player cancels, so nothing is half installed.

## The July 2026 change to downloads

CurseForge's blog post of 2026-06-10 says direct downloads from `edge.forgecdn.net` would need the `x-api-key` header, "required on July 16th", and answer 401 without it. On 2026-12-21 two keyless downloads still worked: `https://edge.forgecdn.net/files/3040/523/jei_1.12.2-4.16.1.301.jar` redirected (302) to `mediafilez.forgecdn.net` and returned 200, and so did a second file. So: announced, not observed enforced. Send the key to the CDN host anyway, as Prism does (`launcher/net/ApiHeaderProxy.h` adds it for the API host and the download host only), and treat a 401 from the CDN as "key missing or revoked", not as a broken file.

## The fingerprint

CurseForge identifies a jar by MurmurHash2 (32 bit, seed 1) over its bytes with tab, line feed, carriage return and space removed. The Rust below matches the value in Prism's test data (1781245820 for `screenshot-to-clipboard-1.0.7-fabric.jar`, project 327154, file 3509043); it was compiled and run against that jar on 2026-12-21.

```rust
fn cf_fingerprint(data: &[u8]) -> u32 {
    const M: u32 = 0x5bd1_e995;
    let b: Vec<u8> = data.iter().copied().filter(|x| !matches!(x, 9 | 10 | 13 | 32)).collect();
    let mut h: u32 = 1 ^ b.len() as u32;
    let mut it = b.chunks_exact(4);
    for c in &mut it {
        let mut k = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
        k = k.wrapping_mul(M);
        k ^= k >> 24;
        k = k.wrapping_mul(M);
        h = h.wrapping_mul(M) ^ k;
    }
    let t = it.remainder();
    if t.len() >= 3 { h ^= (t[2] as u32) << 16; }
    if t.len() >= 2 { h ^= (t[1] as u32) << 8; }
    if !t.is_empty() { h ^= t[0] as u32; h = h.wrapping_mul(M); }
    h ^= h >> 13;
    h = h.wrapping_mul(M);
    h ^= h >> 15;
    h
}
```

- The filtered copy doubles memory for a moment; a streaming version keeps a 4-byte carry, but needs the filtered length first, so it reads the file twice. For jars of a few megabytes the copy is fine.
- `POST /v1/fingerprints/432` with `{"fingerprints": [1781245820, ...]}` answers inside `data`: `isCacheBuilt`, `exactMatches` (each with `id`, `file` and `latestFiles`), `exactFingerprints`, `partialMatches` and `unmatchedFingerprints`. The docs type the values as unsigned 32-bit integers; Prism sends them as JSON strings.

## Modpacks: manifest.json

A CurseForge pack is a zip with `manifest.json`, an optional `modlist.html`, and an overrides folder. The ids below are illustrative.

```json
{
  "manifestType": "minecraftModpack", "manifestVersion": 1,
  "name": "Example pack", "version": "2.1.0", "author": "...",
  "minecraft": {
    "version": "1.20.1",
    "modLoaders": [{ "id": "forge-47.4.32", "primary": true }],
    "recommendedRam": 6144
  },
  "files": [{ "projectID": 238222, "fileID": 4712866, "required": true }],
  "overrides": "overrides"
}
```

1. `minecraft.modLoaders[].id` is `<loader>-<version>`, split at the first `-`: `forge`, `neoforge`, `fabric`, `quilt`. Use the one with `primary: true`. NeoForge ids for 1.20.1 may carry a `1.20.1-` prefix that Prism strips; Prism also drops trailing dots from the game version.
2. `files[]` hold only ids. Resolve them in one `POST /v1/mods/files` call, then the projects in one `POST /v1/mods` call, and place each file by its project's class (mods, resource packs, shaders) as Prism does.
3. `required` defaults to true. Our rule, not checked against Prism: `false` entries are offered unticked.
4. Download the files with a `downloadUrl`, verify the SHA-1 from `hashes`; the rest go through the steps in [Files the launcher may not download](#files-the-launcher-may-not-download).
5. Extract the folder named by `overrides` (default `overrides`) into the game folder, checking every path stays inside it.
6. Server packs: a pack file with `serverPackFileId` points at a server file the author uploaded. Its layout was not checked here, and we ignore it: a CurseForge pack reaches a server by installing it as an installation (brief 25), then making a server from that installation (brief 27), which picks server mods by Modrinth hash or the jar's own metadata (CurseForge marks sides only through `Client` and `Server` in `gameVersions`).

## Traps

1. A null `downloadUrl` is normal, not an error. Code that unwraps it fails on many popular packs.
2. Search pages hold at most 50 items (the docs' default and maximum) and `index + pageSize` may not pass 10,000, so deep paging stops there.
3. A pack's game version can carry a trailing dot, and NeoForge loader ids a game-version prefix (Prism strips both). Normalise before comparing with Mojang's ids.
4. The key must never reach a log line, a crash report or an error dialog, including inside a URL or a header dump.
5. The fingerprint is of the exact bytes on disk. A renamed jar, `.disabled` included, keeps its fingerprint; a jar rewritten or re-zipped by another tool does not.

## Sources

- CurseForge for Studios API documentation (`docs.curseforge.com`): authentication, the Minecraft endpoints, schemas and enums.
- CurseForge third-party API terms, support article 9000207405, modified 2024-08-14.
- CurseForge blog, 2026-06-10, on API keys for direct CDN downloads; keyless download probes on 2026-12-21.
- Prism Launcher source (commit 4ecd732, 2026-12-20): `launcher/modplatform/flame/` (`FlameAPI.cpp`, `FlameModIndex.cpp`, `FlameInstanceCreationTask.cpp`, `PackManifest.cpp`), `launcher/net/ApiHeaderProxy.h`, `launcher/ui/dialogs/BlockedModsDialog.cpp`, and its packwiz test data (`screenshot-to-clipboard-fabric.pw.toml`).

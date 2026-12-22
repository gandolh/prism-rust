# Task 18: Mods from Modrinth

**Depends on:** brief 17, in `done/`.

**Builder:** Opus: dependency resolution and the duplicate checks decide whether the game starts after an install, and the API client is the one briefs 19 and 23 build on.

**Before you start:** run `brief-board guide`.

## Context

After brief 17 the Mods screen lists, switches and adds jars from files. This brief lets the player search Modrinth from
that screen, filtered to the installation's game version and loader, and install a mod with the mods it requires. It
also lays down the Modrinth API client that modpacks (19) and updates (23) use, and adds the files cache to brief 02's
engine, so a mod file is downloaded once however many installations use it.

Read [mod-platforms.md](../../wiki/mod-platforms.md) (the API, search facets, versions, dependencies, hash lookups,
the traps), [mod-files.md](../../wiki/mod-files.md) (duplicates, loops), [engineering.md](../../wiki/engineering.md)
(the download engine, the JSON cache) and [architecture.md](../../wiki/architecture.md) (User-Agent, `Endpoints`).
`log.md` marks the mod research pages unreviewed: correct what you find wrong in the same commit.

Prism files, for concepts: `launcher/modplatform/modrinth/ModrinthAPI.cpp` (requests), `launcher/modplatform/ResourceAPI.cpp`,
`launcher/ui/pages/modplatform/ModPage.cpp` and `ModModel.cpp` (search, version pick),
`launcher/ui/dialogs/ResourceDownloadDialog.cpp` (what it confirms before installing).

## Decisions

- No API key. Every request carries brief 02's User-Agent (`PrismRust/<version>`, plus the contact in release builds).
  A 410 means the API version retired: "This Prism Rust is too old for Modrinth. Get a newer build." Brief 02's retry
  handles 429 and `Retry-After`.
- One client in `crates/core/src/modplatform/modrinth/api.rs` with typed calls: `search`, `project`,
  `project_versions` (filtered by `loaders` and `game_versions`, `include_changelog=false`), `versions`,
  `version_files(hashes, algo: HashAlgo)` (hashes to versions) and `version_files_update(hashes, algo: HashAlgo, ..)`
  (for brief 23), with `HashAlgo::{Sha1, Sha512}` sent as the body's `algorithm` every time (mod-platforms.md, trap 2:
  the default is SHA-1). This brief sends `Sha512`; brief 24 sends `Sha1` for CurseForge files. List parameters are
  JSON arrays, URL-encoded. Parsing is lenient (serde defaults; unknown fields kept out of the way).
- Search facets: `[["project_type:mod"],["versions:<game>"],[one "categories:<name>" per accepted loader]]`, the names
  from brief 16's `accepted_mod_loaders()`, so a Quilt installation also finds Fabric mods. 20 results a page with
  "More results". An empty query sorts by downloads (popular mods first); a typed one by relevance, sent after 300 ms
  without typing.
- Caching, per [engineering.md](../../wiki/engineering.md): search answers stay in memory (the last 50 queries) with
  their ETag and are revalidated; project and version answers go through brief 03's metadata cache on disk with their
  ETag. Search answers never go to disk, so the `meta/` folder doesn't grow with every query.
- The version installed: among versions that fit the game version and the accepted loaders, the newest by
  `date_published` with `version_type` release; with no release, the newest beta, then alpha, labelled. The player can
  pick another fitting version from a list on the mod's row. File: the one with `primary: true`, else the last file
  (Prism's rule).
- Dependencies come from the chosen version's `dependencies`, never from `/project/{id}/dependencies` (mod-platforms.md,
  trap 3). `required` ones are resolved recursively with a visited set by project id and a depth limit of 8: a pinned
  `version_id` is taken as given; otherwise the newest fitting version as above. `optional` ones are not offered here
  (keep it simple); `embedded` ones are ignored; `incompatible` ones refuse the install when that project is installed
  or in the set.
- What is already installed is found by hash, not by file name: hash every jar in `mods/` (switched off ones included)
  with SHA-512 off the UI thread, reusing brief 17's (name, size, mtime) cache, and send one `version_files` request.
  A project with any file present is skipped, whatever its version, so an older Fabric API never gets a second copy. If
  that file is switched off, the install switches it on, and the confirmation says so.
- Jars Modrinth doesn't know can still hold the same mod: every downloaded jar goes into `mods/` through brief 17's
  `add_file`, and one whose mod id is already present is not added; the result says which file was kept.
- **Files cache** (`crates/core/src/net/files_cache.rs`, new): `cache/files/<algo>/<first two hex>/<hash>` in the cache
  folder (brief 01's `cache_files`). This brief adds a `use_files_cache` field to brief 02's `DownloadItem`, off by
  default and set through a setter like the others, and its hook in the engine: with it on, the engine hard-links
  (same volume) or copies from the cache instead of downloading, and stores each new download there once its hash
  matches. A cache entry whose size or hash doesn't match is deleted and downloaded again. The folder is cache, safe
  to delete. Brief 02's other behaviour (retries, resume, cancel, the verify index) doesn't change.
- All or nothing: every file downloads (SHA-512 and size checked, `use_files_cache` on) before any goes into
  `mods/`. Cancel or a failed download leaves `mods/` as it was. If a later `add_file` fails after earlier ones
  succeeded (FileInUse, say), the jars this install added are removed and any it switched on are switched off again,
  so `mods/` still ends as it was.
- A file name from Modrinth goes through `modplatform/file_name.rs`, `safe_file_name(name, extension)`, the same on
  every system. Modrinth does serve names Windows can't hold ("Yet Another Bingo: Ultimate-3.0.0.mrpack"), and there a
  `:` would write into a hidden stream of another file. Each of `: * ? " < > |` becomes `-`. Refused, and the mod with
  it: an empty name, `/`, `\`, a control character, a leading dot, a trailing dot or space, more than 200 bytes,
  another extension than the one asked for (`.jar` here), or a Windows device name before the first dot (`CON`, `PRN`,
  `AUX`, `NUL`, `COM` and `LPT` with 1 to 9 or `¹`, `²`, `³`, in any case). `is_device_name` is public: brief 19's path
  rules use it, and briefs 23 and 24 name their files through this module.
- Changes are refused while the installation's game runs, as in brief 17.
- No icons in results (each would be a download and an image decoder for WebP): title, author, one-line description,
  downloads.

## Files you OWN

- The `mod modplatform;` line in `crates/core/src/lib.rs` (architecture.md: a brief registers its own modules).
- `crates/core/src/modplatform/` (module root, `file_name.rs`), `crates/core/src/modplatform/modrinth/` (module root,
  `api.rs`, `install.rs`; new), their tests, recorded fixtures under `crates/core/tests/fixtures/modrinth/` (a search answer, a
  project, its versions, a `version_files` answer), and their entries in `xtask/src/fixtures.rs`.
- `crates/core/src/endpoints.rs`: the Modrinth base, only if brief 02 left it out.
- `crates/core/src/net/files_cache.rs` (new), its `mod` line in `crates/core/src/net/mod.rs`, and in
  `crates/core/src/net/download.rs` the `use_files_cache` field, its setter and the engine's hook only; their tests.
- `crates/app/src/screens/mods.rs` and its drawing in the toolkit glue (the "Find mods" view), this brief's sentences
  in `crates/app/src/messages.rs`.
- In `crates/cli/src/`: `mods search <installation> <text>` and `mods install <installation> <slug> [--version <id>]`.
- `corpus/wiki/mod-platforms.md`, `corpus/wiki/status.md`, `corpus/log.md`.

## Files you must NOT touch

`crates/core/src/mods/` and `crates/core/src/loader/` (call them), the rest of `crates/core/src/net/` (brief 02's),
`crates/core/src/modplatform/modrinth/mrpack.rs` and `updates.rs` (19, 23), every other screen, `LICENSE`, `README.md`.

## What to do

1. **API client.** The calls above, each with a fixture test of its query string (the facets array exactly, for a
   Quilt and a NeoForge 1.20.1 installation too), and a fixture test of the `version_files` and
   `version_files_update` bodies with each `HashAlgo`.
2. **Resolver.** `plan_install(installation, project, version) -> InstallPlan { add, already_there, switch_on }` and
   `run_install(plan)` as a job with progress ("Downloading 2 of 3 mods") and cancel.
3. **The screen.** "Find mods" on the Mods screen opens a search box over a result list for this installation ("Mods
   for Minecraft 1.21.1 with Fabric"). An installed mod's row says "Installed" instead of offering Install. Install
   shows the plan before anything downloads: "Install Sodium Extra 0.6.0 and what it needs?", each new mod with its
   version and size, then "Already installed: Fabric API", "Will be switched on: Indium". An installation without a
   loader shows "Add a loader to this installation to use mods." instead of search.
4. **Plain words** (all in `messages.rs`; errors use brief 01's kinds with this context, no new `ErrorKind`):
   - "Can't reach Modrinth. Check your connection and try again."
   - "No mods match \"<text>\" for Minecraft 1.21.1 with Fabric."
   - "Sodium Extra needs Sodium, which has no version for Minecraft 1.21.1 with Fabric."
   - "Iris doesn't work with OptiFabric, which this installation has. Remove OptiFabric first."
   - "Modrinth sent a damaged file for Sodium. Nothing was installed. Try again." (hash or size mismatch)
   - "Fabric API was already in the mods folder as fabric-api-custom.jar, so it was kept."
   - "Modrinth sent a file name Prism Rust won't write: <name>."
5. **Tests** (`wiremock`, no network): facets for each loader; empty query sorted by downloads; the version pick (release
   first, then beta); a dependency chain, a loop, a pinned version, a dependency with no fitting version, an installed
   `incompatible`; a present project at an older version skipped; a switched-off one switched on; a hash mismatch on the
   third file leaves `mods/` untouched; a failing second `add_file` removes the first jar again; cancel leaves no file; an ETag answered with 304 serves the cached search; the
   file names (`A: B.jar` saved as `A- B.jar`; `a/b.jar`, `..\a.jar`, `.a.jar`, `NUL.jar`, `com1.x.jar`, `a.zip` and
   `a.jar.` refused; `CONfig.jar` and `a..b.jar` kept). The files cache: a second download of the same file makes no request (`expect(0)`) and lands
   whole; a damaged cache entry is downloaded again; a cancelled download leaves no partial entry in the cache.

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass.
- [ ] `cargo test -p prism-rust-core -- --ignored live_modrinth_search`: searching "sodium" for Fabric 1.21.1 returns
      Sodium in the first page, and the request carried the User-Agent.
- [ ] Under WSLg, in a Fabric 1.21.1 installation, the dev CLI installs a mod whose chosen version lists a `required`
      dependency (find one through the API and name it in the outcome). A launch with `--offline` shows both mod ids
      in Fabric's mod list in `logs/latest.log`, then the title-screen line. Installing it again adds no file and says
      it is installed. Installing it into a second Fabric 1.21.1 installation sends no download request: the launcher
      log names the files cache for each file.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

In a dev build on the Windows PC: search and install a few mods for a Fabric installation, play, and say how finding
mods felt.

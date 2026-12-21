# Task 18: Mods from Modrinth

**Depends on:** brief 17, in `done/`.

**Builder:** Opus: dependency resolution and the duplicate checks decide whether the game starts after an install, and the API client is the one briefs 19 and 23 build on.

**Before you start:** run `brief-board guide`.

## Context

After brief 17 the Mods screen lists, switches and adds jars from files. This brief lets the player search Modrinth from
that screen, filtered to the installation's game version and loader, and install a mod with the mods it requires. It
also lays down the Modrinth API client that modpacks (19) and updates (23) use.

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
  `version_files` (hashes to versions) and `version_files_update` (for brief 23). List parameters are JSON arrays,
  URL-encoded. Parsing is lenient (serde defaults; unknown fields kept out of the way).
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
- All or nothing: every file downloads (SHA-512 and size checked, `use_files_cache` on in brief 02's engine) before any goes into
  `mods/`. Cancel or a failed download leaves `mods/` as it was.
- A file name from Modrinth must end in `.jar` and hold no `/`, `\` or `..`; otherwise the mod is refused.
- Changes are refused while the installation's game runs, as in brief 17.
- No icons in results (each would be a download and an image decoder for WebP): title, author, one-line description,
  downloads.

## Files you OWN

- `crates/core/src/modplatform/` (module root), `crates/core/src/modplatform/modrinth/` (module root, `api.rs`,
  `install.rs`; new), their tests, recorded fixtures under `crates/core/tests/fixtures/modrinth/` (a search answer, a
  project, its versions, a `version_files` answer), and their entries in `xtask/src/fixtures.rs`.
- `crates/core/src/endpoints.rs`: the Modrinth base, only if brief 02 left it out.
- `crates/app/src/screens/mods.rs` and its drawing in the toolkit glue (the "Find mods" view), this brief's sentences
  in `crates/app/src/messages.rs`.
- In `crates/cli/src/`: `mods search <installation> <text>` and `mods install <installation> <slug> [--version <id>]`.
- `corpus/wiki/mod-platforms.md`, `corpus/wiki/status.md`, `corpus/log.md`.

## Files you must NOT touch

`crates/core/src/mods/` and `crates/core/src/loader/` (call them), `crates/core/src/modplatform/modrinth/mrpack.rs` and
`updates.rs` (19, 23), every other screen, `LICENSE`, `README.md`.

## What to do

1. **API client.** The calls above, each with a fixture test of its query string (the facets array exactly, for a
   Quilt and a NeoForge 1.20.1 installation too).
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
   third file leaves `mods/` untouched; cancel leaves no file; an ETag answered with 304 serves the cached search; a bad
   file name refused.

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass.
- [ ] `cargo test -p prism-rust-core -- --ignored live_modrinth_search`: searching "sodium" for Fabric 1.21.1 returns
      Sodium in the first page, and the request carried the User-Agent.
- [ ] Under WSLg, in a Fabric 1.21.1 installation, the dev CLI installs a mod whose chosen version lists a `required`
      dependency (find one through the API and name it in the outcome). A launch with `--offline` shows both mod ids
      in Fabric's mod list in `logs/latest.log`, then the title-screen line. Installing it again adds no file and says
      it is installed.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

In a dev build on the Windows PC: search and install a few mods for a Fabric installation, play, and say how finding
mods felt.

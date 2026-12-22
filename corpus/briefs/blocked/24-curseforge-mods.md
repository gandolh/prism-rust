# Task 24: CurseForge mods

**Blocked by:** a CurseForge API key

**Depends on:** brief 18, in `done/`, and the CurseForge API key.

**Builder:** Opus: this is the first contact with a keyed service under terms that limit caching and forbid leaking the key, and files the author blocked must never be fetched by hand-built URLs.

**Before you start:** run `brief-board guide`.

## Context

After brief 18 a player installs mods from Modrinth. Many mods live only on CurseForge. This brief adds CurseForge to the same "Find mods" view of the Mods screen: search filtered to the installation, install with required dependencies, and detect what is already present by fingerprint. Some authors forbid launchers from downloading their files; those go through a manual-download list that brief 25 reuses. Until a key exists nothing here can be built or run against the real service, which is why the brief waits in `blocked/`.

Read [mod-platforms-curseforge.md](../../wiki/mod-platforms-curseforge.md) end to end (the spec for this brief: terms, ids, calls, null `downloadUrl`, the murmur2 code, traps), [mod-platforms.md](../../wiki/mod-platforms.md), [mod-files.md](../../wiki/mod-files.md) and [engineering.md](../../wiki/engineering.md). Briefs 16 to 18 define what this one calls: `accepted_mod_loaders()`, brief 17's `add_file` and `.disabled` handling, brief 18's resolver and all-or-nothing install. `log.md` may mark these pages unreviewed: correct what you find wrong.

Prism files, for concepts: `launcher/modplatform/flame/FlameAPI.cpp`, `FlameModIndex.cpp`, `launcher/ui/dialogs/BlockedModsDialog.cpp`, `launcher/net/ApiHeaderProxy.h`.

## Decisions

- The key is `option_env!("PRISM_RUST_CURSEFORGE_API_KEY")`, read at build time. Absent, CurseForge does not appear in the app or the CLI (no greyed entry). The key is never logged, printed, put in an error chain, a "Details" toggle or a URL; one test greps the tracing output and an error's `Debug` text for a fake key.
- The key goes in the `x-api-key` header to `api.curseforge.com` and to the download host only (as Prism does). A 401 from the download host reads "key missing or revoked", not "corrupt file". No proxy of ours.
- Answers are not kept beyond the running session (CurseForge's terms): in memory only, no ETag cache on disk, no `meta/` entries. Fingerprint lookups also live in memory only. Downloaded jars are mods the player asked for and may use brief 18's files cache.
- Search: `GET /v1/mods/search` with `gameId=432`, `classId=6`, `gameVersion` the installation's game version, `modLoaderType` from the installation's loader (Fabric 4, Quilt 5, Forge 1, NeoForge 6; a Quilt installation also tries 4, as `accepted_mod_loaders()` says), `pageSize=50`. An empty query sorts by downloads, a typed one by relevance after 300 ms without typing.
- Install: the newest release file whose `gameVersions` holds the game version and the loader name (beta, then alpha, labelled), `dependencies` with `relationType` 3 (required) resolved recursively with a visited set by mod id and depth 8; 5 (incompatible) refuses; 1 (embedded), 2 (optional), 4 (tool) and 6 (include) are ignored. Hash from `hashes` (SHA-1) checked with the size. Same all-or-nothing rule and `add_file` path as brief 18, and the same `safe_file_name` for CurseForge's `fileName` (brief 25 passes `.zip` as well, for resource packs and shaders).
- Present mods: fingerprint every jar in `mods/` (murmur2 as the wiki's code, behind `cf_fingerprint`, checked against 1781245820 for the Prism test jar), off the UI thread, and send one `POST /v1/fingerprints/432` (values as JSON strings). A mod with any file present is skipped.
- A file whose `downloadUrl` is null is never fetched by a hand-built CDN URL. First `POST /v2/version_files` on Modrinth with the file's SHA-1 (brief 18's `version_files(hashes, HashAlgo::Sha1)`); a hit installs from Modrinth. Otherwise it goes on the manual-download list: file name, a link to `<project websiteUrl>/download/<fileId>`, expected SHA-1.
- The manual-download list is a core type, `ManualList`, built so brief 25 reuses it. "Check again" and opening the list scan the player's Downloads folder (the `dirs` crate's download folder), hash files whose size equals an expected size, move each fingerprint-or-SHA-1 match into place through a temp file in the target folder, and tick it off. No background watcher. A file not found leaves the list as it was.
- Updates from CurseForge are out of scope: brief 23 covers Modrinth only. The Mods screen's "Check for updates" ignores CurseForge files.

## Files you OWN

- The `mod curseforge;` line in brief 18's `crates/core/src/modplatform/mod.rs` (architecture.md: a brief registers its own modules)
- `crates/core/src/modplatform/curseforge/` (`mod.rs`, `api.rs`, `murmur2.rs`, `install.rs`, `manual.rs`; new), its tests, fixtures under `crates/core/tests/fixtures/curseforge/` (hand-written from the wiki's shapes and, once the key works, recorded answers with every id and key stripped)
- `crates/core/src/endpoints.rs`: CurseForge's API and CDN hosts, only if brief 02 left them out; `crates/core/src/build_info.rs`: the key accessor, never a getter that returns the key for display
- `crates/app/src/screens/mods.rs` and its drawing in the toolkit glue (a source switch "Modrinth / CurseForge", the manual-download list), this brief's sentences in `crates/app/src/messages.rs`
- In `crates/cli/src/`: `mods search --source curseforge`, `mods install --source curseforge`, `mods manual <installation>`
- `corpus/wiki/mod-platforms-curseforge.md` (corrections from the live calls), `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

`crates/core/src/modplatform/modrinth/` beyond calling it, `crates/core/src/mods/`, `crates/core/src/loader/` and `crates/core/src/installation/` (call them), every other screen, `LICENSE`, `README.md`.

## What to do

1. `murmur2.rs` with the wiki's function, its test vector, and an empty input, 1, 2, 3 and 5 bytes.
2. `api.rs`: typed `search`, `mod_files`, `files` (bulk), `mods` (bulk), `fingerprints`; answers wrapped in `{"data": ...}`, parsed leniently, `downloadUrl` an `Option`. Pagination stops at `index + pageSize` 10,000.
3. `install.rs`: resolve, skip what is present, split into downloadable, Modrinth-by-hash and manual; install the first two all-or-nothing, return the manual list.
4. `manual.rs`: `ManualList`, `check_downloads(dir)`, moving matches. The player may close the list; files placed so far stay.
5. The view and the list, in plain words:
   - No key in this build: nothing shown. Key refused (403): "CurseForge didn't accept this build of Prism Rust. Modrinth still works."
   - "<N> files must be downloaded in your browser. Open each link, save the file, then press Check again." Row: file name, "Open page", "Waiting" or "Found".
   - Offline: "Can't reach CurseForge. Check your connection."
6. Tests with `wiremock`: search filters in the query string; a dependency chain and a cycle; an incompatible dependency; a null `downloadUrl` with a Modrinth hit and without; a fingerprint answer skipping a present mod; the manual list matching a file dropped in a temp "Downloads" folder (and not matching a wrong one); the key absent from logs and errors; no CurseForge answer written to disk.

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass.
- [ ] With the real key in the environment (checked with `test -n`, never echoed): `prism-rust-cli mods search --source curseforge` returns results for a Fabric 1.21.1 installation, and `mods install` puts a popular mod plus its required dependency in `mods/`; a launch with `--offline` reaches the title screen by brief 07's log check.
- [ ] A real mod whose file has a null `downloadUrl` ends on the manual list (name it in the outcome); after saving it from the browser into Downloads, "Check again" moves it into `mods/`. If no such mod is found, say so.
- [ ] The key never reaches the session's output: `strings` on the built CLI piped to `grep -cF -- "$PRISM_RUST_CURSEFORGE_API_KEY"` counts it only in the build-time constant, and `grep -rlF -- "$PRISM_RUST_CURSEFORGE_API_KEY"` over the launcher's log folder and the data folder lists no file. Only counts and file names are printed, never a match.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

Export the key before the builder session. In a dev build on the Windows PC, install a CurseForge mod, then one from the manual list through the browser, and say how it felt.

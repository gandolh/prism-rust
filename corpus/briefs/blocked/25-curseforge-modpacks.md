# Task 25: CurseForge modpacks

**Blocked by:** a CurseForge API key

**Depends on:** briefs 19 and 24, in `done/`, and the CurseForge API key.

**Builder:** Opus: a pack zip is an untrusted archive, and its install must leave nothing behind when it fails or is cancelled.

**Before you start:** run `brief-board guide`.

## Context

Brief 19 installs Modrinth packs as new installations; brief 24 added CurseForge mods and the manual-download list. This brief installs a CurseForge pack zip (`manifest.json` and `overrides/`) the same way: from the browser or from a file, as a new installation, ready for Play. Like brief 19, it keeps no pack record.

Read [mod-platforms-curseforge.md](../../wiki/mod-platforms-curseforge.md) ("Modrinth modpacks: manifest.json" and the traps), brief 19 (`corpus/briefs/todo/19-modrinth-modpacks.md`, the staging, path rules and `PackPlan` shape to follow) and [engineering.md](../../wiki/engineering.md) (zip-slip). Prism files, for concepts: `launcher/modplatform/flame/FlameInstanceCreationTask.cpp`, `PackManifest.cpp`, `launcher/ui/dialogs/BlockedModsDialog.cpp`.

## Decisions

- Same safety as brief 19, reused through its code: path rules for every override entry (reject absolute, `\`, `:`, empty, `.`, `..`, Windows device names; the joined path must stay in the game folder; `enclosed_name()`; symlink entries skipped), the 8 GiB uncompressed limit, staging in a `.`-prefixed folder under `installations/` renamed to the generated id with `installation.toml` written last, cleanup on cancel or failure and of a crash leftover at the next start. Name: the manifest's `name` with " (2)" when taken; memory the default.
- `manifest.json` must have `manifestType` `minecraftModpack` and `manifestVersion` 1; anything else: "This file isn't a CurseForge modpack Prism Rust can read."
- Loader: `minecraft.modLoaders[]`, the entry with `primary: true` (else the only one), id split at the first `-` into `forge`, `neoforge`, `fabric`, `quilt` and the version; a NeoForge version loses a leading `<game>-`; the game version loses trailing dots. An unknown loader name refuses the pack and names it. No loader entry means vanilla.
- A loader this build can't install stops before any download and before any folder is made, by brief 16's `loader::support(kind, Side::Client, game)` only: "This modpack needs Forge for Minecraft 1.12.2, which this version of Prism Rust can't install yet." (same sentence as brief 19).
- Files: one `POST /v1/mods/files` for all file ids, one `POST /v1/mods` for their projects (brief 24's `api.rs`), each file placed by its project's class: mods to `mods/`, resource packs (12) to `resourcepacks/`, shaders (6552) to `shaderpacks/`, data packs (6945) and worlds (17) are not placed; they are listed in the result as skipped. `required: false` entries are listed unticked before anything downloads.
- Downloads use brief 24's rules unchanged: SHA-1 and size checked, a null `downloadUrl` tries Modrinth by hash then the manual-download list (`ManualList`). The install waits for the list to be empty or cancelled, so nothing is half installed; cancelling the list cancels the install. Files already found are kept in the files cache, so the next try is shorter.
- Overrides: the folder named by `overrides` (default `overrides`) extracted into the game folder after the mods. `recommendedRam` is shown as a hint when it exceeds the default; the installation's memory is not changed.
- `serverPackFileId` is ignored, here and in brief 27: a CurseForge pack reaches a server by installing it as an installation here, then making a server from that installation (brief 27).
- The browser lists CurseForge modpacks (`classId=4471`, game version filter optional, 50 a page); a pack's files are filtered to a Minecraft version and loader the player picks. CurseForge answers are not kept beyond the session (brief 24).
- No key in this build: the CurseForge source on "Add a modpack" is absent, and opening a CurseForge zip says "This modpack needs CurseForge, which this build of Prism Rust doesn't have." (reading a pack needs the API to turn file ids into files).

## Files you OWN

- The `mod pack;` line in brief 24's `crates/core/src/modplatform/curseforge/mod.rs` (architecture.md: a brief registers its own modules)
- `crates/core/src/modplatform/curseforge/pack.rs` (new), its tests, fixtures under `crates/core/tests/fixtures/curseforge/` (a manifest, a files answer); test pack zips are built in the tests
- `crates/app/src/screens/modpacks.rs` (CurseForge tab and the manual-download list reuse), its drawing in the toolkit glue, this brief's sentences in `crates/app/src/messages.rs`
- In `crates/cli/src/`: `modpack search --source curseforge`, `modpack install --source curseforge <slug>`, `modpack open <zip>` (detects the format)
- `corpus/wiki/mod-platforms-curseforge.md`, `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

`crates/core/src/modplatform/modrinth/` (call brief 19's path checks; if they are private, make them `pub(crate)` there with the smallest edit and say so in the outcome), `crates/core/src/loader/`, `crates/core/src/installation/`, `crates/core/src/mods/`, brief 24's files beyond calling them, `LICENSE`, `README.md`.

## What to do

1. `read_manifest(file) -> CfManifest` with every check above; `plan(manifest, support) -> CfPlan` with no network (the support check is passed in, as in brief 19).
2. `install(plan, choices)` as a job: "Looking up files", "Downloading mods (12 of 140)", "Waiting for files from CurseForge's site", "Copying the modpack's files"; cancel at any point.
3. The screen: a CurseForge source on "Add a modpack", versions, optional files, the manual-download list from brief 24, then the new installation selected on Play.
4. Plain words, besides brief 19's:
   - "This modpack needs something called \"<name>\", which Prism Rust doesn't know."
   - "These files can't be downloaded by Prism Rust. Open each page, save the file, then press Check again."
   - "<N> files weren't placed because Prism Rust doesn't install worlds or data packs."
5. Tests (a zip built in the test, `wiremock` for the API): a good Fabric pack with files, overrides and one optional; the loader id forms (`forge-47.4.32`, `neoforge-1.20.1-47.1.106`, `fabric-0.16.10`, `quilt-0.27.0`); each rejected path; a pack with an unknown loader; `NotYet` with an injected table stopping before any request; a null `downloadUrl` resolved by a Modrinth hit and by the manual list (a file dropped into a temp Downloads folder); cancel during the manual list leaving no staging folder and no installation.

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass.
- [ ] With the real key: `prism-rust-cli modpack install --source curseforge <slug>` installs a small popular Fabric 1.21.1 pack with no renderer replacement (no Sodium, Iris or Embeddium: WSLg gives only GL 4.2 through Mesa), named in the outcome; a launch with `--offline` reaches the title screen and the Fabric mod list in `logs/latest.log` counts the pack's client jars.
- [ ] A pack with a null `downloadUrl` file ends on the manual list; after the browser downloads, "Check again" completes the install. Name the pack, or say none was found.
- [ ] A pack for a loader still answering `NotYet` stops with the message above, with no folder made; the injected-table test stands in when none does, and the outcome says so.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

With the key exported, install a CurseForge pack from the browser and one from a zip in a dev build on the Windows PC, play each, and say how it felt.

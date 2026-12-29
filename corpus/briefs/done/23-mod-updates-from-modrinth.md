# Task 23: Mod updates from Modrinth

**Depends on:** brief 19, in `done/`.

**Builder:** Sonnet: narrow work on brief 18's API client and resolver and brief 17's folder code, with the file-swap rules set below.

**Before you start:** run `brief-board guide`.

## Context

After briefs 17 to 19 a player has mods from Modrinth, from files and from packs, and no way to update them. This brief
finds updates by file hash, with no stored records, and lets the player update one mod or all of them from the Mods
screen. Mods Modrinth doesn't know are simply not updatable.

Read [mod-platforms.md](../../wiki/mod-platforms.md) ("Updates by file hash", traps 2 and 6),
[mod-files.md](../../wiki/mod-files.md) (`.disabled`, duplicates) and [engineering.md](../../wiki/engineering.md) (file
locks, temp files in the destination folder). `log.md` marks these pages unreviewed: correct what you find wrong.

Prism file, for concepts: `launcher/modplatform/modrinth/ModrinthCheckUpdate.cpp` (the hash lookup and how it picks).

## Decisions

- No stored records (no `.pw.toml`, [overview.md](../../wiki/overview.md)): hash every jar in `mods/`, switched off
  ones included, with SHA-512 off the UI thread, reusing brief 17's (name, size, mtime) cache. Always send
  `HashAlgo::Sha512` through brief 18's calls (mod-platforms.md, trap 2).
- Two kinds of request, all through brief 18's client: one `version_files` (what each file is now: project, version,
  `version_type`, `date_published`), then `version_files_update` with `loaders` from brief 16's
  `accepted_mod_loaders()`, `game_versions` `[<game>]` and `version_types` by channel, once per channel present: a mod
  installed from a release asks for releases; from a beta, release and beta; from an alpha, all three. At most four
  requests for any folder.
- An update is an answered version with another id and a later `date_published` than the installed one. Never offer
  an older file.
- Checks run when the player presses "Check for updates", never on their own (no background work). The answer holds
  until the folder changes.
- Updating one mod: the new file downloads (SHA-512 and size checked) through brief 18's files cache (`use_files_cache`), then goes into
  `mods/` through a temp file in `mods/` and a rename, under Modrinth's new file name (through brief 18's
  `safe_file_name`) plus `.disabled` if the old one was switched off; then the old file is deleted. Same name: the rename replaces it in one step. If the old file can't
  be deleted (in use, after brief 17's retries), the new one is deleted and the old one stays. The old file is never
  removed before the new one is verified and in place, so there is never zero or two copies after a step.
- New `required` dependencies of the new version go through brief 18's resolver: listed in the confirmation and
  installed in the same job.
- "Update all" is one job; each mod is swapped on its own, a failure doesn't undo the others, and the result counts both.
- Pack-pinned mods (mod-platforms.md, trap 6): with no pack record ([architecture.md](../../wiki/architecture.md)), the
  launcher can't tell which mods a pack pinned. Instead, "Update all" always says "If this installation came from a
  modpack, updating its mods can break it." Correct trap 6 on that page to say so.
- Files whose hash Modrinth doesn't know get no update control and no label.
- Every change is refused while the installation's game runs, as in brief 17.

## Files you OWN

- The `mod updates;` line in brief 18's `crates/core/src/modplatform/modrinth/mod.rs` (architecture.md: a brief
  registers its own modules).
- `crates/core/src/modplatform/modrinth/updates.rs` (new), its tests, a recorded `POST /version_files/update` answer under
  `crates/core/tests/fixtures/modrinth/` and its entry in `xtask/src/fixtures.rs`.
- `crates/app/src/screens/mods.rs` and its drawing in the toolkit glue (the update controls), this brief's sentences
  in `crates/app/src/messages.rs`.
- In `crates/cli/src/`: `mods updates <installation>` and `mods update <installation> <file>|--all`.
- `corpus/wiki/mod-platforms.md`, `corpus/wiki/status.md`, `corpus/log.md`.

## Files you must NOT touch

`crates/core/src/modplatform/modrinth/api.rs`, `install.rs` and `mrpack.rs` (call them), `crates/core/src/mods/` (call
it), `crates/core/src/loader/`, every other screen, `LICENSE`, `README.md`.

## What to do

1. **`updates.rs`.** `check(installation) -> Vec<Update { file, mod_name, from_version, to_version, new_deps }>` and
   `apply(installation, updates)` as a job with progress ("Updating 3 of 12 mods") and cancel (a mod mid-swap
   finishes or rolls back; none is left half done).
2. **The screen.** "Check for updates" on the Mods screen. Rows with an update show "0.5.8 → 0.6.1" and Update; the top
   shows "Update all (12)". The confirmation lists each mod, from and to, and any new mod it needs.
3. **Plain words** (all in `messages.rs`; errors use brief 01's kinds with this context, no new `ErrorKind`):
   - "Everything is up to date." / "12 updates found. 30 mods aren't from Modrinth, so they can't be checked."
   - "Updated 11 mods. Sodium couldn't be updated: its file is in use. Close Minecraft and try again."
   - "If this installation came from a modpack, updating its mods can break it."
   - "Modrinth sent a damaged file for Sodium. The old version is still in place."
   - "Can't reach Modrinth. Check your connection and try again."
4. **Tests** (`wiremock`, files built in tests): the request bodies (SHA-512, loaders for a Quilt installation, channel
   groups); an answer older than the installed version ignored; an unknown hash ignored; a same-name swap; a new-name
   swap; a switched-off mod updated and still off; an old file that can't be deleted (the swap takes its file remover as a
   parameter, and the test injects one that fails) leaving the old file only and the new one removed; a damaged download leaving the old file only; a new required dependency installed; update all
   with one failure.

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass.
- [ ] Under WSLg, in a Fabric 1.21.1 installation, the dev CLI downloads an older Modrinth version of a real mod (an
      older Fabric API build for 1.21.1, by its version id) into `mods/`; `mods updates` lists it with the newest
      version; `mods update --all` swaps it; the new file's SHA-512 equals Modrinth's and the old file is gone. A launch
      with `--offline` shows the new version in Fabric's mod list in `logs/latest.log`, then the title-screen line.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

In a dev build on the Windows PC: check for updates in an installation with a few Modrinth mods, update one and then
all, play, and say how it felt.

## Outcome (2026-12-29)

Built as asked: `updates.rs` in core, the update controls on the Mods screen, and `mods updates` and `mods update` in the dev CLI.
Nobody has used it in a real window yet; that is the owner's step.

| Acceptance | |
|---|---|
| The tests above exist and pass | yes. New: 15 in core, one more refusal in the whole start with a script in Java's place, one of the dev CLI's commands, 7 of the screen's state, 4 of the sentences and 3 of the window |
| `cargo xtask check` | not run. In its place: `cargo fmt --all -- --check`, clippy with `-D warnings` over the four crates and once more for the app with `dev-offline`, and the tests of core, the app and the dev CLI once. One of core's 386 failed there, a new line that compared the order in which Modrinth lists dependencies; it was mended, and core's Modrinth tests and clippy passed after that. Not run: `cargo deny check` (no dependency changed), xtask's own tests, anything on Windows |
| A real mod updated from the dev CLI | yes, on Linux, the lines are below |
| A launch that shows the new version in `logs/latest.log` | not run. To see it: `prism-rust-cli launch --installation <id> --offline <name>` after `mods update <id> --all` |
| The corpus lint passes | yes |

**Seen for real**, with Modrinth's own answers, in a Fabric 1.21.1 installation of which only the settings file was there:

```text
mods install <id> fabric-api --version Mys3P7lK
Added fabric-api-0.116.17+1.21.1.jar.
mods updates <id>
Fabric API  0.116.17+1.21.1 → 0.116.19+1.21.1  fabric-api-0.116.17+1.21.1.jar
mods update <id> --all
If this installation came from a modpack, updating its mods can break it.
To update: Fabric API  0.116.17+1.21.1 → 0.116.19+1.21.1  fabric-api-0.116.17+1.21.1.jar
Updated: fabric-api-0.116.17+1.21.1.jar is fabric-api-0.116.19+1.21.1.jar now.
```

The new file was then alone in `mods/`, and its SHA-512 (`f63299c1af20...`) is the one Modrinth lists for 0.116.19. Nothing else was
written in the installation.

The screen was drawn into memory and looked at there, at 1280 x 720 and 960 x 600. In the small window a long pair of versions
("mc1.21.1-3.0.7+fabric → mc1.21.1-4.0.0+fabric") is cut at its end in the row; the question has it whole.

**What later briefs call** (`prism_rust_core::modplatform::modrinth`):

```rust
ModUpdater::new(Arc<ModInstaller>, Arc<ModStore>)                 // holds nothing of its own; it can be made each time
    .check(&Installation) -> Checked { updates, known, unknown }  // the last two count files
    .apply(Installation, Vec<Update>, DownloadOptions, &Handle) -> JobHandle<Updated>
Update { file, mod_name, from_version, new: PlannedMod, new_deps, switch_on }      .to_version()
Updated { updated: Vec<Updating { old, new }>, failed: Vec<NotUpdated { file, mod_name, error }>, added, stopped }
```

The job's progress counts mods. `stopped` says why it ended early (a cancel, no network, a full disk, a game that runs) when some
mods were done by then; when none was, the job itself fails with it. Nobody else may change the folder while it runs: `ModStore`'s
turn is private to it, so the app and the dev CLI keep other changes out.

**Different from the brief:**

- An answer holds for each mod until its own file changes, not for the whole list until anything does. Otherwise one update would
  hide all the others. The sentence above the list goes with the first change.
- `Update` has the whole new file in place of `to_version`, which is a method. It also names mods that the new version needs and that are
  there but off; the question says that they will be switched on.
- "New" dependencies are those that the installed version didn't need. One that it needed already isn't looked for again, so a copy
  Modrinth doesn't know stays as it is.
- When an update needs a new mod, the installer's own requests come on top of the four.
- An update that needs a mod Modrinth has nothing of for the installation isn't offered. Only the log says so.
- When the new file's name is another file's, on or off, that mod isn't updated, and the message names both.
- If neither the old file nor the new one can be deleted, both are there, and the message says which to remove.
- One mod's Update asks too, without the sentence about modpacks. The page has a Cancel while mods are updated.
- Sentences the brief doesn't have: "Checking for updates", "Updated 1 mod.", what is added and switched on, and the forms for one mod.
- `version-files-update.json` was recorded with one request of the same form, not by running `cargo xtask fixtures`, which records
  Mojang's and the loaders' answers again too. The entry in `xtask/src/fixtures.rs` was compiled and not run.
- `install.rs` was to be called only, and picking a version's file is private there, so `updates.rs` has a copy of those lines.

**Left as it is:** what a new version says it is `incompatible` with isn't looked at.

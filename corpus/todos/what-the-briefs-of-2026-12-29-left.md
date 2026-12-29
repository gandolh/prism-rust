---
title: What the briefs of 2026-12-29 left
created: 2026-12-29
status: open
---

# What the briefs of 2026-12-29 left

Briefs 17, 18, 20, 31 and 32 were built on 2026-12-29. Their builders noticed these beside their own work and left
them. Each is as the builder reported it; the named lines were read again that day.

## Mods

- **What a switched-off mod needs isn't looked up** when an install from Modrinth switches it on again (brief 18).
- **An installed mod's own `incompatible` list isn't read** before another mod is installed beside it (brief 18).
- **Quilted Fabric API and Fabric API count as two mods,** so an installation can get both (brief 18).
- **The verify index gains a line for each temporary path of an install** (brief 18).
- **The empty Mods page doesn't mention "Find mods"** (brief 18). A change of words on a screen, so it is drawn first.
- **Mods in subfolders of `mods/` and `.zip` mods aren't listed,** though old Forge loads both (brief 17). Briefs 21
  and 22 may want them.
- **"Edit it to add Fabric or Quilt"** leaves out Forge and NeoForge (`crates/app/src/messages.rs`, `MODS_NEED_A_LOADER`,
  brief 31). A change of words on a screen too.

## Installing and starting

- **Two installs of one Java at once can fail.** Both write `<platform>.new` beside the runtime and rename it
  (`crates/core/src/java/mod.rs`, the `new: beside(".new")` paths), so the second rename can find nothing (brief 20).
- **Forge and NeoForge for 1.20.1 share nine profile ids** (brief 20). Nothing failed in the four real installs; the
  line is here so that a later clash has a first place to look.
- **`CLEARED_VARIABLES` in `crates/core/src/launch/args.rs` lacks `JDK_JAVA_OPTIONS`,** which Java 9 and newer read
  (brief 31).
- **A new game folder's welcome page seems to hold a join.** 1.21.1 started with `--join` never connected in about five
  minutes, and did once `options.txt` had `onboardAccessibility:false` (brief 32). Inferred from one try, not proven.

## Servers and documents

- **The dev CLI's `server list` doesn't say whether a server runs** (brief 32).
- **`docs/architecture.md` names only Fabric and Quilt** in its drawing and its first step (brief 31).

## Tests

- **The list of running games is one for the whole program and goes by installation id** (`RUNNING` in
  `crates/core/src/launch/mod.rs`; the servers' list in `crates/core/src/server/process.rs` is the same). A launcher
  has one data folder, so that is right for a person. The app's tests share one program and the ids `00000001` and
  `00000002`, so while one test's game runs, another test's delete of the same id is refused with "The game is
  running". It failed two full checks on 2026-12-29. The two delete tests have ids of their own since then
  (`TO_DELETE` in `crates/app/src/app/tests.rs`); a test that changes mods or deletes a server beside a running one
  could meet the same. Going by the data folder and the id would end it for all of them.

## What to do then

Read each again in the code, then file briefs for the ones that hold. The two word changes wait for a drawing.

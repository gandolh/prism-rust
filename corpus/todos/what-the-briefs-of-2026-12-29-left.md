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

## From briefs 29 and 23

Read in the code by their builders; none was tried against a real server or a started game.

- **An operator picked in the new-server form is not in the Operators tab until the first start.** `pending_op`
  (`crates/core/src/server/model.rs`) is written into `ops.json` only then, and the Players panel reads the file.
- **What an operator changes from the game's chat shows only when the Players panel is opened again.** Nothing reads
  the lists while the panel is open.
- **Before 1.13 `list` is said to print the names on a second line,** so the Online tab would show the count without
  the names there. The pre-1.13 words in `crates/core/src/server/players.rs` are from memory and marked so in
  [servers.md](../wiki/servers.md); a real old server's console would settle both.
- **A window test that waits in vain says only "no message came"** (`receive` in `crates/app/src/app/tests.rs`). What
  the app was showing at that moment would have named the cause of the race mended with brief 29 at once.
- **`docs/getting-started.md`, the dev CLI's table, has no row for `mods updates`, `mods update` or `modpack`.**
- **A new version's `incompatible` list is not checked against the installed mods** when an update is offered
  (`crates/core/src/modplatform/modrinth/updates.rs`). Modrinth's own data on it is thin, so this may stay.
- **`to_download` in `updates.rs` repeats about 25 lines that are private in `install.rs`.** One shared function would
  do for both.

## From brief 22

- **`loaders install` prints a log path that doesn't exist when no program ran** (`crates/cli/src/messages.rs:125`,
  `installed.log`). Old Forge runs no processor, so every install of 1.7.10 to 1.12.2 names a file nobody wrote.
- **Every start of old Forge reads its libraries again to compare checksums**, about 28 MB by the builder's estimate
  (`check` in `crates/core/src/loader/forge/legacy.rs`). A record of size and time per file, as the vanilla libraries
  have, would spare it; measure a start first.
- **The `mcp_config` zip of late 1.12.2 is downloaded although Forge's own installer leaves it out** when there are no
  processors. It is 421 kB, and the condition in `Libraries::put` can go with it; removing the condition alone leaves
  `side` unread, which clippy refuses.
- **Which `scala-continuations` old FML wants is not known:** the old lists say `1.0.2` and build 2859's says
  `1.0.2_mc`, and each is followed. The first real start settles it.
- **`.disabled` on old Forge is still unverified** in [mod-files.md](../wiki/mod-files.md): put a small mod for 1.12.2
  into `mods/`, start, rename it to `<name>.jar.disabled`, and start again.

## From brief 27

- **Every new server downloads the game's server jar again,** 52 MB for 1.21.1. It isn't taken from a cache, as the
  game's own files are. Two servers of one version cost two downloads.
- **No Fabric or Quilt server has been started.** Brief 27's two commands, `server create` with a loader and
  `server start --until-eula`, are in its outcome and are the owner's to run.
- **With Modrinth out of reach no server is made from an installation,** because Modrinth says which mods run on a
  server. A mod's own jar says it for Fabric and Quilt; for a Forge jar `said_by_jar` in
  `crates/core/src/server/mods.rs` says nothing, so briefs 28 and 33 copy such a mod and name it as unsure.
- **The free-memory rule never goes under 2048 MB,** so on a full machine a server can get more than what is free
  after the game's share.
- **A modpack can't bring `eula.txt`, operators, a whitelist or bans,** nor turn `online-mode` off or rcon on. That is
  on purpose and is in brief 27's outcome; here so that a person who misses them finds the reason.

## What to do then

Read each again in the code, then file briefs for the ones that hold. The two word changes wait for a drawing.

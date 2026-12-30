---
title: What the briefs of 2026-12-30 left
created: 2026-12-31
status: open
---

# What the briefs of 2026-12-30 left

Briefs 28, 33 and 34 were built on 2026-12-30: servers with Forge and NeoForge, and the message about the mod that stops
one. Their outcomes have the commands for the real servers, which couldn't be reached that day. These were noticed beside
the work.

- **The gate stops at cargo-deny, for a reason older than the three briefs.** It names zbus 5.19.1 (RUSTSEC-2026-0740) and
  zvariant 5.15.1 (RUSTSEC-2026-0741). In a scratch copy, `cargo update -p zbus -p zvariant` took 5.19.2 and 5.15.2 and
  cargo-deny passed. The app has to be built and run once with them, because the keyring goes through zbus on Linux.
- **Two tests of the dev CLI can't run side by side.** `ctrl_c_stops_the_server_and_not_this_program` sends its Ctrl-C to
  every test in the process, and `stop_after_closes_the_game_and_then_the_server` then fails: in 15 of 15 runs on a
  computer with two cores. With `RUST_TEST_THREADS=1` both pass.
- **A server that crashes while loading and ends with code 0 names no mod.** `is_the_mods` in
  `crates/core/src/server/process.rs` asks for an exit that isn't normal. Whether a real loader ever ends that way isn't
  known; step 6 of brief 34's outcome looks at the exit code.

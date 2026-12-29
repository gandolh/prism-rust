---
title: A Java crash file may hold the access token
created: 2026-12-28
status: promoted
---

# A Java crash file may hold the access token

Promoted to [task 37](../briefs/todo/37-a-crash-file-we-open-holds-no-token.md) on 2026-12-29.

When the JVM itself crashes it writes `hs_err_pid<number>.log` into the game folder, and that file lists the command line the
JVM was started with. The access token is on that line. Our own files mask the token (the launch log, the game's output);
this one is Java's and is written past them. Noticed while brief 14 was built, read in the code, not tried.

## Context

- `crates/core/src/crash.rs` can hand that file back as the crash file, so the screen of brief 11 offers to open it.
  Opening it on the player's own PC is fine. A later button that copies or shares it would give the token away.
- From memory, not checked: some old game versions write the session id into their own `logs/latest.log`.
- An access token is good for a day at most, and no real account can sign in before brief 15.

## What to do then

Try it once with a made-up token (`kill -SEGV` on the game's JVM gives the file). If the token is in it: mask it in a copy
before anything of ours shows, copies or sends the file, and never change Java's own file. Decide with brief 15, before a
real token exists.

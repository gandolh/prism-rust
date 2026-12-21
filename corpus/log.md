# Log

## [2026-12-21] resume | Paused at 14:13 by the owner, mid brief-writing; claims below may have moved on: check them before acting

- **Done:** repo, README and LICENSE (GPL-3.0-only, Prism's text); corpus skeleton; owner calls: product name
  "Prism Rust", friends outside the home network left for later (blocked todo). Spine pages written: overview,
  decisions, glossary, status (the 27-brief roadmap), open-questions, architecture. Research pages finished and
  spot-checked: engineering, ui-toolkit, launching, java-runtime, sign-in.
- **Unreviewed:** mod-loaders, mod-loaders-forge, mod-loaders-forge-legacy, mod-platforms, mod-platforms-curseforge
  and mod-files came from a research run stopped at the pause, part-way through corrections to the CurseForge page.
  Re-check them before a brief rests on them.
- **Not started:** servers.md and prism-reference.md (their research run was stopped); the review of the spine
  against the owner's request (stopped); every brief file (none written yet).
- **Working tree:** one commit before this checkpoint (README and LICENSE); this checkpoint commits the rest. No
  push yet; the remote is empty.
- **Checks:** `bash corpus/lint.sh` fails only on routing.md's link to the missing prism-reference.md, plus
  warnings for paths that are prose.
- **Next:** finish servers and prism-reference, review the spine, write the 27 briefs in three batches, review
  them, then push and sync the board. The owner says when to resume.

## [2026-12-21] decision | The plan reworked after its review: offline in dev builds, 30 briefs

A reviewer read the plan against the owner's request. Changes: the app gets an offline profile in dev
builds (cargo feature `dev-offline`, never in a release) so the window plays before Mojang approves
sign-in ([decisions.md](wiki/decisions.md), revisited); Windows builds move to brief 04; milestone 1
covers 1.13 and newer, 1.7.10 to 1.12.2 gets brief 12, older versions are left out; sign-in, Forge and
modded servers are split; joining your own server merges into the vanilla-server brief; per-mod
metadata files and modpack updates are left out; the toolkit spike is trimmed to what runs here and
gets its picking rule ([ui-toolkit.md](wiki/ui-toolkit.md)); the User-Agent commits no account name.
The roadmap is now 30 briefs ([status.md](wiki/status.md)).

## [2026-12-21] todo | Briefs 01 to 30 written

Thirty briefs filed in the order of [status.md](wiki/status.md): 01 to 14, 16 to 23 and 26 to 30 in
`briefs/todo/`; 15 (waits on Mojang's approval of the Azure app), 24 and 25 (wait on a CurseForge API
key) in `briefs/blocked/`. Milestone 1 (01 to 07) ends with vanilla playable from one dev CLI command;
brief 09 adds the window. The server research gained the Log4Shell fixes old vanilla servers need
([servers.md](wiki/servers.md)). Two reviewers read the briefs next.

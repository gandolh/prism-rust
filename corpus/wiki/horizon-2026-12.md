---
summary: What Prism Rust can take from Horizon (horizon-rust/horizon), a Minecraft rewrite in Rust that ships its own launcher for real Java Edition, read 2026-12-22 at commit cfe1c60. No new feature is worth adding; the value is in its bug reports. Eight details for unbuilt briefs (Windows file names from Modrinth, Smart App Control, a full Credential Manager, Xbox codes, the rotated refresh token, one bad setting, eula.txt, the sign-in wait before Play), one small fix in the data lock (reproduced), and one question for the toolkit choice (screen readers). Read before building briefs 08, 10, 13, 14, 18, 19, 26, 30 or 35.
updated: 2026-12-22
---

# Horizon's launcher, and what to take from it

We learned that Horizon's launcher already met, with many players, a set of small failures our unbuilt briefs don't mention. You should add those details to the briefs before they are built, fix the data lock, and add no feature.

Horizon is Minecraft: Java Edition rewritten in Rust. Beside the game it ships a launcher, also in Rust, that installs and starts the real Java game with Fabric, Quilt, Forge and NeoForge, adds Modrinth mods, signs in with Microsoft and hosts servers. That launcher is what this page compares with ours. How it was read: [horizon-2026-12-sources.md](horizon-2026-12-sources.md).

The code is LGPL-3.0-or-later, and its own notices list parts it had to remove for wrong licensing. Take the ideas and write our own code.

## Take: details for unbuilt briefs

Most valuable first. None of these is in a brief yet.

| # | What happens | What to add | Brief |
|---|---|---|---|
| 1 | Modrinth serves file names with a `:` ("Yet Another Bingo: Ultimate-3.0.0.mrpack", checked live). Windows reserves `:` and reads what follows it as the name of a stream inside the file, so the mod wouldn't land under its name. Brief 18 refuses only `/`, `\` and `..` | Turn `: * ? " < > \|` into `-`; refuse device names (`CON`, `NUL.jar`) and names ending in a dot or a space; one helper for mods and `.mrpack` files | 18, 19 |
| 2 | Windows 11's Smart App Control blocks an unsigned app its cloud check doesn't know. Microsoft: "There is currently no way to bypass Smart App Control protection for individual apps." Our plan covers only SmartScreen and its "Run anyway" | Say so in the zip's `README.txt` and in `docs/release.md`; name it in [open-questions.md](open-questions.md) as a reason to sign | 30 |
| 3 | Saving the sign-in fails with Windows error 8 when Credential Manager is full, often with entries of the Xbox app. Our sentence says only that saving failed | A sentence for that code: the store is full, remove old entries under Windows Credentials, then sign in again | 14 |
| 4 | Adults were told they have a child account, and nobody could see which code Xbox had sent | Keep the Xbox code in every refusal's details, not only the unknown ones | 13, 35 |
| 5 | Microsoft hands out a new refresh token, then Xbox fails. `chain::refresh` returns the token only on success, so the new one is dropped. Microsoft doesn't revoke the old one, so nobody is signed out at once, but the older token expires sooner | Hand the new token to the caller as soon as step 1 succeeds | 13, 14 |
| 6 | One setting with the wrong type (a hand edit, a downgrade) resets every setting. Ours falls back to the `.bak`, then to defaults, and keeps the bad file as `settings.toml.broken` | Read each field alone; a bad one takes its default with a warning | 10 |
| 7 | A player edits `eula.txt` by hand as `eula = TRUE`; the server accepts it and the launcher doesn't | Read it with the `server.properties` parser, ignoring case | 26 |
| 8 | Horizon measured about 2.3 s between Play and the game's start (95 Plays, one machine); a sign-in renewal alone took about 2 s. We keep the Minecraft token only in memory, so the first Play after every start renews it | Measure it with the first real account. If it shows, renew when the launcher opens instead of at Play | 15, then 14 |

## Take: one fix in built code

`crates/core/src/lock.rs` frees the data folder by closing the file. On Linux a process being started at that moment holds a copy of the open file for an instant, so the lock can outlive the close. A scratch program that locked, closed and locked again while a second thread started processes was refused 89 times in 93,680 and 58 in 73,649; with an explicit unlock first, never in 112,318 and 89,332. The rate depends on the machine's load; the zero is the result that matters.

This is the failure [engineering.md](engineering.md) records for the lock test under `insta`, which was worked around by not starting `cargo`. An explicit unlock in a `Drop` removes the cause.

## Ask: screen readers and the toolkit

Horizon's toolkit gives screen readers nothing, and its roadmap needs a new layer in the toolkit to change that. We have the same choice open: Slint includes AccessKit, iced 0.14 has nothing ([ui-toolkit.md](ui-toolkit.md)). The picking rule there weighs memory and size only. Whether accessibility should count is the owner's call, before brief 08 runs.

## Already covered

- Sign-in in the browser with PKCE and an account picker, one launcher at a time, refresh tokens split under Windows' size limit.
- Game output that isn't UTF-8 or has no line ends; noticing the exit without waiting for the pipes.
- Forge: the vanilla jar beside the version file, done markers, processors run by us. Horizon refuses installers older than 1.12.2; our plan goes further back.
- Fabric's 400 and Quilt's 404 for a game version they never supported.
- A failed modpack leaves nothing behind (we build in a staging folder). Updates bring new required mods.
- A host whose IPv6 is broken: the HTTP library tries IPv4 after 300 ms by default (read in its code, not tried).
- No file work while drawing. Horizon's launcher fell to 5 frames a second because it hashed installed mods on every frame; our job model keeps that off the UI thread.

## Weighed and left

| Idea | Why not |
|---|---|
| Friends over the internet (router port mapping, Tailscale) | Parked by the owner. If it comes back, Horizon's "Play with friends" page is the best starting point found so far |
| More downloads at once (Horizon: 16 files, ours: 6) | Not measured: the machine was too busy for a fair number. Try 6 against 16 on a quiet one before changing the default |
| Free code signing through SignPath | Its terms ask for an automated build and a known project; we have no CI and no users yet |
| GPUI as a third toolkit | Its own reports: 205 to 231 MB of memory on one laptop, and a release that drew blank buttons on Direct3D 11 |
| A limit on a modpack's total download | Each file is checked against its size, and a full disk already has its own message |
| Sharing logs online, 87 languages, telemetry, self-update, importing other launchers' instances, skins, controllers | Outside the scope in [overview.md](overview.md) |
| Starting Horizon itself from Prism Rust | It has a launch API for other launchers, marked experimental, and it isn't Java Edition |

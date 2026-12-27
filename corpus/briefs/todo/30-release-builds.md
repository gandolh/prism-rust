# Task 30: Release builds

**Depends on:** brief 09, in `done/`.

**Builder:** Sonnet: narrow build tooling around settled patterns (xtask, `embed-resource`, `cargo-about`), with the secrets rules spelled out below.

**Before you start:** run `brief-board guide`.

## Context

Until now every build is a dev build. This brief adds `cargo xtask dist`, which builds what a player downloads: a Windows zip and a Linux `tar.gz`, each with the licence and the third-party notices, the Windows exe with an icon and a version resource, and none of the dev features. The owner gets a short page with the exact commands.

Left out for now, on purpose: an installer, the launcher updating itself, and code signing. Windows SmartScreen will say "Windows protected your PC" on an unsigned download ([engineering.md](../../wiki/engineering.md), the SmartScreen trap); the owner decides on signing later. On some Windows 11 computers Smart App Control blocks an unsigned app outright, with no exception for one app (same page), so the download has to say so. The Windows manifest and icon are this brief's ([brief 09](../done/09-the-app-shell-and-the-play-screen.md) left them).

Read [engineering.md](../../wiki/engineering.md) ("Release profile", "Packaging without CI", traps on secrets and the manifest), [windows-builds.md](../../wiki/windows-builds.md), [architecture.md](../../wiki/architecture.md) ("Secrets, endpoints, User-Agent", "The dev CLI") and [decisions.md](../../wiki/decisions.md) (offline profiles only in dev builds). Brief 04's `cargo xtask win` is the Windows build route; reuse its code. Prism's `program_info/prismlauncher.manifest.in` is the model for the manifest (concepts only).

## Decisions

- `cargo xtask dist` builds both targets in release mode with the profile in engineering.md, then writes `dist/prism-rust-<version>-windows-x64.zip`, `dist/prism-rust-<version>-linux-x64.tar.gz` and `dist/SHA256SUMS`, and prints each size. `dist/` is ignored by git. The version comes from the workspace `Cargo.toml`. `cargo xtask dist --windows` or `--linux` builds one.
- Only the app ships: the zip and the archive hold `prism-rust` (`prism-rust.exe`), `LICENSE`, `THIRD-PARTY-NOTICES.txt` and a short `README.txt` (what it is, that Prism Rust isn't Prism Launcher and isn't affiliated with or endorsed by it, how to run it, where its data goes; in the Windows zip also what Windows may say about an unsigned app, in these words: "Windows may say it protected your PC: choose More info, then Run anyway. If Smart App Control blocks Prism Rust instead, this build can't run on your computer while Smart App Control is on: Windows has no exception for one app."). It never tells the player to turn Smart App Control off. The dev CLI is never shipped. Windows is a portable zip with no `portable.txt`; the Linux archive adds a `.desktop` file and a PNG icon.
- Never `dev-offline`: `dist` passes no features and refuses a `--features` argument. The check below proves the result.
- Secrets and contact come from the environment at build time and nowhere else. `PRISM_RUST_MSA_CLIENT_ID` is required: without it `dist` stops before compiling with "Set PRISM_RUST_MSA_CLIENT_ID to the approved Azure client ID, then run this again." (empty counts as missing). `PRISM_RUST_CURSEFORGE_API_KEY` is optional; when missing, `dist` prints "Building without CurseForge." `PRISM_RUST_UA_CONTACT` is optional and is what brief 02 puts in the User-Agent (the owner sets it to the repository URL). Values are never printed, logged, written to a file or put in the zip's name; `dist` prints only "set" or "not set".
- Third-party notices: `cargo-about` 0.9.3 (`cargo install --locked cargo-about`), with `about.toml` listing the accepted licences from `deny.toml`'s allowlist and `about.hbs` producing plain text. The notices cover the target's dependency tree, run per target. A licence the allowlist doesn't cover fails the build.
- Windows resources with `embed-resource` 3.0.12 in `crates/app/build.rs`, only when the target is Windows: an `.rc` file with the icon, `VERSIONINFO` (version from the crate, product name "Prism Rust", description, "Free software under the GPL-3.0-only licence", no company name) and the application manifest (UTF-8 active code page, `longPathAware`, per-monitor-v2 DPI awareness, Common-Controls 6, `asInvoker`, and `supportedOS` entries for Windows 10 and 11 as in Prism's manifest). The icon is our own: a simple shape whose outline and palette do not resemble Prism Launcher's logo (a many-coloured hexagonal prism: the logo SVG in Prism's `program_info` folder), since [decisions.md](../../wiki/decisions.md) ("The name Prism Rust") wants no implied endorsement; the outcome shows the two side by side. It is written as `crates/app/assets/prism-rust.ico` (PNG-compressed 16, 32, 48 and 256 pixel images) and `prism-rust.png` by `xtask/src/icon.rs` with the `png` crate, a small generator run once and kept because the files are committed; no Mojang art.
- Linux: the native release build under the pinned toolchain. No zigbuild or older glibc this time: the outcome records the highest `GLIBC_` symbol the binary needs (`objdump -T`), so the owner can decide whether older distros matter.
- Offline-profile check: after building, `dist` scans each app binary for one marker and nothing else. `dev-offline` code carries `DEV_OFFLINE_MARKER = "prism-rust-dev-offline-profile"` in Rust under `#[cfg(feature = "dev-offline")]` (where brief 09 put the feature), and uses it: the app logs it once at start-up in a dev build, so the linker keeps it. Other strings are not scanned for: a `.slint` file compiles into every build whatever the feature, and later screens use words like "Player name" as ordinary labels. A test checks the scan finds the marker in a buffer that holds it, and the acceptance builds a feature binary by hand to prove it on a real one. Brief 14's release offline rule (offline play only with an owned account) stays; that code is not scanned for.
- `docs/release.md` is for the owner: how to export the three variables, the commands, what comes out, how to check the zip on Windows, the two ways Windows can stop an unsigned app (SmartScreen, which the player can pass, and Smart App Control, which they can't) and that only signing fixes the second, and the three things left out. No machine paths, no secret values.
- No CI, no GitHub actions, no auto-publish: `dist` writes files and stops.

## Files you OWN

- `xtask/src/dist.rs` (new), `xtask/src/icon.rs` (new), `xtask/src/main.rs` (the `dist` subcommand), their tests
- `xtask/Cargo.toml`: `tar` 0.4.47, `flate2` 1.1.11 and `png` 0.18.1 (each MIT OR Apache-2.0), plus `Cargo.lock` (architecture.md: a brief registers its own dependencies, each with its engineering.md row)
- `crates/app/build.rs` (new), `crates/app/windows/prism-rust.rc` and `prism-rust.manifest` (new), `crates/app/assets/prism-rust.ico` and `prism-rust.png`, the marker constant and its one start-up log call where brief 09's `dev-offline` code lives, `crates/app/Cargo.toml` (`embed-resource` as a build dependency)
- `about.toml`, `about.hbs`, `.gitignore` (the `dist/` line), `docs/release.md`
- `corpus/wiki/engineering.md` (the as-built packaging section and the `cargo-about`, `embed-resource`, `tar`, `flate2` and `png` rows), `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

Core logic, other screens, `deny.toml` (read it; if a licence is missing, stop and say so), `LICENSE`, `README.md` (the owner links `docs/release.md` later).

## What to do

1. The icon generator, the `.rc`, the manifest and `build.rs`; confirm `cargo xtask win --build-only` still works with them.
2. `dist.rs`: check the environment first (before any compile), build per target, run `cargo about generate` per target, assemble, zip and tar (the `zip` crate already in the tree; `tar` and `flate2` in xtask only, never shipped), `SHA256SUMS` through `sha2`, print sizes.
3. The offline-profile scan and the marker.
4. `docs/release.md`.
5. Tests: the environment check with and without the variables (a function taking an environment map, so nothing is read from the real environment); the scan finds the marker in a byte buffer that holds it and passes on one that doesn't; the archive layout from a fake file set; `--features` refused; the checksum line format.

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass.
- [ ] `env -u PRISM_RUST_MSA_CLIENT_ID cargo xtask dist` stops with the sentence above and exits non-zero before compiling anything (time it with xtask already built: under 5 seconds).
- [ ] With a made-up client ID exported (a test value, not a real one): both archives build; `unzip -l` and `tar tzf` show exactly the files listed, and the Windows `README.txt` holds the words on Smart App Control; `THIRD-PARTY-NOTICES.txt` names `tokio`, `reqwest` and the UI toolkit brief 08 picked; the offline scan passes; a `--features dev-offline` build made by hand fails the scan (its binary holds the marker).
- [ ] The Windows exe, run through WSL interop from a folder on the Windows drive, starts: `prism-rust.exe --version` prints `Prism Rust <version>`, without `(dev build)`, and exits 0 (brief 09's argument); `powershell.exe -c "(Get-Item prism-rust.exe).VersionInfo | Format-List"` shows the name and version; Windows' Properties icon is an owner step.
- [ ] Sizes of both archives and the binary's highest `GLIBC_` symbol are in the outcome note.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

Export the approved client ID (and the CurseForge key if you have it) and `PRISM_RUST_UA_CONTACT`, run `cargo xtask dist` as `docs/release.md` says, unzip the Windows build on the Windows PC, start it, and check the icon and what Windows says: SmartScreen's message or Smart App Control's. Decide later whether signing and an installer are worth it.

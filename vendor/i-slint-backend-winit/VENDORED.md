# A copy of i-slint-backend-winit, without zbus

Upstream: the crate `i-slint-backend-winit` 1.19.1 from crates.io, part of [Slint](https://github.com/slint-ui/slint).
Copied on 2026-12-27. Of the three licenses in `LICENSES/`, Prism Rust uses it under GPL-3.0-only.

**Why it is here.** On Linux the crate needs `zbus` 5. RUSTSEC-2026-0724 (2026-12-26) says that one bad message can cut such
a program off from D-Bus, and only zbus 6.9.0 has the fix. Slint has no feature that leaves zbus out.

**What was changed**, two edits:

1. `Cargo.toml`: the dependency on `zbus` is gone.
2. `build.rs`: `xdg_desktop_settings`, the switch for the code that used it, is off on every system.

Everything else is upstream's, unformatted and unlinted by us. Three files of the published crate were left out, because no
build reads them: `Cargo.lock`, `Cargo.toml.orig` and `.cargo-ok`.

**What the app loses,** on Linux alone: it no longer follows the desktop's theme, accent colour, font size, cursor blink and
double-click time. Slint's own defaults apply.

**When it goes:** as soon as a Slint release asks for a `zbus` without RUSTSEC-2026-0724. Then delete this folder, and the
`exclude` and `[patch.crates-io]` lines in the root `Cargo.toml`. A Slint update before that needs a new copy with the same
two edits, at the version `slint` asks for.

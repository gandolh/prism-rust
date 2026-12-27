---
title: Drop our copy of Slint's window backend
created: 2026-12-27
status: open
blocked-by: a Slint release that asks for a zbus without RUSTSEC-2026-0724
---

# Drop our copy of Slint's window backend

`vendor/i-slint-backend-winit/` is Slint 1.19.1's own crate without `zbus` ([decisions.md](../../wiki/decisions.md)). It
is here only because of RUSTSEC-2026-0724, fixed in zbus 6.9.0.

## Context

- On Linux the app no longer follows the desktop's theme, accent colour, font size, cursor blink and double-click time. The
  font size is the part a person could notice: someone who set larger text on their desktop doesn't get it here. Today the
  app gives every text a size of its own, so nothing on screen differs yet.
- Look at each Slint release: does its `i-slint-backend-winit` ask for zbus 6.9.0 or newer, or can a feature turn zbus off?

## What to do then

Take the new Slint, delete the folder and the `exclude` and `[patch.crates-io]` lines in the root `Cargo.toml`, and run
`cargo xtask check`. `VENDORED.md` in the folder lists what was changed.

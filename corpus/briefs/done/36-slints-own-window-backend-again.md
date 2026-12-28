# Task 36: Slint's own window backend again

**Depends on:** brief 14, in `done/`.

**Builder:** Sonnet: a folder and four lines go, and the checks say whether it holds.

**Before you start:** run `brief-board guide`.

Filed 2026-12-28 from the todo `drop-the-copy-of-slints-window-backend`, whose condition is met in another way than it
names. Calls marked (planner) are Claude's.

## Context

`vendor/i-slint-backend-winit/` is a copy of Slint 1.19.1's window backend with two edits that take `zbus` out. It was
made on 2026-12-27 because RUSTSEC-2026-0724 hit every zbus 5 and only 6.9.0 had the fix, which Slint's code can't use
([decisions.md](../../wiki/decisions.md), "A copy of Slint's window backend, without zbus").

That is no longer so:

- The advisory's `patched` line reads `["^5.19.1", ">= 6.9.0"]` (the advisory database as fetched on 2026-12-28).
- The published crate asks for `zbus = "5.14.0"` with `default-features = false` and `async-io`, which 5.19.1 answers.
- `Cargo.lock` already holds zbus 5.19.1 since brief 14, through `keyring`, and `cargo deny` passes with it.

So the published crate can be used as it is. With the copy Slint on Linux doesn't read the desktop's settings (light or
dark, accent colour, font size, cursor blink, double-click time); without it Slint reads them again. The app is built with
the `fluent-dark` style (`crates/app/build.rs`) and gives every text a size of its own, so it stays dark and nothing on
the screen is expected to move. What comes back is what a person doesn't see until it is wrong: the cursor's blink and
the double-click time they set on their desktop.

## Decisions

- The copy goes whole: the folder `vendor/i-slint-backend-winit/` with its `VENDORED.md`, and with it the `vendor/` folder,
  which holds nothing else. (planner)
- The root `Cargo.toml` loses `exclude = ["vendor"]` with its comment and the `[patch.crates-io]` section with its comment.
- `Cargo.lock` is made again by cargo, not by hand: `i-slint-backend-winit` 1.19.1 comes from crates.io with its checksum
  and depends on zbus. No other package changes its version: compare `cargo tree` before and after, and name every line
  that differs in the outcome. If cargo wants to move another package, hold it with `--precise` at today's version.
  (planner)
- No `ignore` line in `deny.toml`, as before. If `cargo deny` names zbus or anything that comes with it again, stop and
  report: the copy stays, and nothing of this brief is committed.
- The decision in `decisions.md` is not deleted. It gets a dated line under its title that says it was undone, when and
  why, in two sentences, and its text stays as the record. (planner: the page's own rule asks for a revisit, and this is
  one whose reason is a changed fact, not a changed mind.)
- The app's look is not touched: the `fluent-dark` style and the colours in `look.slint` stay. If a picture of step 4
  differs, or a control turns light on a Linux desktop set to light, stop and report with the picture: following the
  desktop's mode is a choice for a brief of its own.

## Files you OWN

- `vendor/` (deleted), the root `Cargo.toml` (the two places above), `Cargo.lock`
- `corpus/wiki/decisions.md` (the dated line), `corpus/wiki/engineering.md` (the row "Slint's window backend" goes; if
  zbus has no row of its own, it is named in the `keyring` row or in the window's row as a dependency of both),
  `corpus/wiki/architecture.md` (the `vendor/` line of the tree), `corpus/wiki/status.md`, `corpus/log.md`
- `corpus/todos/blocked/drop-the-copy-of-slints-window-backend.md` (deleted: this brief is what it asked for)
- Any other line that names the copy: `grep -rn "vendor\|i-slint-backend-winit\|VENDORED" --include=*.md --include=*.toml
  --include=*.rs --include=*.hbs .` outside `target/` and `corpus/briefs/done/`, and correct each in this commit.

## Files you must NOT touch

Core logic, the screens, `deny.toml`, `about.toml`'s rules, the Windows files of brief 30.

## What to do

1. Save `cargo tree --workspace --locked` (Linux and `--target x86_64-pc-windows-gnullvm`) to your scratch folder.
2. Delete the folder and the two places in `Cargo.toml`. Let cargo make the lock again and compare the two trees.
3. `cargo xtask check`. Then the Windows build and the Windows tests through `cargo xtask win`, as brief 30 ran them:
   Windows never used zbus, and its tree must be the same as before but for the backend's source.
4. Save every screen as a picture, as [architecture.md](../../wiki/architecture.md) says under "The app"
   (`PRISM_RUST_SHOTS=<folder> cargo test -p prism-rust`), before step 2 and after step 3, and compare them: the testing
   backend draws them, so no pixel may differ. Say so with the count.
5. `cargo xtask dist` with a made-up client ID, as brief 30's outcome did: the Linux archive still builds, the notices now
   name zbus and what it brings, and the highest glibc symbol is named in the outcome beside brief 30's.
6. The closeout: the pages above, the log entry, the status line, the todo deleted, the brief to `done/` with its outcome.

## Acceptance

- [ ] `vendor/` is gone, and `grep -rn "patch.crates-io\|VENDORED" Cargo.toml corpus/wiki docs README.md` finds nothing
      but the dated line in `decisions.md`.
- [ ] `cargo xtask check` passes, `cargo deny` with no `ignore` line among it.
- [ ] `Cargo.lock`: `i-slint-backend-winit` 1.19.1 has a crates.io source and a checksum; the two trees differ only in
      that crate's source and in zbus's place under it. The outcome lists the lines.
- [ ] The saved screens are the same before and after, pixel for pixel.
- [ ] The Windows build and the Windows tests pass.
- [ ] `cargo xtask dist` builds both archives with a made-up client ID; the Linux notices name zbus.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

None. Nothing on Windows changes, and on Linux the window looks as before.

## Outcome (2026-12-28)

**The copy is gone, and the app uses the window backend that Slint publishes.** The copy differed from it in its two edits and
nothing else. No window was opened: what the settings of a Linux desktop do was drawn in memory and read in Slint's source.

| Acceptance | |
|---|---|
| `vendor/` is gone | yes, and the grep finds nothing: the dated line in `decisions.md` uses neither word |
| `cargo xtask check` | passes: 424 tests, 2 ignored; `cargo deny`: advisories, bans, licenses and sources ok, with `ignore = []` |
| `Cargo.lock` | three lines more: the source and the checksum of `i-slint-backend-winit` 1.19.1, and `zbus` among its dependencies. No other package moved |
| The saved screens | 63, 27 of the release build and 36 of the development build: the same, pixel for pixel, once the tests' random names were held still (below) |
| Windows | `cargo xtask win accounts keyring-check` builds and works; 283 tests of core and the app passed there, 1 ignored |
| `cargo xtask dist` with a made-up ID | both archives; the Linux notices name zbus 5.19.1 with `zvariant` and `zbus_names`, as they did since brief 14 through `keyring` |
| The corpus lint | passes |

**The trees,** every line that differs:

```text
Linux    - i-slint-backend-winit v1.19.1 (<repo>/vendor/i-slint-backend-winit)
         + i-slint-backend-winit v1.19.1
         +     zbus v5.19.1 (*)
Windows  - i-slint-backend-winit v1.19.1 (<repo>/vendor/i-slint-backend-winit)
         + i-slint-backend-winit v1.19.1
```

**Four of the 63 pictures differed at first,** in words alone: `no-list-details` (both builds), `crash-not-opened` and
`crash-small-not-opened` show the test's own folder and port, which are random in every run (`/tmp/.tmpUNXvBu`,
`127.0.0.1:43845`). In a scratch copy the old code and the new drew all 63 again with one folder name and one port, and none
differed.

**The archives,** beside brief 30's:

| | Brief 30 | Now |
|---|---|---|
| zip | 10,838,773 bytes (program 20,726,784) | 10,844,823 (program 20,734,464) |
| `tar.gz` | 12,214,376 bytes (program 25,871,368) | 12,975,294 (program 27,635,632) |
| highest glibc symbol | `GLIBC_2.35`, for `hypotf` alone | the same |

The mend of brief 14 is in the new ones too. The Linux program grew by 1.8 MB, and its notices name the same libraries as before.

**What a Linux desktop's settings do now.** The 27 pictures were drawn once more with each setting changed, as the window
backend would change it. But for the random folder and port above:

- **Light mode:** nothing differs. The style's name, `fluent-dark`, fixes the mode when the app is compiled. The title bar that
  winit draws on some Wayland desktops follows the desktop, by the source.
- **Large text (24 px):** nothing differs.
- **An accent colour:** the two-pixel line under the text field that has the focus takes it. The rest stays. Slint does that on
  Windows too, by the source.
- Cursor blink and double-click time come back, by the source. The first window waits for the desktop's answer, half a second at
  most.

**Not covered:** no Linux desktop was tried, and the Linux program of the archive was only asked for its version.

# Task 08: UI toolkit spike: Slint or iced

**Depends on:** briefs 01 and 04, both in `done/`.

**Builder:** Opus: two toolkits' async glue built the same way, and measurements on two systems whose method decides the app's stack.

**Before you start:** run `brief-board guide`.

## Context

The window is the last big call left open. [decisions.md](../../wiki/decisions.md) narrowed it to
Slint or iced (both draw natively and both have a CPU renderer for old GPUs, virtual machines and
broken drivers) and said a measured spike picks, by a rule written before anyone measures.
[ui-toolkit.md](../../wiki/ui-toolkit.md) holds the facts, the screen both sketches build ("The spike
screen"), the builds, how to measure, and the four-step rule. This brief runs that spike exactly and
records the result; the owner is told the winner, not asked. Brief 09 builds the app on the winner.

Brief 01 left the workspace and `cargo xtask check`; brief 04 left the Windows route, `cargo xtask
win`, and the way to run a Windows binary through WSL interop. This brief stays out of `crates/`.
Prism has nothing to read here: its UI is Qt.

## Decisions

- ui-toolkit.md's screen, builds, measurements and rule apply as written, except the WSLg runs below.
  Only what the page leaves open is settled here.
- The sketches are standalone crates, `spikes/slint/` and `spikes/iced/`, outside the workspace
  members: each `Cargo.toml` has an empty `[workspace]` table, so the root `Cargo.toml` stays as it
  is. Both build into `target/spikes/` (`--target-dir`), which the root `.gitignore` already covers.
  Each commits its `Cargo.lock`. Pins: `slint = "=1.19.1"`, `iced = "=0.14.0"`, Tokio 1.55.0.
- Shared assets in `spikes/assets/`: Noto Sans Regular from the Noto project's own releases, with its
  `OFL.txt` (this machine has only the Mono faces); and the hero, a 1920 x 1080 JPEG of about 300 KB
  drawn by `spikes/assets/draw_hero.py` (Pillow, run with `python3 -I`): gradients, layered hills and
  enough grain to reach the size. Our own art, no Mojang art.
- First step: build each sketch on Linux with no `-dev` packages. If one needs a system package,
  stop: record the package and the error, and give the owner the step to install it.
- Windows builds go through `cargo xtask win`, which builds only the workspace's two binaries: add a
  `--manifest-path` pass-through that builds a sketch and copies its exe the same way, the only change
  this brief makes in `xtask/`. A sketch that won't build by that route fails the gate's Windows build.
- Besides the page's flags (`--renderer gpu|software`, `--exit-after-first-frame`), each sketch takes:
  - `--screenshot <file>`: after the first frame, save a PNG of its own window through the toolkit's
    own call (Slint's `Window::take_snapshot`, iced's `window::screenshot`; both unverified in the
    pinned versions). It is how the gate's "draws the whole screen" gets checked here: read the PNGs.
    If a toolkit can't, the owner step takes those screenshots.
  - `--close-window-after <secs>`: drop the window while the process, the runtime and the event loop
    stay, hold 30 s (the window-closed reading), then open a new window and log a second first-frame
    line. Brief 09 tears the window down during play and opens it again, so the winner must manage it:
    if it can't, stop and report.
- Runs, two exceptions to the page's "How to measure": on Windows five per configuration with the
  median, as the page says; under WSLg one run per configuration (recorded, not deciding) and no
  window-closed reading. Idle CPU: ten idle minutes once per toolkit and renderer, the four processes
  side by side on one system: each reads its own CPU time, and the gate is a threshold, not a ranking.
- Windows runs start through `powershell.exe` from brief 04's Windows dev folder, never from the WSL
  share.
- The result goes in decisions.md's toolkit entry: the table of medians (Windows deciding, WSLg
  labelled), the gate's outcome per toolkit, which rule step decided, and what each sketch hit that
  the page didn't predict. The loser's folder is deleted; the winner's stays for brief 09, which
  removes `spikes/` when it has moved the assets.
- Each toolkit brings advisories, and `deny.toml` ignores none (added 2026-12-24, from the estate's
  dependency audit of the two sketches' lockfiles). The rule doesn't change. The outcome lists the
  winner's advisories as `cargo deny check advisories` gives them on that day, because brief 09 moves
  the winner into the workspace, where the gate reads them. Brief 09 then settles each one: a newer
  version, another crate, or an `ignore` line with its reason. On 2026-12-24:
  - iced: `lru` 0.16.4 (RUSTSEC-2026-0253, a possible use after free, fixed in 0.18.2; `cryoglyph`
    asks for 0.16), and the unmaintained `paste` 1.0.15 (through `metal` and `rav1e`) and `ttf-parser`
    0.25.1 (through `fontdb` and `owned_ttf_parser`).
  - Slint: seven unmaintained crates and no known fault: `bincode` 2.0.1, `chrono` 0.4.46 (through
    `i-slint-core`), `pin-utils` 0.1.1, `ttf-parser` 0.25.1, `zbus_names` 4.3.5, `zvariant` 5.15.1 and
    `zvariant_derive` 5.15.1.

## Files you OWN

- `spikes/` (`spikes/slint/`, `spikes/iced/`, `spikes/assets/`)
- `xtask/`: the `--manifest-path` pass-through for `win`
- `corpus/wiki/decisions.md` (the toolkit entry), `corpus/wiki/ui-toolkit.md` (a results line, and
  any fact the sketches proved wrong), `corpus/wiki/open-questions.md` ("The toolkit"),
  `corpus/wiki/engineering.md` (the winner's row: version, features, license),
  `corpus/wiki/architecture.md` (name the toolkit where it says "the toolkit glue that brief 08
  picks"), `corpus/.planned-roots` (drop `spikes` once it exists), `corpus/wiki/status.md`,
  `corpus/log.md`

## Files you must NOT touch

`crates/`, the root `Cargo.toml`, `Cargo.lock`, `deny.toml`, `.gitignore`, `LICENSE`, `README.md`.

## What to do

1. Draw the hero, fetch Noto Sans and its license.
2. Write both sketches to the page's screen: window 1280 x 720 (minimum 960 x 600), dark; the 220 px
   sidebar with six items and the account chip; the hero with its gradient; the bottom bar with the
   30-entry picker, the 240 x 56 Play button, the progress bar, status line and Cancel; the 40-row
   installations list; the mixed-script line. Play starts the fake 20-second job on a background
   Tokio runtime with two workers, sending 200 updates a second; the UI shows at most 15 a second;
   Cancel stops it. Each sketch logs the renderer it ended up with and its first frame, as the page says.
3. Build both on Linux (the `-dev` check), run them under WSLg with each renderer, take the
   screenshots, and read them.
4. Build both for Windows, copy them to the Windows drive, take the screenshots there, then measure
   with nothing else open: idle Private Bytes (GPU, then the CPU renderer forced), start, stripped exe
   size, idle CPU over 10 minutes, and memory with the window closed. Then one run of each under WSLg
   (`Pss`, `utime + stime`), without the window-closed reading.
5. Apply the rule: the gate, then GPU Private Bytes (over 15% lower wins), then CPU-renderer Private
   Bytes (over 15%), then exe size. If both fail the gate, stop and report with the numbers.
6. Record the result, delete the loser's sketch, update the pages you own.

## Acceptance

- [ ] Both sketches build on Linux with no `-dev` packages, or the brief stopped with the owner step.
- [ ] Both build for Windows through `cargo xtask win`, or the failure is recorded as a gate loss.
- [ ] Screenshots of each sketch with each renderer, on Windows and under WSLg, show the whole screen;
      their paths are in the outcome note (scratch, not committed), the home folder written as `~` and
      the Windows profile folder as `%LOCALAPPDATA%` or `%USERPROFILE%`.
- [ ] decisions.md holds the table of medians, the gate per toolkit, the deciding step and the winner.
- [ ] The winner's sketch reopened its window after `--close-window-after`, per its second
      first-frame line on Windows.
- [ ] `spikes/` holds only the winner and `spikes/assets/`; `corpus/.planned-roots` no longer lists
      `spikes`.
- [ ] `cargo xtask check` still passes; `bash corpus/lint.sh` passes.

## Owner steps

- Only if the Linux build stopped: install the package the outcome names, then tell the controller.
- Only if a toolkit can't take its own screenshot: capture the sketches the outcome names on the
  Windows PC.

## Outcome (2026-12-27)

**Slint 1.19.1, picked without the measuring.** Part 1, on 2026-12-23, built both sketches for Linux and for Windows and
drew their screen in memory ("UI spike: a Slint and an iced sketch of the same screen (brief 08, part 1)"). On 2026-12-27
the owner dropped part 2: "just skip the measuring, assume that it's decent and that we should optimize as much as we
can". The controller then picked Slint from the facts in [ui-toolkit.md](../../wiki/ui-toolkit.md); the reasons are in
[decisions.md](../../wiki/decisions.md). The rule that picks was never run.

**Measurements that were never taken,** for either sketch:

- on Windows: idle Private Bytes with the GPU renderer and with the CPU renderer, the time to the first frame, CPU time
  over ten idle minutes, and memory with the window closed;
- under WSLg: `Pss` with each renderer, the time to the first frame, and CPU time over ten idle minutes;
- the sizes of the exes, side by side.

**Also not run:** no sketch opened a window. So there is no screenshot of either with the GPU renderer, on Windows or
under WSLg, and no second first-frame line after `--close-window-after` on Windows. The window going away and coming back
was only seen in Slint's test, in memory.

| Acceptance | |
|---|---|
| Both build on Linux with no `-dev` packages | yes, part 1 (Slint with fontique's `fontconfig-dlopen`) |
| Both build for Windows through `cargo xtask win` | yes, part 1 |
| Screenshots with each renderer on both systems | not run; pictures drawn in memory by the CPU renderer only |
| decisions.md holds the medians, the gate and the winner | the winner and why there are no medians |
| The winner's window reopened on Windows | not run |
| `spikes/` holds only the winner and the assets | yes; `corpus/.planned-roots` dropped `spikes` in part 1 |
| `cargo xtask check` and the corpus lint pass | yes |

**Slint's advisories today:** `cargo deny check advisories` on the sketch's lockfile, with the repo's `deny.toml`, finds
none. The seven unmaintained crates of 2026-12-24 come from an audit that reads the whole lockfile; cargo-deny doesn't
report them. `deny.toml` ignored nothing for iced, so nothing leaves it. Brief 09 has to allow one more license,
BSL-1.0, for `clipboard-win` and `error-code` (Slint's clipboard on Windows).

**For brief 09:** `spikes/slint/` has the renderer switch, the first-frame notice for each renderer, the window that is
dropped and opened again, and the tests that draw in memory. The traps both sketches showed are in
[ui-toolkit.md](../../wiki/ui-toolkit.md), "What building the sketches showed".

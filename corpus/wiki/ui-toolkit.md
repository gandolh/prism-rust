---
summary: The facts behind the pick of Slint 1.19.1 over iced (2026-12-27), checked 2026-12-21 against the released Slint 1.19.1 and iced 0.14.0, with what each master branch changes. Cadence, license under GPL-3.0-only, GPU renderers and the CPU fallback, platforms, HiDPI, accessibility, async, theming, images, long lists, published size and memory numbers, production users. Then the spike, trimmed to what runs on the development machine: the screen both sketches build, how to measure on Windows (deciding) and WSLg (recorded), and the four-step rule that was meant to pick and never ran. Read when a UI brief leans on a toolkit capability, or the pick is questioned.
updated: 2026-12-27
---

# UI toolkit facts for the Slint or iced spike

Released versions: Slint 1.19.1 (2026-11-24) and iced 0.14.0 (2025-12-07). Each fact comes from the docs or the source at those tags unless it says "master" or "unverified". The spike pins them: `slint = "=1.19.1"`, `iced = "=0.14.0"`. The rest of the stack is in [engineering.md](engineering.md); why only these two is in [decisions.md](decisions.md).

## Side by side

| | Slint 1.19.1 | iced 0.14.0 |
|---|---|---|
| Cadence | a minor release every 2 to 3 months in 2026 (1.16 April, 1.17 June, 1.18 September, 1.19 November); stable 1.x API | 0.12 February 2024, 0.13 September 2024, 0.14 December 2025; each one breaks the API; the README says "Iced is currently experimental software" |
| Master today | 1.20 in progress, on winit 0.31 beta | 0.15-dev: `vello_cpu` replaces tiny-skia as the CPU renderer, MSRV 1.93, winit and cosmic-text from git forks, an in-code `Settings.backend` |
| MSRV | 1.95 | 1.88 |
| License | GPL-3.0-only OR Slint Royalty-free 2.0 OR commercial. Prism Rust is GPL-3.0-only and takes the GPL option, with no further terms. The royalty-free option would also cover a desktop app that credits Slint | MIT |
| Writing UI | `.slint` markup compiled at build time by `slint-build`, logic in Rust, live preview in the editor | Rust only, Elm style: state, messages, `view`, `update` |
| GPU renderers | FemtoVG on OpenGL (default feature), FemtoVG on wgpu, Skia (OpenGL, Metal, Direct3D, Vulkan; large, hard to build on Windows), Vello (experimental, never chosen by itself) | wgpu: Vulkan, Metal, DX12, OpenGL |
| CPU renderer | the software renderer (default feature) with partial redraw; its docs list no rotation or scaling and text "limited to western scripts". Skia also has a software mode | tiny-skia (default feature) |
| Force the CPU renderer | `SLINT_BACKEND=winit-software`, or in code before the first window: `BackendSelector::new().backend_name("winit".into()).renderer_name("software".into()).select()` | `ICED_BACKEND=tiny-skia` (a comma list is tried in order; `wgpu` forces the GPU). 0.14 has no in-code switch: set the variable first thing in `main` (unsafe in edition 2024) or relaunch with it |
| Force a GPU API | `SLINT_BACKEND=winit-femtovg`; `BackendSelector::require_opengl()` and friends | `WGPU_BACKEND=dx12`, `vulkan` or `gl`; `ICED_PRESENT_MODE` |
| Falls back by itself? | By code reading: the winit backend tries Skia, FemtoVG, then software, but only when building the renderer object fails. FemtoVG makes its GL context when the window shows, and an error there is returned, not retried. Since 1.18.1 Windows first probes for OpenGL 2.0, so VMs with only GL 1.1 get the software renderer. Skia tries GPU surfaces, then a software surface | By code reading: the compositor tries wgpu, then tiny-skia, when wgpu can't build a compositor (no adapter) |
| The catch | A software GPU driver (Mesa llvmpipe, Windows WARP) counts as success: the app draws through the GPU path on the CPU, and its own CPU renderer never runs | the same |
| Platforms | winit on Windows, X11, Wayland, macOS; X11 needs libx11-xcb, libxcursor and libxkbcommon-x11 at run time | winit 0.30 on Windows, X11, Wayland, macOS; `x11` and `wayland` are default features |
| Recent fixes | 1.19.0 fixed every change being drawn twice on Windows and X11, several Wayland window issues, a memory leak while an accessibility client runs, and windows redrawing while another animates | not compiled (unverified); the spike records what it hits |
| HiDPI | winit's per-monitor scale; `SLINT_SCALE_FACTOR` overrides it; 1.19.0 fixed software-renderer repaints after a scale change on Windows | winit's scale; `application(...).scale_factor(...)` sets the app's own; mixed-DPI behaviour unverified |
| Accessibility | AccessKit 0.25 in the winit backend (`accessibility`, a default feature) | none: 0.14's source has no AccessKit |
| IME | winit preedit and commit reach text inputs | input method support added in 0.14 (#2777) |
| Async | `slint::spawn_local` runs futures on the UI thread; Tokio futures need `async_compat::Compat` or their own runtime threads, with results sent back by `invoke_from_event_loop`; the docs advise against `#[tokio::main]` | `Task::perform`, `Task::run` for a stream, `Task::sip` for progress, `Task::abortable`; executor feature `tokio`, `smol` or the default thread pool |
| Custom dark look | own components from `Rectangle`, `Text`, `TouchArea` and `Image`, colors in a global; std-widgets styles (fluent, material, cupertino, cosmic, qt) chosen at build time or by `SLINT_STYLE` | `Theme::custom` with a palette, then a `.style(...)` closure per widget that gets the theme and the widget's status |
| Images | PNG and JPEG built in; `image-default-formats` adds GIF, WebP and others; `Image::load_from_path`, `Image::load_from_data`; 1.19 plays animated GIF, PNG and WebP. A remote image: download, decode on a worker into a `SharedPixelBuffer`, wrap it on the UI thread, since `Image` isn't `Send` | `image` feature; `image::Handle::from_bytes` after a download task; 0.14 decodes and uploads concurrently (#3092) |
| Long lists | `ListView` creates only the visible rows | no virtual list widget in 0.14; `column` skips drawing off-screen rows but `view` still builds every row; `lazy` caches subtrees |
| Testing | a testing backend in the repo | headless mode and end-to-end tests, new in 0.14 |
| In production | LibrePCB 2.0 (2026-01-28), a Qt application, rebuilt its UI on Slint; madewithslint.com lists desktop apps, a game launcher and a mod manager among them; SixtyFPS GmbH sells licences and support | System76's COSMIC desktop builds on libcosmic, "a cross-platform GUI platform toolkit based on iced"; the README shows the Halloy IRC client |

## Published size and memory numbers

No like-for-like Slint and iced measurement turned up. The closest numbers don't compare with each other:

- rproc, a Linux process monitor, moved from egui to Slint with GPU rendering off. Its author reports RSS going from about 135 MB to about 30 MB and puts most of the gap on the GPU driver mapped into the process (dev.to, 2026-06-08). One app on one NVIDIA machine, and no iced.
- A 2023 comparison on Ubuntu 20.04: iced's `todos` example (iced about 0.7, wgpu) built to a 17 MB release binary, egui's hello world to 18 MB, Tauri's to 5 MB. Stripping isn't stated and memory wasn't measured.
- So the spike measures the GPU and the CPU renderer separately: driver memory may outweigh the toolkit's own.

## The spike screen

Trimmed on 2026-12-21 to what a builder can run on the development machine (Windows through WSL
interop, Linux under WSLg) and to the screens in [overview.md](overview.md). Both sketches build this
screen with the same assets, font and window size.

- Window 1280 x 720, minimum 960 x 600, dark theme.
- Sidebar, 220 px wide: the name as text, six items (Play, Installations, Mods, Servers, Accounts,
  Settings), an account chip at the bottom. A click moves the highlight and changes the main area's title.
- Hero: a bundled 1920 x 1080 JPEG of about 300 KB, our own (no Mojang art), scaled to cover its area,
  with a dark gradient at its foot.
- Bottom bar: an installation picker with 30 entries, a 240 x 56 Play button, a progress bar with a status
  line ("Downloading assets 1,234 / 3,912") and a Cancel button.
- An installations list of 40 rows (icon, name, version, loader) in a scroll area, to exercise long lists.
- One line of mixed scripts, "Ăîșț · Привет", with Noto Sans bundled.
- Play starts a fake 20-second job on a background Tokio runtime that sends 200 progress updates a second;
  the UI shows at most 15 a second. Cancel stops it.
- Flags in both: `--renderer gpu|software`, `--exit-after-first-frame`. At start each sketch logs the
  renderer it ended up with (Slint: `set_rendering_notifier` returns `Unsupported` on the software
  renderer; iced: `iced::system::information()` in a diagnostic build). On Windows the loaded modules
  (`(Get-Process <name>).Modules`) also name the driver.
- First frame: Slint's `RenderingState::AfterRendering` (the software renderer: the first event-loop turn
  after `show()`); iced's first `window::frames()` message.

## Builds

- The release profile from [engineering.md](engineering.md), stripped.
- Slint with FemtoVG and software, iced with `wgpu`, `tiny-skia`, `image` and `tokio`.
- Linux: the native target. First check whether each toolkit builds with no `-dev` packages (no sudo on
  the development machine; winit loads X11 and Wayland with dlopen). A toolkit that needs a system
  package names it, and the owner installs it before the spike goes on.
- Windows: `cargo xtask win`, which builds with llvm-mingw ([windows-builds.md](windows-builds.md)). No MSVC, so no Skia renderer for Slint.

## How to measure

Windows numbers decide; WSLg numbers are recorded and labelled (its Mesa D3D12 driver changes both
memory and the renderer picked). Window at 1280 x 720, 100% scale, nothing else open. On Windows, five
runs per configuration, median reported; drop the first run after each new build (Defender scans a
new exe). Under WSLg, one run per configuration. Run Windows builds from a folder on the Windows drive,
not from the WSL share.

| Metric | Windows | Linux (WSLg) |
|---|---|---|
| Idle memory | Private Bytes, `(Get-Process <name>).PrivateMemorySize64`, 30 s after the first frame, no input | `Pss` from `/proc/<pid>/smaps_rollup` |
| CPU renderer | idle memory again with `--renderer software` | same |
| Start | process creation to the first-frame log line, with `--exit-after-first-frame` | same |
| Binary size | bytes of the stripped exe | same |
| Idle CPU | `TotalProcessorTime` before and after 10 idle minutes | `utime + stime` from `/proc/<pid>/stat` |
| Window closed | memory with the window torn down and the process alive (as while the game runs) | not measured |

## The rule that picks

Never run: the owner dropped the measuring on 2026-12-27, and Slint was picked on the facts above ([decisions.md](decisions.md)).

1. **Gate.** A toolkit must build for Windows and Linux, start with the CPU renderer forced on both, draw
   the whole screen, and stay under 1 CPU-second over 10 idle minutes. One that fails loses; if both
   fail, the controller stops and reports.
2. Lower Windows idle Private Bytes with the GPU renderer wins if it is more than 15% lower.
3. Otherwise, lower Windows idle Private Bytes with the CPU renderer forced wins if more than 15% lower.
4. Otherwise, the smaller stripped Windows exe wins.

Accessibility doesn't count: the owner wants no screen reader support yet (2026-12-22).

The builder records the numbers and the winner in [decisions.md](decisions.md) and closes the brief;
the owner is told, not asked.

## What building the sketches showed (2026-12-23)

Both sketches were built and never measured; iced's is gone. No window was opened: the pictures came from
each toolkit's own way to draw into memory, which their tests used.

- **Linux without `-dev` packages:** iced builds as it is. Slint asks for `libfontconfig-dev`, through
  fontique, unless fontique's `fontconfig-dlopen` feature is on. Slint has no feature that reaches it, so
  the app would name `fontique` itself, at Slint's version of it. Both programs link only the C library.
- **Windows through `cargo xtask win`:** both build at the first try and import only DLLs that Windows ships.
- **Which renderer drew:** iced 0.14's `system::information()` needs the `sysinfo` feature. A widget being
  drawn is handed the renderer, `Primary` for wgpu and `Secondary` for tiny-skia, at no cost.
- **iced's CPU renderer ignores a picture's clip:** one with `ContentFit::Cover` runs past its bounds. A
  `stack!` with `clip(true)` cuts off every layer but its first.
- **iced's wgpu renderer decodes pictures beside the first frame,** so that frame has no hero yet.
  A row, column or stack doesn't draw a child that has no size.
- **iced's `tokio` executor takes a worker for every processor.** Two workers need an `Executor` of our own.
- **Slint's CPU renderer draws the mixed-script line right,** Cyrillic too, with Noto Sans bundled, and can
  take a screenshot.
- **Slint hides a window without destroying it,** except on Wayland: dropping the component frees it.
- **Slint's generated code calls `unwrap` and `todo!`:** `include_modules!` goes in a module of its own that allows them.

## Sources

- crates.io API for versions and licenses, read 2026-12-21
- Slint source and docs at tag v1.19.1 and on master: https://github.com/slint-ui/slint (CHANGELOG.md, LICENSE.md, api/rs/slint/Cargo.toml, api/rs/slint/lib.rs, internal/backends/winit/lib.rs, internal/backends/winit/renderer/femtovg.rs, internal/renderers/skia/lib.rs, internal/core/graphics/image.rs)
- Slint backends and renderers https://docs.slint.dev/latest/docs/slint/guide/backends-and-renderers/backends_and_renderers/ ; winit backend https://docs.slint.dev/latest/docs/slint/guide/backends-and-renderers/backend_winit/ ; ListView https://docs.slint.dev/latest/docs/slint/reference/std-widgets/views/listview/
- iced source at tag 0.14.0 and on master: https://github.com/iced-rs/iced (CHANGELOG.md, README.md, Cargo.toml, core/src/backend.rs, renderer/src/fallback.rs, wgpu/src/window/compositor.rs, runtime/src/task.rs, runtime/src/window.rs, runtime/src/system.rs, src/application.rs)
- LibrePCB 2.0.0 release https://librepcb.org/blog/2026-01-28_release_2.0.0/ ; libcosmic https://github.com/pop-os/libcosmic ; Made with Slint https://madewithslint.com/
- rproc write-up https://dev.to/trystan_sarrade/how-i-took-my-rust-gui-from-135-mb-to-30-mb-by-ditching-the-gpu-2i7d
- Tauri, iced, egui comparison https://lukaskalbertodt.github.io/2023/02/03/tauri-iced-egui-performance-comparison.html

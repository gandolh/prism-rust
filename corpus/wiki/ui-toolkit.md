---
summary: The facts brief 08 needs to pick Slint or iced, checked 2026-12-21 against the released Slint 1.19.1 and iced 0.14.0, with what each master branch changes. Cadence, license under GPL-3.0-only, GPU renderers and the CPU fallback (how to force it, and when each toolkit falls back by itself), platforms, HiDPI, accessibility, IME, async, theming, images, long lists, the published size and memory numbers, production users. Then the spike: the one screen both sketches build, and exactly how to measure memory, start time, size and CPU on Windows and Linux. Read before writing or running the spike, or when a UI brief leans on a toolkit capability.
updated: 2026-12-21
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

Both sketches build this screen with the same assets, font and window size.

- Window 1280 x 720, minimum 960 x 600, dark theme.
- Sidebar, 220 px wide: the name as text, four items (Play, Installations, Mods, Servers), an account chip at the bottom. A click moves the highlight and changes the main area's title.
- Hero: a bundled 1920 x 1080 JPEG of about 300 KB, no Mojang art (repo rule), scaled to cover its area, with a dark gradient at its foot.
- Bottom bar: a version picker with 30 entries (releases, snapshots, three named installations), a 240 x 56 Play button, a progress bar with a status line ("Downloading assets 1,234 / 3,912") and a Cancel button.
- News: a search field, then 6 cards in a scroll area, each a 160 x 90 thumbnail fetched over HTTP from a local test server, a title and a date.
- One line of mixed scripts, "Ăîșț · Привет · こんにちは", to test the CPU renderer's text limit and font fallback. Bundle Noto Sans for Latin and Cyrillic; leave Japanese to the system's fallback and note what renders.
- Play starts a fake 20-second job on a background Tokio runtime that sends 200 progress updates a second; the UI shows at most 15 a second. Cancel stops it.
- Flags in both: `--renderer gpu|software`, `--exit-after-first-frame`, `--cycle-tabs N` (switch sidebar items N times, then idle). At start each sketch logs what it ended up with. Slint: `set_rendering_notifier` returns `Unsupported` on the software renderer and reports `NativeOpenGL` for FemtoVG. iced: `iced::system::information()` (feature `sysinfo`, so diagnostic builds only) gives `graphics_backend` and `graphics_adapter`; an adapter such as llvmpipe means a software GPU driver. For any build, the loaded modules name the driver: `(Get-Process <name>).Modules` on Windows (the vendor's GL or Vulkan driver, `d3d12.dll`, `vulkan-1.dll`), `/proc/<pid>/maps` on Linux (the vendor's libraries or Mesa's llvmpipe).
- First frame: Slint's `Window::set_rendering_notifier` at `RenderingState::AfterRendering` works with FemtoVG and Skia, but the software renderer returns `Unsupported`; there, log the first event-loop turn after `show()`, an approximation. In iced, log the first message from `window::frames()`, sent on the redraw request just before drawing. Check each hook once per configuration against a 60 fps screen recording (ffmpeg's `gdigrab` on Windows, `x11grab` on X11).

## Builds

- The release profile from [engineering.md](engineering.md), stripped.
- Slint with its default features (FemtoVG and software), and a second build with only the software renderer.
- iced with `wgpu`, `tiny-skia`, `image` and `tokio`, and a second build with only `tiny-skia`.
- Windows builds with cargo-xwin and with the gnu target; record which ones build and run.

## How to measure

Use one PC: Windows natively, and Linux in a real session (a live USB or a second install), not WSLg, whose Mesa D3D12 driver changes both memory use and the renderer picked. Label any WSLg number as such. Window at 1280 x 720 and 100% scale unless a row says otherwise, nothing else open. Five runs per configuration, report the median. On Windows, drop the first run after each new build, because Defender scans a new exe. Configurations: each toolkit, with GPU and with the CPU renderer forced, on Windows, Linux X11 and Linux Wayland.

| Metric | Windows | Linux |
|---|---|---|
| Idle memory (headline) | Private Bytes, `(Get-Process <name>).PrivateMemorySize64`; also note Working Set, `WorkingSet64` | `Pss` and `Private_Dirty` from `/proc/<pid>/smaps_rollup`; also `Rss`, which published reports use |
| When | 30 s after the first frame, window visible, no input | same |
| After an hour | the same counters after 60 idle minutes, and after `--cycle-tabs 1000` plus 5 idle minutes; growth over 10% is a finding | same |
| Cold start | process creation to first frame, logged by the app with `--exit-after-first-frame`; creation time from `GetProcessTimes`; after a reboot, or after emptying the standby list with Sysinternals RAMMap | the same log line, start time from `/proc/self/stat`, after `sync; echo 3 > /proc/sys/vm/drop_caches` as root |
| Warm start | `hyperfine --warmup 2 "<exe> --exit-after-first-frame"` | same |
| Binary size | bytes of the stripped exe, and of the exe zipped | same, zipped |
| CPU at idle | CPU seconds over 10 idle minutes: `TotalProcessorTime` before and after, or `typeperf "\Process(<name>)\% Processor Time" -si 1 -sc 600` | `utime + stime` from `/proc/<pid>/stat` before and after, or `pidstat -u -p <pid> 1 600` |
| CPU busy | the same over the 20-second fake job | same |
| Window closed | memory with the window torn down and the process alive, as while the game runs (repo rule), then after reopening it | same |
| CPU renderer | every row again with the CPU renderer forced, plus idle memory and busy CPU at 200% scale | same |
| No usable GPU | a Windows VM without 3D acceleration and a Linux VM on llvmpipe (`LIBGL_ALWAYS_SOFTWARE=1` forces Mesa's software GL on real hardware too). Start with no flags, record what each toolkit picks, then force the CPU renderer | same |

## Checks before comparing numbers

- The forced CPU renderer starts and draws the whole screen on both systems.
- With no flags, the app starts on the GPU-less VMs. If only the flag makes it start, Prism Rust needs its own fallback: catch the window error, restart with the CPU renderer and remember the choice.
- The mixed-script line renders, and typing in the search field works with the Windows Japanese IME; any gap is noted.
- Idle CPU stays under 1 CPU-second over 10 minutes, and the window stays responsive while progress floods in.

## Sources

- crates.io API for versions and licenses, read 2026-12-21
- Slint source and docs at tag v1.19.1 and on master: https://github.com/slint-ui/slint (CHANGELOG.md, LICENSE.md, api/rs/slint/Cargo.toml, api/rs/slint/lib.rs, internal/backends/winit/lib.rs, internal/backends/winit/renderer/femtovg.rs, internal/renderers/skia/lib.rs, internal/core/graphics/image.rs)
- Slint backends and renderers https://docs.slint.dev/latest/docs/slint/guide/backends-and-renderers/backends_and_renderers/ ; winit backend https://docs.slint.dev/latest/docs/slint/guide/backends-and-renderers/backend_winit/ ; ListView https://docs.slint.dev/latest/docs/slint/reference/std-widgets/views/listview/
- iced source at tag 0.14.0 and on master: https://github.com/iced-rs/iced (CHANGELOG.md, README.md, Cargo.toml, core/src/backend.rs, renderer/src/fallback.rs, wgpu/src/window/compositor.rs, runtime/src/task.rs, runtime/src/window.rs, runtime/src/system.rs, src/application.rs)
- LibrePCB 2.0.0 release https://librepcb.org/blog/2026-01-28_release_2.0.0/ ; libcosmic https://github.com/pop-os/libcosmic ; Made with Slint https://madewithslint.com/
- rproc write-up https://dev.to/trystan_sarrade/how-i-took-my-rust-gui-from-135-mb-to-30-mb-by-ditching-the-gpu-2i7d
- Tauri, iced, egui comparison https://lukaskalbertodt.github.io/2023/02/03/tauri-iced-egui-performance-comparison.html

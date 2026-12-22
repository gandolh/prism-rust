---
summary: How to build Prism Rust well in Rust, checked 2026-12-21. The workspace layout (UI-free core, app, dev CLI, xtask); the crate for each job with version, license and the rejected alternative; patterns for keeping the UI thread free, the download engine, the data folder, saved state, player-facing errors and tests; quality gates, release profile, Windows builds from WSL2 and packaging without CI; and a table of traps with what to do about each. Read before a brief that adds a crate or touches downloads, files, processes, errors, tests or packaging.
updated: 2026-12-22
---

# Engineering Prism Rust

Versions come from crates.io on 2026-12-21; stable Rust is 1.100.1. "Unverified" marks what no primary source confirmed. The toolkit facts live in [ui-toolkit.md](ui-toolkit.md), the locked calls in [decisions.md](decisions.md).

## Workspace layout

```text
Cargo.toml            workspace: edition 2024, resolver 3, [workspace.dependencies], [workspace.lints]
rust-toolchain.toml   pins the toolchain (channel = "1.100.1")
crates/core/          library, no UI: all launcher logic; async commands in, events out
crates/app/           GUI binary; the only crate that links Slint or iced; thin view layer
crates/cli/           dev CLI over core (install, launch, verify, sign-in); console subsystem
xtask/                cargo xtask check | fast | fixtures | win | dist
```

- Core modules: `paths` (data folder, portable mode), `net` (client, download engine), `meta` (manifest, version JSON, rules, asset index), `java`, `installation`, `loader`, `modplatform`, `auth`, `launch` (arguments, classpath, process), `server` (later), `task` (progress, cancel, events).
- Why: the toolkit choice stays reversible, the CLI and the tests drive the same code as the app, and `cargo test -p prism-rust-core` never compiles a GUI toolkit.
- Pass the target as a value (`Platform { os, arch }`) into rule evaluation and argument building instead of `cfg!`. Tests on Linux then cover Windows rules and classpath separators.
- One `core` crate to start; move a module into its own crate only when compile times hurt.
- The CLI is a separate binary because the GUI exe uses `#![windows_subsystem = "windows"]`, which leaves it without a console on Windows.

## Crates

| Job | Pick (version, license) | Why | Rejected |
|---|---|---|---|
| Async runtime | `tokio` 1.55.0, MIT | reqwest needs it; `JoinSet`, `Semaphore`, `process`, `time`; 2 worker threads | `smol` (no reqwest); plain threads (timeouts and cancel by hand) |
| Cancel | `tokio-util` 0.7.20, MIT | `CancellationToken` | ad hoc `AtomicBool` |
| HTTP | `reqwest` 0.13.5, MIT/Apache | HTTP/2, timeouts, streamed bodies, `system-proxy` on by default | `ureq` 3.6.0: blocking, HTTP/1.1, bundled roots by default |
| TLS | rustls 0.23.49 (Apache/ISC/MIT) through reqwest's default `rustls` feature, which uses `rustls-platform-verifier` 0.7.1 (MIT/Apache) | OS trust store, so antivirus HTTPS scanning and office proxies work; no OpenSSL to match on Linux | `native-tls` (links the distro's OpenSSL) |
| TLS error kinds | `rustls` 0.23.49 as a direct dependency, `default-features = false`, `features = ["std"]` | names the certificate errors that mean a wrong clock; it was in the tree through reqwest already | reading the error's text |
| Crypto provider | `aws-lc-rs` 1.20.0, ISC AND (Apache-2.0 OR ISC); reqwest's default; `aws-lc-sys` terms are all permissive. `aws-lc-sys` 0.48.0 builds with gcc alone on Linux and with llvm-mingw's clang for Windows, no CMake and no NASM (2026-12-22) | maintained, released 2026-12-12 | `ring` 0.17.14 (last release 2025-03); size gain unverified, check with `cargo bloat` |
| JSON | `serde` 1.0.230, `serde_json` 1.0.157, MIT/Apache | standard | `simd-json` (unsafe code, little gain here) |
| Zip | `zip` 9.10.0, MIT, `default-features = false`, `features = ["deflate-flate2-zlib-rs"]` | jars, mods, modpacks; `enclosed_name()` | default features pull AES, bzip2, lzma, zstd, xz; `async_zip` 0.0.19 |
| SHA-1, SHA-512 | `sha1` 0.11.0, `sha2` 0.11.3, MIT/Apache | Mojang lists SHA-1, Modrinth SHA-512; hash while streaming | `sha1_smol` 1.0.1 (slower) |
| CurseForge fingerprint | own MurmurHash2, about 20 lines with tests | CF matches files by it | `murmur2` 0.1.0 (one release, 2022) |
| Config | `toml` 1.2.3, MIT/Apache | settings and installation files a player may open | YAML (`serde_yaml` unmaintained), RON |
| Platform folders | `dirs` 7.0.0, MIT/Apache | XDG on Linux, Known Folders on Windows; we append the app folder | `directories` 6.0.0 (adds org and `data` levels on Windows; last release 2025-01) |
| Logging | `tracing` 0.1.45, `tracing-subscriber` 0.3.24, `tracing-appender` 0.2.6, MIT | a span per job; non-blocking rolling file | `log` with `env_logger` (no spans) |
| Time zones | none | the game's output lines are kept without a time; the game's own `logs/latest.log` keeps its times | `jiff`, `chrono` with a zone database (a crate for one log format) |
| Errors | `thiserror` 2.0.21 in core, `anyhow` 1.0.105 in binaries | typed kinds core can map to plain words; context chains at the edges | `snafu`, `eyre`, `miette` |
| Token storage | `keyring` 4.2.0, MIT/Apache, default `v1` feature | Credential Manager, Keychain, Secret Service over zbus (no libdbus) | `keyring-core` 1.1.0 plus store crates (same code, more wiring) |
| Processes | `tokio::process` for the game; `process-wrap` 11.1.0, MIT/Apache, for servers | async pipes and reaping; job objects and process groups kill a whole tree | `command-group` 5.0.1 (2023, the watchexec project's older crate) |
| UUIDs | `uuid` 1.29.3, MIT/Apache, with `md-5` 0.11.0, MIT/Apache | offline UUIDs (see traps) | |
| Dev CLI | `clap` 4.6.10, MIT/Apache, derive | | `argh` |
| HTTP mock | `wiremock` 0.6.5, MIT/Apache | async, one server per test | `httpmock` 0.9.0, `mockito` 1.7.2 |
| Snapshots | `insta` 1.49.0, Apache-2.0, `default-features = false` (no terminal colours) | launch command lines, classpaths, parsed files. `.cargo/config.toml` gives it the repo's root: finding that itself starts `cargo` inside the tests, and a child process made the lock test fail one run in four | hand-written asserts |
| Regular expressions | `regex-lite` 0.1.9, MIT/Apache | the `os.version` patterns in Mojang's rules; no Unicode tables | `regex` (larger, for speed the few short patterns don't need) |
| Windows version | `windows-version` 0.101.0, MIT/Apache, on Windows only | the real build number through `RtlGetVersion`, with the `unsafe` in Microsoft's crate and not in ours | `cmd /c ver` (a child process, text to parse) |
| Temp files | `tempfile` 3.27.0, MIT/Apache | test folders; `NamedTempFile::new_in` for atomic writes | |
| One launcher at a time | `fs4` 1.1.1, MIT/Apache | lock file in the data folder | `fs2` (2018) |
| Paths for Java | `dunce` 1.0.5, CC0/MIT-0/Apache | canonical paths without the `\\?\` prefix | `std::fs::canonicalize` |
| UPnP, later | `igd-next` 0.18.0, MIT | add and remove a port mapping, external IP | `portmapper` 0.20.3 (adds NAT-PMP and PCP, heavier), `igd` 0.12.1 (2023) |

## Keeping the UI thread free

- `main` builds one runtime: `Builder::new_multi_thread().worker_threads(2).enable_all()`. Slint's docs advise against `#[tokio::main]`.
- Core's API is the same for either toolkit. Commands go in (`install`, `launch`, `cancel(job)`); each job returns a `JobId`, takes a `CancellationToken` and reports on two channels: a `watch` with the latest snapshot (stage, files and bytes done and total) and a bounded `mpsc` for events (log lines, warnings, finished, failed): log lines and warnings are dropped and counted when it is full, finished and failed always arrive.
- The UI reads the `watch` 10 to 15 times a second while a job runs, so 4,000 small asset files cause 15 redraws a second, not 4,000.
- Slint: callbacks call `handle.spawn(...)`; results come back through `Weak::upgrade_in_event_loop` or `slint::invoke_from_event_loop`; a `slint::Timer` polls progress. Decode images on a worker into a `SharedPixelBuffer`, because `Image` isn't `Send` in 1.19.1.
- iced: turn on its `tokio` feature; feed the event stream to `Task::run` or `Task::sip`; `Task::abortable()` stops it, and the app also fires the token so core deletes partial files.
- Hashing big files, zip extraction, folder scans and keyring calls block: run them in `spawn_blocking`, one call per step, not one per file.

## Download engine

- Input: a list of `{urls, dest, size, hash, executable}`. A planning pass skips files whose size matches and whose (path, size, mtime) is in the verify index, so a normal launch doesn't rehash gigabytes. "Repair" rehashes everything.
- Concurrency: one `Semaphore`, default 6 (Prism's `NumberOfConcurrentDownloads`), a setting from 1 to 16. Tasks in a `JoinSet`, so hashing spreads over the workers.
- Each body streams into `NamedTempFile::new_in(dest_dir)` while the hasher updates per chunk. Size and hash must match before `persist`, a rename inside one folder and so one volume. On mismatch, delete, retry once, then fail as a corrupted download.
- Retries: 3 more attempts after 0.5 s, 2 s and 8 s, with jitter, for connect errors, timeouts, 5xx and 429 (honour `Retry-After`). 404 and 403 move to the next URL, never retry. Prism's defaults are 2 retries and a 15 s request timeout.
- Timeouts: connect 10 s, `read_timeout` 30 s, no total timeout (Java runtimes are large).
- Resume only files over 8 MiB: `cache/partial/<hash>.part`; rehash the part, send `Range: bytes=N-`, accept only 206. Finished downloads of mods and modpacks stay in `cache/files/<algo>/<xx>/<hash>` (the files cache, added with the first Modrinth brief), so reinstalling or updating a modpack reuses them.
- API JSON (version manifest, Modrinth) is cached with its ETag and Last-Modified and revalidated. With no network the cached copy wins, so installations already downloaded still launch.

## Data folder

One data folder holds everything ([glossary.md](glossary.md)), as Prism's does. Linux: `$XDG_DATA_HOME/prism-rust`, with throwaway caches in `$XDG_CACHE_HOME/prism-rust` so backups skip them. Windows: `%LOCALAPPDATA%\PrismRust`, not Roaming, because roaming profiles at schools and offices would sync gigabytes. macOS: `~/Library/Application Support/PrismRust`. No space in the name, so no script has to quote it. A `portable.txt` beside the exe (Prism's convention) moves the data folder beside the exe.

| Inside the data folder | Holds |
|---|---|
| `settings.toml`, `accounts.toml` | settings; the account list (tokens stay in the keyring) |
| `installations/<id>/` | `installation.toml` and the game folder, `minecraft/` |
| `libraries/`, `assets/`, `versions/` | shared Mojang files in the official layout, so legacy asset modes work |
| `runtimes/` | Java runtimes ([java-runtime.md](java-runtime.md)) |
| `servers/<id>/` | later: one folder per server |
| `meta/` | cached metadata JSON with its ETag |
| `cache/` (Linux: the XDG cache folder) | `files`, `partial`, `images`; safe to delete |
| `logs/` | launcher logs, rotated |

## Saved state

- Write each file to a temp file in the same folder, `sync_all`, rename. Keep the old copy as `.bak` and load it when the main file won't parse. Asset files skip the fsync; the verify pass catches torn ones.
- Every file has `format_version`; migrations are `vN to vN+1` functions with fixture tests.
- Parse leniently: `#[serde(default)]`, never `deny_unknown_fields`, because Mojang and Modrinth add fields. When rewriting a file another tool also writes, keep unknown keys in a flattened map.
- One task owns each set of files (installations, settings) and serializes writes. Saves the UI triggers, such as window size, wait 500 ms for quiet.

## Errors a player can act on

- Core has one `Error` struct (thiserror) with a `kind()`, a context and an optional source: Offline, ServerDown, ClockWrong, DiskFull, NoPermission, FileInUse, Corrupted, GameRunning, AlreadyRunning, Unsupported, Invalid, Cancelled and Other. Unsupported and Invalid speak through their context. Core's `ErrorKind::sentence()` gives each kind one sentence on what happened and one on what to do; the dev CLI prints it, and the app shows it with a "Copy details" button holding the chain and the log path.
- Map OS codes in one place: ENOSPC and ERROR_DISK_FULL; EACCES and ERROR_ACCESS_DENIED (mention antivirus and Controlled Folder Access); ERROR_SHARING_VIOLATION (the game or a scanner holds the file). Error-kind words live once, in core's `error.rs`; each binary keeps its other sentences in its own `messages.rs`.
- A panic hook writes a crash file and shows a dialog. With `panic = "unwind"` a panic inside a job becomes a `JoinError`, so the job fails and the launcher stays up.

## Tests

- Unit tests in core on trimmed fixtures recorded from the real endpoints: the version manifest, version JSONs from several eras (1.7.10, 1.12.2, 1.20.1, a current release), a Fabric profile, a NeoForge install profile, an mrpack index. Commit metadata only, never jars or assets; `cargo xtask fixtures` re-records them.
- No network in unit tests: core reads base URLs from its config and tests point them at `wiremock`. Engine cases: 500 then 200, hash mismatch, a stalled body, `Range` resume, 429 with `Retry-After`, cancel mid-file with no temp file left.
- `insta` snapshots of launch command lines for each `Platform`, with tokens and paths redacted.
- Live tests carry `#[ignore]` and run before a release (`cargo test -- --ignored`): install vanilla into a temp folder and verify every hash.
- Few UI tests, since the UI is thin: Slint has a testing backend, iced 0.14 a headless test mode.

## Quality gates

`cargo xtask check` runs these before every commit; there is no CI.

- `cargo fmt --all --check`, default rustfmt settings.
- `cargo clippy --workspace --all-targets -- -D warnings`, with `[workspace.lints]`: `clippy::all` deny; `unwrap_used`, `expect_used`, `dbg_macro`, `todo` warn (tests may unwrap); `print_stdout` in core.
- `#![forbid(unsafe_code)]` in core and cli. The app may need a few Win32 calls (`AttachConsole` for `--verbose`): one `sys` module, `#[allow(unsafe_code)]`, a SAFETY comment on each block. At workspace level use `deny`, since `forbid` can't be relaxed.
- `cargo test --workspace`.
- Clippy and the tests again with `-p prism-rust --features dev-offline`, so the dev-only code that release builds leave out still compiles and lints.
- `cargo deny check` (cargo-deny 0.22.3, needs Rust 1.95): advisories, licenses, bans (duplicates warn), sources (crates.io only). It covers cargo-audit 0.23.0's job, so skip that. Allow MIT, Apache-2.0, Apache-2.0 WITH LLVM-exception, ISC, BSD-2-Clause, BSD-3-Clause, Zlib, Unicode-3.0, MPL-2.0, CC0-1.0, MIT-0, Unlicense, CDLA-Permissive-2.0 and GPL-3.0-only (one of Slint's options).
- MSRV: `rust-toolchain.toml` and the workspace `rust-version` say the same release; bump on purpose when a dependency needs it. Slint 1.19.1 needs 1.95, iced 0.14.0 needs 1.88.

## Release profile

```toml
[profile.release]
lto = "fat"
codegen-units = 1
strip = "symbols"
panic = "unwind"   # a panicking job fails; the launcher stays up
[profile.dev.package."*"]
opt-level = 2      # dependencies optimized: software rendering and hashing stay usable in debug
```

- Keep `opt-level = 3`, because the software renderer is CPU-bound. Try `"s"` per package only where `cargo bloat --release --crates` shows a large crate that isn't on a hot path.
- Allocator: start with the system one. glibc's per-thread arenas can hold memory after a big download, so RSS stays high; measure first, then try `malloc_trim(0)` after large jobs or `mimalloc` 0.1.52.
- Ship third-party license texts generated by `cargo-about` 0.9.3; MIT and Apache require them in binary releases.

## Windows builds from WSL2

| | llvm-mingw in WSL, `x86_64-pc-windows-gnullvm` | Microsoft's files in WSL (`cargo-xwin`), `x86_64-pc-windows-msvc` | On Windows, `x86_64-pc-windows-gnu` |
|---|---|---|---|
| Needs | one tarball and a Rust target; no sudo, nothing installed on Windows | Microsoft's CRT and SDK, under a licence the owner rejected | rustup and llvm-mingw's zip on Windows |
| Result | works since 2026-12-22, at the first try. UCRT, DWARF symbols that WinDbg can't read. aws-lc-rs builds as it is, with llvm-mingw's clang and the NASM objects aws-lc-sys carries (rustls turns that feature on): no NASM, CMake or variable | never tried ([decisions.md](decisions.md)) | never needed, never tried |

- **Recommended, and what "the route in brief 04" means:** llvm-mingw 20261215 through `cargo xtask win`. Once per machine: `llvm-mingw-20261215-ucrt-ubuntu-22.04-x86_64.tar.xz` from the mstorsjo/llvm-mingw releases on GitHub, SHA-256 `7f4e94c4c3a22644d55d161c15c3c0cb4aae2373a83af87e460bb8c0af7058be`, unpacked in `~/.local/share/llvm-mingw/` (621 MB; `PRISM_RUST_LLVM_MINGW` names another folder); then, in the repo, `rustup target add x86_64-pc-windows-gnullvm`. xtask puts its `bin` on `PATH` for cargo alone.
- `cargo xtask win [--release] [--build-only] <args>` builds both programs, copies them with a `portable.txt` to `%LOCALAPPDATA%\PrismRustDev` (`PRISM_RUST_WIN_DIR`, a path as WSL sees it, names another folder) and runs the dev CLI there. Its exit code and output come through; Windows lines end in `\r\n`. Paths among `<args>` are Windows paths. A variable set in WSL reaches the build, not the program on Windows, unless `WSLENV` names it.
- `cargo xtask win test [-p <package>] [<name>] [-- <test options>]` runs tests on Windows, the core's by default. It skips `snapshot_` tests, because insta looks for its files by their path in WSL; the tests in `crates/cli/tests/` can't run there for the same reason. The core's take 29 s against 1 s on Linux: the offline tests connect to a local port that is taken but not listened on, and there each try takes 2 s to fail.
- **The programs need only DLLs that Windows 10 and newer ship.** rustc 1.100.1 links llvm-mingw's libunwind statically for this target. A crate with C++ in it could bring `libc++.dll`: after adding one, run `llvm-readobj --coff-imports <exe>` (in llvm-mingw's `bin`) and look for `libc++.dll`, `libunwind.dll` or `libwinpthread-1.dll`, which a player doesn't have. Whether each toolkit builds this way is unverified; the spike records it. Slint's Skia renderer is out: its docs require MSVC 2022.
- Measured 2026-12-22, `CARGO_BUILD_JOBS=8` on a busy machine: debug 2 min 56 s from nothing, 7 s after a change in core; release 1 min 54 s and 38 s. `prism-rust-cli.exe` is 161,888,256 bytes in debug and 5,737,984 in release; `prism-rust.exe`, still an empty `main`, 4,425,728 and 273,408. Measure from the dev folder on the Windows drive, not from the WSL share.
- Embed an application manifest (longPathAware, per-monitor-v2 DPI awareness, Common-Controls 6, asInvoker), an icon and version info with `embed-resource` 3.0.12 in `build.rs`. Prism's application manifest (program_info/prismlauncher.manifest.in in its repo) is the model.

## Packaging without CI

- Windows: a portable zip (exe, license, third-party notices, readme). No admin rights needed, which school and shared PCs require. An installer can come later with NSIS (`makensis` runs on Linux) or Inno Setup on Windows. cargo-packager lists NSIS and WiX, but not whether it builds them on Linux.
- Linux: a `tar.gz` with the binary, a `.desktop` file and an icon; `.deb` through `cargo-deb` 3.8.0; AppImage and Flatpak later (their runtime needs on current distros unverified). Build against an old glibc with `cargo zigbuild --target x86_64-unknown-linux-gnu.2.28` (0.25.1), since WSL's Ubuntu glibc is newer than many players'. Whether aws-lc-sys and each toolkit build under zigbuild is unverified. Not musl: winit loads X11 and Wayland libraries with dlopen.
- macOS, best-effort: build on a borrowed Mac. Players allow the unsigned app under Privacy & Security.
- `cargo xtask dist` builds, strips, zips, writes SHA-256 sums and prints sizes: one command per release.

## Traps

| Trap | What to do |
|---|---|
| Windows MAX_PATH | Rust's std adds the `\\?\` prefix to long paths itself (read in its source); whether Java, Forge installers and a child's working directory cope is unverified. Keep the default data path short, warn past about 200 characters, and pass Java `dunce` paths. |
| `!` in a path | Prism warns that Java mishandles `!` in a folder path and the game may crash (`launcher/FileSystem.cpp`). Warn the same way. |
| Installation names | Modpack titles carry `:`, `?`, trailing dots, `CON`, `NUL`. Folders get a generated id; the title stays in `installation.toml`. |
| File locks, antivirus | Renames and deletes fail while the game or a scanner holds a file: retry with backoff (100 ms to 2 s, 5 tries). Refuse mod changes while the installation runs. Controlled Folder Access blocks writes under Documents, so never default there. |
| Temp files on another volume | A rename across volumes fails; create temp files in the destination folder. |
| Separators | Join paths with `Path::join`. The classpath separator is `;` on Windows and `:` elsewhere (`${classpath_separator}` in version JSON); `std::env::join_paths` rejects entries containing it. Zip and Maven paths use `/`. |
| Zip-slip | Modpack zips and mrpack `path` fields can hold `..` or absolute paths. Use `enclosed_name()`, check the joined path stays inside the target, and don't follow symlinks while extracting. |
| Runtime links and modes | Mojang's runtime manifest has `link` entries and `executable: true` files. Create the links on Unix (Prism's code marks them Unix-only; on Windows, symlinks need Developer Mode) and set mode 755 after the rename. |
| Console windows | The GUI exe needs `#![windows_subsystem = "windows"]`. Start `javaw.exe`, or set `CREATE_NO_WINDOW` (0x08000000) with `creation_flags` on any console child. |
| Pipes | Drain the game's stdout and stderr continuously; a full pipe stalls the game. Detect exit by waiting on the process, not by EOF, because a grandchild can inherit the pipe and hold it open. |
| Zombies | `std::process::Child` has no `Drop`; on Unix an unwaited child stays a zombie. `tokio::process` reaps; still call `wait()`. |
| Inherited environment | Prism strips `JAVA_TOOL_OPTIONS`, `_JAVA_OPTIONS`, `JAVA_OPTIONS`, `JAVA_HOME`, `JRE_HOME`, `CLASSPATH`, `JAVA_ARGS`, `CONFIGPATH` and its own `LD_LIBRARY_PATH` and `LD_PRELOAD` before starting Java (`launcher/java/JavaUtils.cpp`). Do the same. |
| Blocking the runtime | `std::fs`, hashing, zip and keyring calls inside async tasks stall downloads. `tokio::fs` costs a thread hop per call, so batch small-file work in `spawn_blocking`. |
| Clock skew | A wrong clock (a dead CMOS battery) makes valid certificates look expired or not yet valid. Map those TLS errors to ClockWrong and say "check your date and time". |
| Proxies | reqwest's `system-proxy` reads env vars and OS settings; the game needs its own flags, such as `-Djava.net.useSystemProxies=true`. |
| Keyring limits | Credential Manager caps a secret at 2,560 bytes and the store crate enforces it: store only the refresh token, keep access tokens in memory. Without a Secret Service daemon (WSL, bare window managers) the Linux store fails. Tokens never go to a file (repo rule): keep them for this session only and tell the player sign-in won't be remembered. |
| Token in logs | The access token is on the game's command line. Redact it in logs, crash files and "Copy details". |
| Offline UUIDs | The game uses Java's `nameUUIDFromBytes("OfflinePlayer:" + name)`, MD5 with no namespace. `Uuid::new_v3` adds a namespace and gives another id; build it with `uuid::Builder::from_md5_bytes`. |
| Command-line length | Windows caps a command line at 32,767 characters and modded classpaths get close; [launching.md](launching.md) covers `@argfile`. |
| Two launchers | Two copies writing one data folder corrupt state. Hold an `fs4` lock; the second copy says so and exits. |
| `set_var` | Edition 2024 makes `std::env::set_var` unsafe. Set renderer variables only at the top of `main`, before any thread, or relaunch with the variable set. |
| SmartScreen | Unsigned downloads get "Windows protected your PC", and reputation restarts each release. Microsoft Artifact Signing's Basic tier includes 5,000 signatures a month; its price didn't render on Microsoft's page (third parties say US$9.99), and Microsoft Q&A answers (unverified) say individuals qualify only in the USA and Canada. SignPath's free OSS program promises "a valid, automated build" from the repo, which no-CI likely rules out. For now, document "More info, Run anyway". |
| HiDPI | winit reports per-monitor scale. Software rendering cost grows with physical pixels: a 4K panel has 4 times the pixels of 1080p. Test at 100%, 150% and 200%, and with two monitors at different scales. |
| Build-time secrets | Prism sets its Microsoft client id and CurseForge key as CMake cache values. Read ours from the environment at build time; never commit them. |

## Sources

- crates.io API, `https://crates.io/api/v1/crates/<name>`, read 2026-12-21; Rust channel manifest https://static.rust-lang.org/dist/channel-rust-stable.toml
- reqwest 0.13.5 Cargo.toml https://github.com/seanmonstar/reqwest/blob/v0.13.5/Cargo.toml ; ureq 3.6.0 Cargo.toml https://github.com/algesten/ureq/blob/3.6.0/Cargo.toml
- aws-lc-rs build requirements https://github.com/aws/aws-lc-rs/blob/main/book/src/requirements/windows.md
- zip 9.10.0, uuid 1.29.3 and windows-native-keyring-store 1.1.0 crate sources from crates.io; keyring-rs README https://github.com/open-source-cooperative/keyring-rs
- dirs README https://codeberg.org/dirs/dirs-rs ; Rust std long paths https://github.com/rust-lang/rust/blob/master/library/std/src/sys/path/windows.rs
- Slint `spawn_local` and Tokio notes https://docs.rs/slint/latest/slint/fn.spawn_local.html ; iced 0.14 `Task` https://docs.rs/iced/0.14.0/iced/struct.Task.html
- Prism Launcher source https://github.com/PrismLauncher/PrismLauncher (launcher/Application.cpp, launcher/FileSystem.cpp, launcher/java/JavaUtils.cpp, launcher/java/download/ManifestDownloadTask.cpp, program_info/prismlauncher.manifest.in, CMakeLists.txt)
- Slint Skia build notes https://docs.slint.dev/latest/docs/slint/guide/backends-and-renderers/backends_and_renderers/
- llvm-mingw releases https://github.com/mstorsjo/llvm-mingw/releases ; the target's page https://doc.rust-lang.org/rustc/platform-support/windows-gnullvm.html ; cargo-zigbuild README https://github.com/rust-cross/cargo-zigbuild ; cargo-packager README https://github.com/crabnebula-dev/cargo-packager
- Artifact Signing eligibility https://learn.microsoft.com/en-us/answers/questions/5810735/cant-create-a-new-trusted-signing-individual-ident ; pricing https://azure.microsoft.com/en-us/pricing/details/artifact-signing/
- SignPath Foundation terms https://signpath.org/terms

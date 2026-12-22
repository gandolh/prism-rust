# Task 05: Game files for 1.13 and newer

**Depends on:** brief 03, in `done/`.

**Builder:** Sonnet: launching.md pins the format down and briefs 02 and 03 built the engine and the rules; this is careful, narrow work on settled patterns.

**Before you start:** run `brief-board guide`.

## Context

After brief 03 version JSONs load and rules evaluate. This brief puts on disk everything a 1.13-or-newer
version needs: the client jar, the libraries, natives in both styles, the asset index and its objects, and
the logging config, as one install plan through brief 02's engine. At the end `prism-rust-cli install
26.4.1` downloads every file the game needs; brief 07 starts it. Java runtimes are brief 06's; versions
1.7.10 to 1.12.2 are brief 12's. This brief and brief 06 both work in core: they run one after the other,
not side by side.

Read [launching.md](../../wiki/launching.md) (Libraries, Assets, Logging config, the classpath dedupe rule
in Classpath and spawning, Traps) and [engineering.md](../../wiki/engineering.md) (Download engine, Data
folder, the zip-slip trap).

Prism, for concepts only: `launcher/minecraft/Library.cpp` (maven paths, classifier natives),
`launcher/minecraft/update/LibrariesTask.cpp`, `launcher/minecraft/update/AssetUpdateTask.cpp`,
`launcher/minecraft/AssetsUtils.cpp` (the index and its objects), `launcher/minecraft/launch/ExtractNatives.cpp`
(extraction with excludes).

## Decisions

- **Scope:** versions whose JSON has `arguments` (1.13, its snapshots and everything after). Older ones are
  Unsupported: "Minecraft <id> comes in a later update of Prism Rust." An asset index marked `virtual` or
  `map_to_resources` is refused the same way (only versions before 1.7.3 have one).
- **Entry point:** `install::install(version, rule_ctx, paths, client, options, job_ctx) -> Result<InstallReport,
  Error>`. The rule context comes from the caller: the dev CLI passes the host's platform here; brief 07
  passes the Java runtime's. This brief never calls `crates/core/src/java/`.
- **Libraries** (`crates/core/src/install/libraries.rs`): `resolve(version, rule_ctx) -> ResolvedLibraries { classpath:
  Vec<LibraryFile>, natives: Vec<NativeJar> }` is the one place library rules are evaluated; brief 07's
  classpath reads it. Merged order kept; duplicates removed by path (1.16.5 lists `org.lwjgl:lwjgl:3.2.2`
  twice: one classpath entry, its natives still extracted). The path comes from `downloads.artifact.path`;
  without `downloads`, from the maven name (`group` dots to slashes, then
  `artifact/version/artifact-version[-classifier].jar`, a trailing `@ext` changing the extension) with the
  library's `url` or the libraries host as the base, for loader profiles later.
- **Natives style** is read from the data, never from version ids. A library with a `natives` map is
  classifier style: take `natives[os]`, replace `${arch}` with `64` or `32` from the runtime's bitness,
  download `downloads.classifiers[<that key>]`, keep it off the classpath, extract it at launch. A library
  whose name carries a `natives-` classifier is artifact style: on the classpath, never extracted. Artifact
  natives that name another architecture than the runtime's (`-x86`, `-arm64`) are skipped; the plain
  `natives-<os>` jar is always kept (it is x86_64, and LWJGL picks inside the jar).
- **Extraction** (`crates/core/src/install/natives.rs`): `prepare_natives_dir(dir)` empties the folder and creates `java`,
  `jna`, `lwjgl` and `netty` inside (26.2-snapshot-1 and later point there; harmless before).
  `extract_natives(jars, dir)` unzips classifier jars into it, skipping entries under any `extract.exclude`
  prefix, with zip-slip protection: `enclosed_name()`, the joined path must stay inside `dir`, symlinks are
  never written. Brief 07 calls both before each start and deletes the folder after the game exits.
- `zip` 9.10.0 with `default-features = false` and `features = ["deflate-flate2-zlib-rs"]`, as engineering.md says.
- **Client jar** (`crates/core/src/install/client_jar.rs`): `versions/<id>/<id>.jar` from `downloads.client`.
- **Assets** (`crates/core/src/install/assets.rs`): the index is fetched first (it lists the objects) into
  `assets/indexes/<assetIndex.id>.json`, checked against `assetIndex.sha1` and `size`; objects go to
  `assets/objects/<first two hex>/<hash>` from the resources host, deduped by hash.
- **Logging config** (`crates/core/src/install/logging.rs`): `logging.client.file` into `assets/log_configs/<id>`; returns
  the argument with `${path}` filled for brief 07. Always installed when the JSON lists one: it is Mojang's
  Log4Shell fix (launching.md).
- **One plan** (`crates/core/src/install/plan.rs`): client jar, libraries, classifier natives, objects and the log config go
  into one engine run with `Stage::DownloadingGame`, so the progress has one files and bytes total. Quick
  verify by default; `--repair` uses Full.
- **Dev CLI** `install <version> [--repair]`: loads the version (brief 03), takes the data lock, installs
  with the host's platform, prints one line a second ("Downloading game files: 1,234 / 3,912 files, 120 /
  485 MB"), then "Minecraft <id> is installed (N files checked, M MB downloaded)." Errors print brief 01's
  sentences (Offline, ServerDown, DiskFull, Corrupted, NoPermission, FileInUse) or this brief's.

## Files you OWN

- `crates/core/src/install/` (`mod.rs`, `plan.rs`, `libraries.rs`, `natives.rs`, `assets.rs`, `client_jar.rs`,
  `logging.rs`), their tests and snapshots, `crates/core/Cargo.toml`, the module line in `crates/core/src/lib.rs`
- `crates/cli/src/cmd/install.rs` and its line in `crates/cli/src/main.rs`
- Root `Cargo.toml` (`[workspace.dependencies]` only), `Cargo.lock`
- `corpus/wiki/launching.md` (only to correct what the live install proves wrong), `corpus/wiki/status.md`,
  `corpus/log.md`

## Files you must NOT touch

`crates/core/src/meta/`, `crates/core/src/net/`, `crates/core/src/task.rs`, `crates/core/src/java/` (brief 06),
`crates/core/src/launch/` (brief 07), `xtask/` (fixtures are brief 03's: if one is missing, report it),
`LICENSE`, `README.md`.

## What to do

1. `crates/core/src/install/` per Decisions; `InstallReport { files_checked, files_downloaded, bytes_downloaded, classpath,
   natives, log_argument }`, so brief 07 doesn't resolve twice.
2. The `install` command.
3. Tests, no network:
   - `insta` snapshots (tests named `snapshot_*`, brief 03's rule) of `resolve` for 1.16.5 (classifier natives) and 26.4.1 (artifact natives) with
     Windows x86_64, Linux x86_64 and macOS aarch64 contexts: classpath paths in order, natives jars. 1.16.5
     has LWJGL once on the classpath; the aarch64 snapshot keeps `natives-macos-arm64` and the plain jar.
   - Maven paths: plain, with a classifier, with `@zip`.
   - Extraction: a zip built in the test with a `META-INF/` entry, an ordinary file and a `../escape` entry:
     the first is skipped, the second written, the third refused (Corrupted) with nothing outside `dir`.
   - Plan and engine through `Endpoints::mock`: a synthetic version JSON (two libraries, one classifier
     native, a client jar, an index of three objects, two sharing a hash, a log config), its bodies served
     with sha1s the test computes; everything lands in the official layout; a second Quick run makes no request.
   - The 1.12.2 fixture is refused with the later-update sentence.
   - A live `#[ignore]` test, `live_install_vanilla`: installs the current release (`latest.release`) and
     1.16.5 into a temp data folder, then a separate pass rehashes every planned file against the version
     JSON's sha1 and size (not the engine's own check).

## Acceptance

- [x] `cargo xtask check` passes.
- [x] `cargo test -p prism-rust-core -- --ignored live_install_vanilla` passes against Mojang; the outcome
      notes the time taken and the MB downloaded.
- [x] `cargo run --release -p prism-rust-cli -- install 26.4.1` succeeds; a second run downloads 0 MB, and its
      wall time (measured with `time`) goes in the outcome note.
- [x] `cargo run -p prism-rust-cli -- install 1.12.2` exits 1 with "Minecraft 1.12.2 comes in a later update
      of Prism Rust."
- [x] `bash corpus/lint.sh` passes.

## Outcome (2026-12-22)

Built. `cargo xtask check` passes with 137 tests, 18 of them new: 17 in core's `install` and one in the dev CLI.

**Against Mojang on 2026-12-22:** `live_install_vanilla` passed: 26.4.1 (5,474 files rehashed, 613 MB) and 1.16.5
(2,640 files, 398 MB), 1,011 MB downloaded in 135 s. `install 26.4.1` downloaded 613 MB; the second run downloaded
0 MB in 1.4 s under `time` through `cargo run --release`, 0.3 s for the binary alone. `--repair` on the same folder
took 3.2 s and downloaded nothing. `install 1.12.2` exits 1 with the later-update sentence. `cargo xtask win test -p
prism-rust-core` passed on Windows too.

**The public API of core (`install`):**

```rust
install(&Version, &RuleContext, &DataPaths, &Client, &InstallOptions, &JobContext) -> Result<InstallReport, Error>  // async
struct InstallOptions { concurrency: u8, verify: Verify }                      // Verify::Full is repair
struct InstallReport { files_checked, files_downloaded, bytes_downloaded: u64,
    classpath: Vec<PathBuf>, natives: Vec<NativeArchive>, log_argument: Option<String> }
libraries::resolve(&Version, &RuleContext) -> Result<ResolvedLibraries, Error>
struct ResolvedLibraries { classpath: Vec<LibraryFile>, natives: Vec<NativeJar> }
struct LibraryFile { path: String, url: Option<Url>, sha1: Option<Hash>, size: Option<u64> }   // path relative, with /
struct NativeJar { file: LibraryFile, exclude: Vec<String> }
natives::NativeArchive { path: PathBuf, exclude: Vec<String> }
natives::prepare_natives_dir(&Path) -> Result<(), Error>                       // blocks
natives::extract_natives(&[NativeArchive], &Path) -> Result<(), Error>         // blocks
```

- `InstallReport.classpath` is absolute: the libraries in their order, then the client jar. `natives` holds
  absolute paths, ready for `extract_natives`. `log_argument` is the whole Java argument.
- `files_checked` counts the asset index too. A complete install makes no request.
- A version without `arguments`, or with a `virtual` or `map_to_resources` index, is Unsupported.
- The index downloads under `Stage::Preparing`, the rest under `Stage::DownloadingGame`.

**Not as the brief says:** `resolve` returns a `Result`, so a path that would leave the libraries folder, or a
library name that isn't a Maven one, is an error. The dev CLI takes the data lock before it loads the version,
because loading writes the data folder. `crates/cli/src/cmd/mod.rs` has the module line.

**Not covered:** natives extraction ran only on zips built by tests, never on a Mojang jar: brief 07 is the first
caller. Nothing was installed on Windows or macOS.

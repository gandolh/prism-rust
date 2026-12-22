# Task 02: The HTTP client and the download engine

**Depends on:** brief 01, in `done/`.

**Builder:** Opus: concurrency, retries, resume and cancel are where downloads go wrong, and every install after this runs through the engine.

**Before you start:** run `brief-board guide`.

## Context

Brief 01 left the workspace, the data folder, error kinds and safe writes. This brief adds the job model
(progress, events, cancel), one HTTP client with the launcher's User-Agent, every base URL, the build-time
values, and the download engine: bounded parallel downloads, hashing while streaming, a rename only after
the hash matches, retries and resume for big files. At the end a hidden
dev CLI command downloads a real file from Mojang and checks it. The player sees nothing yet; every
install after this runs through it.

Read [engineering.md](../../wiki/engineering.md) (Download engine; Keeping the UI thread free; the traps on
clock skew, proxies, temp files and blocking the runtime) and [architecture.md](../../wiki/architecture.md)
(Jobs; Secrets, endpoints, User-Agent).

Prism, for concepts only: `launcher/net/NetJob.cpp` (one job, many requests, a cap),
`launcher/net/Request.cpp` (retries, and 429 with `Retry-After` at lines 224 to 245),
`launcher/net/FileSink.cpp` (write a temp, then move), `launcher/net/ChecksumValidator.h` (hash while
receiving), `launcher/ExponentialSeries.h`, `launcher/tasks/ConcurrentTask.cpp`, `launcher/tasks/Task.h`.

## Decisions

- **Jobs** (`task.rs`): `JobId(u64)`; `Progress { stage, files_done, files_total, bytes_done, bytes_total }`;
  `Stage` `Preparing`, `Verifying`, `Downloading`, `DownloadingGame`, `DownloadingJava`,
  `InstallingLoader(&'static str)` (the loader's display name, for brief 16), `Starting`, so no later brief
  edits `task.rs` (not `#[non_exhaustive]`: brief 09 matches every stage); `JobEvent { Warning(String),
  Log(String), Finished, Failed { kind, message } }`; `JobContext { progress: watch::Sender, events:
  mpsc::Sender (capacity 256), cancel: CancellationToken }`. `Warning` and `Log` go out with `try_send`:
  when the channel is full they are dropped and counted, and the count is logged when the job ends.
  `Finished` and `Failed` use `send().await`. A send error (receiver gone) is ignored. Whoever holds
  `events` drains it: the dev CLI's progress loop prints each event; the app's job reader is brief 09's.
  `spawn_job(handle, |ctx| async move { .. }) -> JobHandle<T>`
  with `id`, `progress` (a `watch::Receiver`), `events`, `cancel` and `wait(self) -> Result<T, Error>`. A
  panic inside a job is Other ("the job stopped unexpectedly") plus a `Failed` event; the process stays up.
  Progress moves with `send_modify` per chunk: cheap, and readers poll it.
- **Build values** (`build_info.rs`): `BuildInfo { version: env!("CARGO_PKG_VERSION"), ua_contact:
  option_env!("PRISM_RUST_UA_CONTACT"), msa_client_id: option_env!("PRISM_RUST_MSA_CLIENT_ID"),
  curseforge_key: option_env!("PRISM_RUST_CURSEFORGE_API_KEY") }`. Its `Debug` prints `set` or `unset` for
  the two secrets, never a value. Cargo rebuilds when these variables change.
- **User-Agent:** `PrismRust/<version>`, plus ` (+<contact>)` when the contact is set; nothing else. Built by a
  function that takes the contact as a value, so tests don't depend on the build environment.
- **Endpoints** (`endpoints.rs`): one `Url` per service host, each default copied from the wiki page that
  names it, never typed from memory: Mojang's piston-meta, piston-data, launchermeta, resources and
  libraries hosts ([launching.md](../../wiki/launching.md), [java-runtime.md](../../wiki/java-runtime.md));
  Microsoft login, Xbox user and XSTS, Minecraft services ([sign-in.md](../../wiki/sign-in.md)); Fabric meta and
  maven, Quilt meta, the Forge and NeoForge mavens ([mod-loaders.md](../../wiki/mod-loaders.md) and its Forge
  pages); Modrinth API and CDN, CurseForge API and CDN ([mod-platforms.md](../../wiki/mod-platforms.md),
  [mod-platforms-curseforge.md](../../wiki/mod-platforms-curseforge.md)). log.md marks the loader and platform
  pages unreviewed: their own briefs confirm those values. `Endpoints::resolve(&Url)` rewrites a URL on a
  default host to the configured base, so absolute URLs inside Mojang's JSON follow an override.
  `Endpoints::mock(base)` maps every host to `<base>/<host>/` and turns on strict mode, which refuses any
  URL on another host: unit tests can't reach the network by accident.
- **Client** (`crates/core/src/net/client.rs`): one `reqwest` 0.13.5 client with its default features (rustls,
  `rustls-platform-verifier`, aws-lc-rs, `system-proxy`). Bodies are read with `Response::chunk()` and JSON is
  parsed with `serde_json::from_slice`, so no `stream` or `json` feature. Connect timeout 10 s,
  `read_timeout` 30 s, no total timeout; both settable for tests. Methods: `get_bytes`, `get_json::<T>`,
  `get_conditional(url, etag, last_modified) -> Fresh { bytes, etag, last_modified } | NotModified` (brief
  03's metadata cache uses it), and the streaming call the engine uses. Every URL goes through `resolve`.
- **Error mapping**, one function in `client.rs` taking `&(dyn std::error::Error + 'static)`: DNS and
  connect failures and timeouts are Offline; 5xx after retries, and 404 or 403 on every URL, are
  ServerDown with the URL in the detail; file errors go through `ErrorKind::from_io`. ClockWrong: walk
  `source()`, and at each link that downcasts to `std::io::Error` also downcast its `get_ref()` to
  `rustls::Error` (tokio-rustls wraps TLS failures as `io::Error::new(InvalidData, rustls::Error)`, and
  `io::Error::source()` skips the wrapped error itself). `InvalidCertificate` with `CertificateError::Expired`,
  `ExpiredContext { .. }`, `NotValidYet` or `NotValidYetContext { .. }` is ClockWrong. So `rustls`, already
  in the tree through reqwest, becomes a direct dependency at the same version, with an engineering.md row.
- **Engine** (`crates/core/src/net/download.rs`): `download(client, items, options, ctx) -> Result<DownloadReport, Error>`;
  `DownloadItem { urls: Vec<Url>, dest, size: Option<u64>, hash: Option<Hash>, executable: bool }`;
  `Hash::Sha1([u8; 20]) | Hash::Sha512([u8; 64])`; `DownloadOptions { concurrency (settings, 1 to 16),
  verify: Quick | Full, stage, retry_delays (0.5, 2 and 8 s), resume_threshold (8 MiB) }`;
  `DownloadReport { files_checked, files_downloaded, bytes_downloaded }`. Callers build items with
  `DownloadItem::new(urls, dest)` and setters (`size`, `hash`, `executable`), never a struct literal, so
  brief 18 adds a field without editing them.
- **Planning pass:** items are deduped by `dest` (one dest with two hashes is Other: a bug). Quick skips a
  file whose size matches and whose (path, size, mtime) is in the verify index; a file present but not in
  the index is hashed once and kept if it matches. Full rehashes everything ("repair"). Hashing runs in
  `spawn_blocking`.
- **Verify index** (new `crates/core/src/net/verify.rs`): `verify-index.tsv` in the cache folder, one line per file (size,
  mtime in nanoseconds, hash, absolute path), loaded once per job and written with `fs::write_atomic` at
  its end. Losing it costs one rehash.
- **Transfers:** one `Semaphore` with `concurrency` permits, tasks in a `JoinSet`. Each body streams into
  `NamedTempFile::new_in(<dest's folder>)` while the hasher updates per chunk; size and hash must match
  before `persist`; mode 0755 after the rename when `executable` (Unix). A mismatch deletes the file and
  downloads once more, then fails Corrupted. A file without a hash is accepted and logged.
- **Retries:** 3 more attempts after 0.5, 2 and 8 s, jittered by up to 20% from the clock's nanoseconds (no
  random crate), on connect errors, timeouts, 5xx and 429. 429 honours `Retry-After` in seconds, capped at
  60 s; an HTTP-date value counts as 8 s. 404 and 403 move to the next URL without retrying.
- **Resume**, only for a known size over 8 MiB: the body streams into `cache/partial/<hash>.part`; a later
  attempt rehashes the part, sends `Range: bytes=N-` and accepts only 206 (a 200 starts over). When done,
  the part is renamed into place, or, when the cache is on another volume (Linux's XDG cache can be),
  copied to a temp in the destination folder and renamed. Parts older than 7 days go when a job starts.
- **Cancel:** checked at every await; a cancelled job returns Cancelled with no temp file beside any
  destination and no half-written state file. A part over 8 MiB stays in `cache/partial/` for resume;
  that folder is cache, safe to delete.
- **No files cache here:** brief 18, its first user, adds `crates/core/src/net/files_cache.rs`, a
  `use_files_cache` field on `DownloadItem` and the engine's hook for it.
- **aws-lc-sys** builds with this machine's `cc` (gcc, no CMake, no NASM). If its build asks for CMake, use
  CMake's official Linux release tarball unpacked under the home folder, on `PATH` for the build only, and
  write that into engineering.md. If it still fails, stop and report; don't switch the crypto provider.
- **Dev CLI:** hidden `download <url> <sha1> [--to <path>]`, saving to `--to` or else the current folder
  under the URL's file name, printing progress once a second and the result. It exists to test the
  engine against real servers.

## Files you OWN

- `crates/core/src/task.rs`, `crates/core/src/build_info.rs`, `crates/core/src/endpoints.rs`, `crates/core/src/net/`
  (`mod.rs`, `client.rs`, `download.rs`, `verify.rs`), their tests; `crates/core/Cargo.toml`;
  the module lines in `crates/core/src/lib.rs`
- `crates/cli/src/cmd/download.rs` and its line in `crates/cli/src/main.rs`
- Root `Cargo.toml` (`[workspace.dependencies]` only), `Cargo.lock`
- `corpus/wiki/architecture.md` (the 02 row: add `verify.rs`), `corpus/wiki/engineering.md` (a `rustls` row; crate rows if a
  version or feature changed; the aws-lc-sys note), `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

Brief 01's modules (beyond the module lines), `xtask/`, `LICENSE`, `README.md`, the other wiki pages.

## What to do

1. Add `tokio` (rt-multi-thread, time, sync, fs, macros), `tokio-util`, `reqwest`, `serde_json`, `sha1`,
   `sha2`, and `wiremock` as a dev-dependency, at engineering.md's versions.
2. `task.rs`, `build_info.rs`, `endpoints.rs`, `crates/core/src/net/` per Decisions.
3. The hidden `download` command: takes the data lock, uses `concurrent_downloads` from settings, prints
   "Downloaded <file> (N MB)" or the error's sentences from brief 01.
4. Tests with `wiremock`, no network: 500 then 200 succeeds; a bad body then a good one succeeds, two bad
   ones fail Corrupted and leave no file; a stalled body (a delay past a 200 ms read timeout) is retried;
   resume: a part exists, the server answers the `Range` request with 206, the final hash matches; a 200 to
   the `Range` request restarts cleanly; 429 with `Retry-After: 1` waits a second, then succeeds; 404 on the
   first URL falls through to the second; cancel after the first chunk of a slow body returns Cancelled
   and leaves the destination folder empty; Quick makes no request for a file already in the index
   (`expect(0)`); Full replaces a damaged file; requests in flight never exceed the setting; the
   User-Agent with and without a contact; strict endpoints refuse an unlisted host; `resolve` rewrites a
   piston-data URL to the mock; a refused connection is Offline; ClockWrong on the real chain's shape (an
   outer error whose source is `io::Error::new(InvalidData, ..)` wrapping `rustls::Error::InvalidCertificate`
   with `Expired`, then with `NotValidYetContext`), and the same rustls error without the `io::Error` layer;
   a job whose receiver is dropped runs to the end; 300 warnings to a slow reader drop some, count them,
   and `Finished` still arrives.

## Acceptance

- [x] `cargo xtask check` passes.
- [x] A real download from Mojang: take the `raw` url and sha1 of the runtime's modules file (about 66 MB, the largest
      file) from the Linux `java-runtime-epsilon` manifest that java-runtime.md's index points to, then run
      `cargo run --release -p prism-rust-cli -- download <url> <sha1>` under `/usr/bin/time -v`. It succeeds,
      and its maximum resident set size stays under 64 MB, which shows the body was streamed, not held.
      The number goes in the outcome note.
- [x] The same command with a wrong sha1 exits 1 with the Corrupted sentences and leaves no file.
- [x] `bash corpus/lint.sh` passes.

## Outcome (2026-12-22)

Built. `cargo xtask check` passes with 79 tests, 48 of them new: 46 in core's modules and 2 in
`crates/cli/tests/download.rs`, which run the built dev CLI.

**Acceptance, against Mojang:** `lib/modules` of `java-runtime-epsilon` 25.0.5.1-1 for Linux, 66,417,332
bytes, on 2026-12-22. `cargo run --release` under `/usr/bin/time -v` succeeded in 6 s with a maximum resident
set of 63,860 kB. That is cargo's own peak: `cargo run --release -- paths`, which downloads nothing, shows
63,788 kB. The CLI run by itself, downloading the file twice because the sha1 was wrong, peaked at 14,864 kB.
That run exited 1 with the Corrupted sentences and left no file, no partial download and no index. Measure
the built exe, not `cargo run`.

**Also tried by hand,** through the dev CLI: a 60 MB file onto a 20 MB disk (DiskFull, the disk empty again
afterwards); an expired certificate from a local TLS server whose CA was trusted through `SSL_CERT_FILE`
(ClockWrong, at once); a dead proxy (Offline after 11 s, the retries). Building with
`PRISM_RUST_UA_CONTACT` set recompiles core.

**The public API of core:**

```rust
// task
struct JobId(pub u64);
enum Stage { .. }                                // Default: Preparing
struct Progress { stage, files_done, files_total, bytes_done, bytes_total }   // Copy, u64 counts
enum JobEvent { Warning(String), Log(String), Finished, Failed { kind, message } }
struct JobContext { progress: watch::Sender<Progress>, events: mpsc::Sender<JobEvent>, cancel: CancellationToken, .. }  // Clone
JobContext::warn(&self, impl Into<String>)       // and log
JobContext::start_stage(&self, Stage, files_total: u64, bytes_total: u64)   // zeroes what is done
struct JobHandle<T> { id, progress: watch::Receiver<Progress>, events: mpsc::Receiver<JobEvent>, cancel, .. }
JobHandle::wait(self) -> Result<T, Error>        // async
spawn_job(&Handle, impl FnOnce(JobContext) -> impl Future<Output = Result<T, Error>>) -> JobHandle<T>
// build_info
struct BuildInfo { version, ua_contact, msa_client_id, curseforge_key }     // BuildInfo::current()
user_agent(contact: Option<&str>) -> String
// endpoints
struct Endpoints { piston_meta, piston_data, launcher_meta, resources, libraries, microsoft_login, xbox_user, xsts,
    minecraft_services, fabric_meta, fabric_maven, quilt_meta, forge_maven, neoforge_maven, modrinth_api,
    modrinth_cdn, curseforge_api, curseforge_cdn, .. }                      // each a Url
Endpoints::live() -> Result<Endpoints, Error>
Endpoints::mock(base: &str) -> Result<Endpoints, Error>
Endpoints::resolve(&self, &Url) -> Result<Url, Error>
// net::client, with net::Url
struct ClientOptions { connect_timeout, read_timeout, retry_delays: Vec<Duration> }     // Default
Client::new(Endpoints, user_agent: &str, ClientOptions) -> Result<Client, Error>        // Clone
Client::endpoints(&self) -> &Endpoints
Client::request(&self, Method, &Url) -> Result<reqwest::RequestBuilder, Error>
Client::send(&self, RequestBuilder) -> Result<reqwest::Response, Error>                 // async, like the rest
Client::get_bytes(&self, &Url) -> Result<Vec<u8>, Error>
Client::get_json::<T>(&self, &Url) -> Result<T, Error>
Client::get_conditional(&self, &Url, etag: Option<&str>, last_modified: Option<&str>) -> Result<Conditional, Error>
enum Conditional { Fresh { bytes, etag, last_modified }, NotModified }
kind_of(&(dyn std::error::Error + 'static)) -> ErrorKind
// net::download
enum Hash { Sha1([u8; 20]), Sha512([u8; 64]) }   // Hash::from_hex(&str) -> Option<Hash>; Display is hex
DownloadItem::new(Vec<Url>, impl Into<PathBuf>) -> DownloadItem
    .size(impl Into<Option<u64>>).hash(impl Into<Option<Hash>>).executable(bool)
struct DownloadOptions { paths: DataPaths, concurrency: u8, verify: Verify, stage: Stage, retry_delays, resume_threshold: u64 }
DownloadOptions::new(&DataPaths, concurrency: u8) -> DownloadOptions                    // Quick, Stage::Downloading
download(&Client, Vec<DownloadItem>, &DownloadOptions, &JobContext) -> Result<DownloadReport, Error>
struct DownloadReport { files_checked, files_downloaded, bytes_downloaded }
```

What the signatures don't say:

- `Failed`'s `message` is `Error::sentence()`; the details are in the error `wait` returns. `wait` closes the
  event channel first, so read `events` until `None`, then wait. A job can't end while 256 events sit unread.
- `Endpoints` holds hosts, and the paths (`v2/`, `releases/`) are the caller's. An `http://` URL on a listed
  host is asked for over https. Hosts this brief didn't list, such as `launcher.mojang.com`, the Quilt maven
  and `files.minecraftforge.net`, work as they are and are refused in a mock.
- A mock client also ignores the computer's proxy and refuses a redirect that leaves the mock.
- `send` tries again after a network failure, a 5xx or a 429 and hands back every other status, 404 and 400
  included, body unread. For one try only, call the request's own `send` and map its error with `kind_of`.
- `get_conditional` with an ETag or a date tries once, so a cached copy is used at once when there is no
  network. Without them it retries like the others, about 11 s until Offline.
- A reply that isn't the JSON asked for is Corrupted. A 4xx is ServerDown with the URL and the status.
- The engine sets `Stage::Verifying` while it looks at what is there, then `options.stage` with totals that
  count only what has to be downloaded. When nothing is missing, `options.stage` is never set.
- `files_checked` counts every file asked for, once per destination. `bytes_downloaded` is what came over
  the network, failed tries included.
- Full downloads again a file that has no hash, since nothing can prove it right. Quick keeps it when the
  size fits.
- A kept file with `executable` gets its mode too, in case a crash came between the rename and the mode.
- Bytes are hashed and written 256 KiB at a time on a blocking thread, so a small file takes one trip.
- Two downloads of the same big file at once, in one job or two, don't share a `.part`: the second does
  without one. A full disk deletes the `.part`, a cancel or a network failure keeps it.
- New files have mode 0600, except one that came through a `.part` on the same disk, which has the usual one.

**Not as the brief says:** `DownloadOptions` has a `paths` field, because `download` needs the cache folder and
its signature has no other place for it. After the retries on one URL run out, the next URL is tried, not
only after a 404 or a 403. architecture.md's row already listed `verify.rs`.

**Not covered by a test:** a panic inside a download task. The temp file deletes itself when it is dropped and
the engine turns the panic into an error, but nothing can make a task panic from outside. A launcher
that is killed leaves its `.tmp*` files beside their destinations, and nothing sweeps them.

**Traps:** wiremock sends a body in one piece and its `header` matcher splits values at commas (dates have
one); `serve` in `crates/core/src/net/download/tests.rs` is for replies that stall. The gate
fails on a dependency nothing uses, so a dependency and its first use go in one commit. `bool::then_some` builds
its value even when it is false, which once locked the engine against itself.

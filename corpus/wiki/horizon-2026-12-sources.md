---
summary: Sources for the Horizon page - the commit read, the files and issue reports behind each idea, the Microsoft, Modrinth and SignPath pages checked, the one experiment run, and what was not read. Read when an idea on that page is questioned or Horizon is looked at again.
updated: 2026-12-22
---

# Horizon: sources

For [horizon-2026-12.md](horizon-2026-12.md). Repository: https://github.com/horizon-rust/horizon at commit `cfe1c6047492f115947fb13477159dd870caa0e0` (2026-12-22). A shallow clone was read; nothing from it was built or run. Paths and `#numbers` below are Horizon's.

## By idea

| Idea | Horizon | Checked elsewhere |
|---|---|---|
| 1 File names | `launcher/src/browser.rs` lines 536 to 580; #18263 | Modrinth's version list for project `oMMOxJjh`; Microsoft, [naming files](https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file) and [file streams](https://learn.microsoft.com/en-us/windows/win32/fileio/file-streams). Not tried on Windows. The name seen is a modpack's; no mod jar with a `:` was looked for |
| 2 Smart App Control | `packaging/windows/README.md`; #10354, where a player reports both the installer and the zip blocked | Microsoft's [FAQ](https://support.microsoft.com/en-us/windows/security/threat-malware-protection/smart-app-control-frequently-asked-questions) |
| 3 Full Credential Manager | `launcher/src/account.rs` lines 1948 to 1964 | Nothing: Horizon calls the limit undocumented. #4313 and #4366, which it cites, weren't read |
| 4 Xbox codes | #17583, #23005 | |
| 5 Rotated token | `launcher/src/account.rs` line 996 | Microsoft, [refresh tokens](https://learn.microsoft.com/en-us/entra/identity-platform/refresh-tokens): they "replace themselves with a fresh token upon every use", and the old one isn't revoked. The page doesn't single out personal accounts |
| 6 One bad setting | #23492 | our `crates/core/src/settings.rs` |
| 7 `eula.txt` | #23494 | |
| 8 The wait before Play | #21246; `docs/microsoft-account.md`, from line 122 | |
| Data lock | #8372; `launcher/src/worlds.rs` lines 16 to 25 | the experiment below |
| Screen readers | `roadmap/roadmap.toml` line 788; #4537 | [ui-toolkit.md](ui-toolkit.md) |
| Downloads | `launcher/src/downloads.rs` lines 66 to 68 | |
| GPUI | #24967 (memory, and frames lost to hashing), #23691 (blank buttons), with their comments | |
| Signing | `packaging/windows/README.md` | [SignPath's terms](https://signpath.org/terms) |
| IPv4 fallback | #15013 | hyper-util 0.1.22, `connect/http.rs` line 229 |

## The experiment

A 40-line Rust program with the standard library's file lock, on Linux under WSL, Rust 1.95.0. One thread starts `/bin/true` in a loop. The other locks a file, closes it, opens it again and tries to lock. Four runs of 4 seconds, alternating without and with an explicit unlock. The machine was busy (load about 38), so the counts show that it happens, not how often it would for a player.

## Read

`launcher/README.md`, `docs/microsoft-account.md`, `docs/play-with-friends.md`, `docs/launcher-benchmark.md`, `docs/launcher-accessibility.md`, `docs/build-times.md` (part), `AGENTS.md`; the launcher's code for starting Java, loaders, the Forge installer, Java runtimes, Mojang's files and downloads; the opening notes of about 20 other modules; the text of 305 issues found by search, and the comments of eight.

## Not read

Most of `launcher/src/` (about 225,000 lines, much of it for Horizon's own game), the game itself, `docs/hosting.md`, `docs/security.md`, the comments of the other issues, pull requests, and the history before this commit. An idea missing from the page may still be in there.

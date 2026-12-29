# Task 37: A crash file that the launcher opens holds no access token

**Depends on:** none. Build it before brief 15, which brings the first real token.

**Builder:** Opus: a promise about a secret, with a trial of what Java really writes.

**Before you start:** run `brief-board guide`.

Filed 2026-12-29 from the open todos of this project, after each was read again in the code. Line numbers are from
that day.

## Context

When Java itself crashes, it writes a report that lists the command line it was started with, and the player's access
token is on that line. The launcher offers to open that report. It will open a copy with the token hidden, and leave
Java's own file as it is.

From the todo `a-java-crash-file-may-hold-the-access-token`. `diagnose` picks the crash file and hands out its path as
it is (`crates/core/src/launch/crash.rs:85`, `:97-101`). The Play screen takes that path
(`crates/app/src/screens/play.rs:217`) and the window opens it through `crates/app/src/outside.rs`, the one place that
opens a file. The dev CLI prints it (`crates/cli/src/cmd/launch.rs:129`). Our own files are masked: `OutputFile` runs
every line through the `Mask` of the start (`crates/core/src/launch/game_log.rs`, `crates/core/src/launch/mask.rs`).
`corpus/wiki/engineering.md` asks for the same in crash files, in its row "Token in logs". Read in the code, not
tried: no real account can sign in yet.

## Decisions

All settled. None is open.

- **The rule sits in the core, where the file is picked,** so the window, the dev CLI and anything later get the safe
  path. `diagnose` takes the `Mask` of the start.
- **It holds for whichever file was picked,** the game's crash report too. A mod can print the command line there.
- **A copy is made only when the mask finds something.** Otherwise the file itself is handed out, as today. An offline
  profile has nothing to hide, so it never gets a copy.
- **The copy is `launcher-crash.log`, beside `launcher-output.log`** in the game folder's `logs/`. It has one fixed
  name, so the next crash replaces it and nothing piles up, as with the output file.
- **The whole file is copied, not only the last 2 MiB** that the reason is read from. Bytes that aren't UTF-8 become
  the replacement character, since the copy is for reading.
- **Java's file and the game's are never changed, moved or deleted.** They are the player's.
- **When the copy can't be written there is no crash file,** and the log says why. "Open crash report" is then
  missing, as it is for a crash without a report, and the output file is still offered. Opening the file with the
  token is the one thing that must not happen.
- **If the trial shows that Java cuts a long line inside the token,** the copy hides that piece as well: from the
  token's first 20 characters to the end of the word. The mask looks for the whole token only.
- **Some old versions may write the session into their own `latest.log`** in the game's `logs/`. Nothing of ours opens
  or sends that file, and it can only be seen with a real account. So step 7 of brief 15 gets one sentence: look at
  that file too, and file a todo if a token is in it.
- **A made-up token is used everywhere,** in the trial and in the tests.

## Files you OWN

- `crates/core/src/launch/crash.rs`, `crates/core/src/launch/crash/tests.rs`, `crates/core/tests/fixtures/crash/` (one
  new report, written by hand)
- `crates/core/src/launch/process.rs` (the call of `diagnose`), `crates/core/src/launch/mask.rs` if a cut token has to
  be hidden
- `crates/core/tests/launch.rs`
- `corpus/briefs/blocked/15-first-real-sign-in-and-online-play.md` (that sentence in step 7),
  `corpus/wiki/launching.md` (one clause, the page has 198 lines), `corpus/wiki/engineering.md` (that row),
  `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

- `crates/app/src/outside.rs`, `crates/app/src/screens/play.rs`, `crates/app/src/messages.rs`, `crates/cli/`: they use
  the path they are given
- `crates/core/src/auth/`

## What to do

1. **The trial.** Start one of Mojang's Java runtimes, an 8 and a newest one, with a small program that waits, a
   made-up token among arguments as many and as long as the game's, and `kill -SEGV`. Do it once more with the
   arguments in a file behind `@`, as the launcher does on Windows. Write down on which lines of
   `hs_err_pid<number>.log` the token stands, and whether any line is cut.
2. **Tests in `crates/core/src/launch/crash/tests.rs`,** seen to fail, with a report by hand that has the lines of the
   trial: a report with the token gives the path of the copy, and the copy has `<ACCESS TOKEN>` in its place and every
   other line as it was. The first file is byte for byte what it was. The profile ID alone gives a copy too. A report
   without either is handed out itself, and no copy is made. A crash report of the game with the token gives a copy. A
   folder that can't be written gives no crash file.
3. **One whole start in `crates/core/tests/launch.rs`** with a script in Java's place that writes such a report and
   fails: `wait` answers with the copy.
4. The code, then the pages and brief 15's sentence.

## Acceptance

- The outcome has the table of the trial: which Java, which lines, cut or not, with the made-up token shown as such.
- The tests of steps 2 and 3 pass. In no file that `Verdict` names is the token, the profile ID or the session string.
- `grep -rn "crash_file" crates` shows no other way from the game folder's report to a person.
- `cargo xtask check` exits 0. Deploy step: none.

## Outcome (2026-12-29)

Built as decided. `diagnose` takes the start's `Mask`, reads all of the file it picked, and hands out `logs/launcher-crash.log`
when the mask changed anything. The file itself is only read.

**What Java writes.** Mojang's `jre-legacy` (Java 8, 1.8.0_202) and `java-runtime-epsilon` (Java 25, 25.0.5.1) on Linux, with a class
that sleeps, 1.16.5's arguments, a class path of 60 jars and a made-up token that
has `NOT-A-REAL-TOKEN` in it, ended with `kill -SEGV`:

| Java | Token's length | Arguments | Lines with the token | Cut |
|---|---|---|---|---|
| 8 | 500, 1,500 | on the command line | `java_command:` | no |
| 8 | 2,500 | on the command line | `java_command:` | yes, 1,759 characters into the token |
| 25 | 500, 1,500 | both ways | `Command Line:` and `java_command:` | no |
| 25 | 2,500 | both ways | `Command Line:` and `java_command:` | only `java_command:`, at the same place |

"Both ways" is on the command line, and all of them in a file behind `@`. The file changes nothing in the report. `java_command:` has at
most 1,998 characters; `Command Line:` had 3,023. The profile ID is on the same lines. Java 8 has no `@` file. How long a real token is
isn't known here, and a longer data folder path moves the cut forward, so the piece is hidden.

**A piece of a token** is hidden by the mask itself: from the token's first 20 characters to the end of the word. The game's output file
goes through the same mask, so it holds there too. Fewer than 20 characters left by a cut stay; that is the token's header, not the
part that signs in.

**Acceptance:**

| Line | Evidence |
|---|---|
| The table of the trial | above |
| The tests of steps 2 and 3 pass, and no file `Verdict` names has the token, the profile ID or the session | four tests in `crash/tests.rs`, one in `mask.rs`, one whole start in `tests/launch.rs`; each failed before the change |
| No other way from the report to a person | read: the Play screen and the dev CLI are the only readers of `crash_file`, and both take it from `Verdict` |
| `cargo xtask check` exits 0 | not run by the builder: rustfmt, clippy and the tests of the core passed; the whole check runs after the merge |

**Decided here:** a crash file that can't be read isn't offered either, since nobody can say what is in it. The copy is written in place
and not through `write_atomic`, which would keep the one before as a `.bak`.

**Not tried:** a real token, Windows, and a crash inside the game. Deploy step: none.

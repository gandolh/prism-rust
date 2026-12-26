# Architecture

How Prism Rust fits together today, on one screen. The module map, with the modules still to come, is the wiki's
[architecture page](../corpus/wiki/architecture.md).

```mermaid
flowchart TD
  cli["Dev CLI<br/>crates/cli"] --> core["Core<br/>crates/core"]
  app["The window, not built yet<br/>crates/app"] -.-> core
  core --> meta["Versions<br/>Mojang's list, version files, rules"]
  core --> install["Game files<br/>client, libraries, natives, assets"]
  core --> java["Java<br/>Mojang's runtimes"]
  core --> launch["Launch<br/>arguments, the running game, its log"]
  core --> auth["Sign-in<br/>Microsoft, Xbox, Minecraft"]
  meta & install & java & auth --> net["One HTTP client and<br/>one download engine"]
  net --> mojang["Mojang's and<br/>Microsoft's servers"]
```

The core holds every launcher rule. It has no window and prints nothing, so the tests, the dev CLI and the future window
all drive the same code, and the UI toolkit can change without touching it.

## From `launch` to a running game

1. **The version.** The core reads Mojang's version list, then the version's own file, and works out which rules and
   libraries apply to this computer. Both files are saved, and the saved copies are used when there is no network.
2. **The files.** Whatever is missing downloads in parallel. Each file is checked against its hash before it gets its
   real name, so a crash never leaves a half file that looks whole.
3. **Java.** The version names the Java it needs, and Mojang's own build of it is downloaded next to the game.
4. **The start.** The core builds the command line, starts the game and copies its output to a log file of limited size.

Every slow step is a job that reports progress and can be cancelled, so a window never has to wait for one.

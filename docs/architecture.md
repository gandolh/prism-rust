# Architecture

How Prism Rust fits together today, on one screen. The module map, with the modules still to come, is the wiki's
[architecture page](../corpus/wiki/architecture.md).

```mermaid
flowchart TD
  cli["Dev CLI<br/>crates/cli"] --> core["Core<br/>crates/core"]
  app["The window<br/>crates/app"] --> core
  core --> inst["Installations<br/>version, loader, mods, worlds, memory"]
  core --> server["Local servers<br/>settings, EULA, console"]
  core --> mods["Mods from Modrinth<br/>with the mods they need"]
  core --> auth["Accounts<br/>Microsoft, Xbox, Minecraft"]
  auth --> keyring["The system's<br/>password store"]
  inst --> launch["Launch<br/>arguments, the game's log,<br/>why it crashed"]
  auth --> launch
  launch & server --> files["What a version needs<br/>libraries, assets, Java,<br/>the mod loader"]
  files & mods & auth --> net["One HTTP client and<br/>one download engine"]
  net --> mojang["Mojang, Microsoft,<br/>Modrinth and the<br/>loaders' own servers"]
```

The core holds every launcher rule. It has no window and prints nothing, so the tests, the dev CLI and the window all
drive the same code, and the UI toolkit can change without touching it.

## From Play to a running game

The Play button and the dev CLI's `launch` start the same job.

1. **The version.** The core reads Mojang's version list, then the version's own file, and works out which rules and
   libraries apply to this computer. If the installation has a mod loader, the loader's own file is merged in. The files
   are saved, and the saved copies are used when there is no network.
2. **The files.** Whatever is missing downloads in parallel. Each file is checked against its hash before it gets its
   real name, so a crash never leaves a half file that looks whole.
3. **Java.** The version names the Java it needs, and Mojang's own build of it is downloaded next to the game. Forge and
   NeoForge need it at once: their setup makes a few more files on this computer, and does so again only when one changed.
4. **The start.** The core builds the command line, starts the game and copies its output to a log file of limited size.
   The window goes away while the game runs.
5. **The end.** When the game closes, the core reads what it left behind. After a crash it gives the reason, and the
   window comes back with it and with what to try next.

Every slow step is a job that reports progress and can be cancelled, so a window never has to wait for one.

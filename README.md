# Scry

A modern memory scanner and debugger. Scan and edit memory, run the scripts of tables, set breakpoints and find the code behind a value. Built with Rust and Tauri.

> **Status:** early development. It works on Windows 10 and 11, with 64-bit and 32-bit programs.

## What it does

| | |
| --- | --- |
| Scan | Numbers, text and bytes with wildcards; unknown values, and what changed, rose or fell since the last, the first or a saved scan |
| Table | Values to change and freeze, groups, pointers, undo. Opens and saves `.CT` files without losing anything in them |
| Scripts | Runs and edits the Auto Assembler scripts of tables, with Lua. Before Lua changes something it shows all the code and asks. Writes the script that leads a line of code to code of yours |
| Code | Disassembly with the names of functions, typing instructions over others, and finding code by what it uses, calls or says |
| Breakpoints | Find what writes to or accesses an address. Stop, with conditions; step; change registers |
| Pointers | Find the pointers that lead to a value in every run |
| Objects | Map out the objects of a program: globals, types and their fields, live values, objects side by side, and the pointer paths from an object to a value |
| Functions | Names and notes for functions, what calls them and what they call |
| Trace | Record what a thread does, line by line, with what it read and wrote |
| Metadata | The classes that a .NET program, or a Unity game made with Mono, was built with: search classes, fields, methods and texts in code; addresses and live values of static fields; what uses what |
| Game speed | Make the clock of a program faster or slower, from 0.01 to 100 times |
| Hotkeys | Keys for the next scan, pausing and game speed that work while the game is in front |
| AI access | An MCP server through which an AI works on the same program and table. Off until you turn it on, with three levels of trust |

The engine can also do the following, which the app has no page for yet: hotkeys of table entries, and comparing code with its file.

## Developing

### What you need

- Windows 10 or 11, 64-bit, with the WebView2 runtime (part of Windows 11)
- [Rust](https://rustup.rs), stable, with the MSVC build tools that its installer offers
- [Node.js](https://nodejs.org) 24 or newer
- [just](https://just.systems), which runs the commands below: `winget install Casey.Just`

`just` is a convenience. Every command is a few plain `cargo` and `npm` calls in the [justfile](justfile), to run by hand if you prefer.

### Run

```powershell
just setup
just dev
```

`just setup` is needed once. It also adds Rust's 32-bit target, for the program that reads the class names of 32-bit .NET games. The first build takes some minutes, later ones seconds.

Changes show by themselves while `just dev` runs. UI code is swapped in place. Engine code is built, and the app then offers to restart the engine. A change to the app's own Rust code opens the window anew.

To try it safely, run `just testbed` in a second terminal and attach to `scry-testbed.exe`. Press Enter there to change its gold and health.

The app starts the engine, a process of its own that keeps the attached process, the scan and the table. Close and start the app again, and everything is still there: a development engine waits ten minutes for it. `just engine` rebuilds and ends the engine, and the app starts the new one with a new session.

### Test

| Command | Tests |
| --- | --- |
| `just check` | Format, lints, types, project rules and unit tests. |
| `just test-live` | The debugger and engine on the testbed. Also needed after changes to the crates |
| `just test-app` | The real app, used like a user would, where nobody sees it. Leaves pictures in `target/debug/pictures` |

`just fix` formats the code and fixes what a tool can.

### Debug

- UI: press Ctrl+Shift+I in a window of the development app.
- App: its messages are in the terminal of `just dev`.
- Engine: it is a normal process, `target/debug/running/scry-engine-….exe`. Attach a debugger to it, or start with a test in `crates/engine/tests`, which is quicker.

### Release

1. Set the version in `Cargo.toml` (`[workspace.package]`) and `apps/desktop/src-tauri/tauri.conf.json`.
2. Run `just check`, `just test-live` and `just test-app`.
3. Run `just build`. It makes `scry-app.exe`, `scry-engine.exe`, `scry-inspector-64.exe` and `scry-inspector-32.exe` in `target/release`.
4. Start `scry-app.exe` from there and try it on the testbed.
5. Hand out the four files in one folder, with [LICENSE](LICENSE). Nothing needs to be installed. There is no installer and no automatic release yet.

### Find your way

[CLAUDE.md](CLAUDE.md) says what each folder is for and holds the rules. Folders with something to know have a `CLAUDE.md` of their own. They are written for AI assistants, and hold for everyone.

## Responsible use

Only use Scry on software you own or are authorised to inspect.

## Licence

Copyright (C) 2026 Kusabi.

Scry is free software: you can redistribute it and/or modify it under the terms of the [GNU General Public License](LICENSE) as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version. It comes without any warranty.

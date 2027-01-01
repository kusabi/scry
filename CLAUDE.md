# Scry

A modern memory scanner and debugger for Windows, as a public tool. Scry attaches to a running process, scans and edits its memory, runs the scripts of `.CT` tables, finds and changes code, maps out objects, and lets an AI agent help. It is for single-player games and for software you own or may inspect.

All code is written by AI and directed by a human. Optimise for code that a fresh session can understand, change and verify without outside context.

## Goals

Decided by the human:

1. The features and behaviour of the human's earlier tool, under a modern web UI. Copy how that tool behaves unless the human says otherwise.
2. The loop of edit, build and test is as fast as possible. UI changes are quick, and the human can try things in the UI by hand.
3. What it is used for the most: find and freeze values; use existing `.CT` tables, scripts included; find and change code; make own tables and scripts; map out game objects; let an AI agent do the hunting.
4. Never crash or corrupt the target. Losing someone's game session is the worst bug we can ship.

Left out for now: a command line tool.

## Architecture

```
React UI  <->  Tauri shell  <->  scry-engine  <->  target process
                                 (and the MCP server)  <->  scry-inspector  (.NET)
```

| Path | Holds |
| --- | --- |
| `apps/desktop` | The UI: React, TypeScript (strict), Vite |
| `apps/desktop/src-tauri` | Thin Tauri shell: windows, engine lifecycle, message relay |
| `crates/protocol` | Requests, replies and events. The TypeScript types are made from it: never edit those by hand |
| `crates/engine` | The program that owns the target. Serves the pipe, and turns the session into what clients see |
| `crates/session` | The state, and `Action`: the only way to change anything |
| `crates/core` | Processes, memory, scans, code, debugging. Knows nothing of tables |
| `crates/table` | `.CT` files without loss. Knows nothing of processes |
| `crates/inspector` | A process of the target's bitness that asks its runtime where things are |
| `crates/mcp` | The server for an AI. Changes things only through `Session::apply_for_ai` |
| `crates/testbed` | A known program to attach to, for tests and by hand |

- Each of these folders has notes of its own in a `CLAUDE.md`, where there is something to know. Read it before changing that folder. There is no other documentation: what the code does is in the code.
- The engine is a process of its own, on a named pipe, and all clients are equal. So the app can be rebuilt without losing the session.
- The shell uses `protocol` and no other crate of ours, so that engine edits do not rebuild the app.
- No crate but the shell knows Tauri or the UI.
- A feature lands in the session first, then in the engine and protocol, then in the UI.

## Commands

They print one line when all is well, and otherwise only what failed.

| Command | Does |
| --- | --- |
| `just dev` | Runs the engine and the app, with UI hot reload |
| `just app` | Runs the release app, to use it rather than change it |
| `just engine` | Rebuilds the engine and ends the one that runs. Also for "the engine is another version" |
| `just types` | Regenerates the TypeScript types after a change to `protocol` |
| `just check` | Format, clippy, types, lint, `tools/rules.ts` and unit tests. Tests that passed before are left out when nothing changed for them |
| `just test name` | Only the unit tests with that in their name. Also `just test-live name` |
| `just test-live` | The engine and debugger on test programs |
| `just test-app` | Uses the real app like a user would |
| `just fix` | Formats, and fixes what a tool can |
| `just testbed` | Starts a program to attach to by hand |

## Working rules

- **While a change is being shaped, speed comes first**: build it, show it, and say in one line what is untested. The checks come once the human is happy with it, before the commit.
- Still test at once what could damage a table file or a running program.
- Before a commit: `just check`. Also `just test-live` after touching `core`, `session`, `table` or `engine`, and `just test-app` after touching the UI.
- Say plainly what you did not or could not verify. Never report a debugger change as working because it compiles.
- Test on `testbed`, never on a real game unless asked. Never stop a program that you did not start.
- Fix the cause, not the symptom. Don't hide a race with a sleep or a retry.
- Search for an existing helper before writing a new one.
- Ask before adding a large dependency, changing the process split, or putting anything of our own into `.CT` files.
- Only what the human said or approved is a rule. Mark a choice of your own as AI's choice wherever you write it down, and never give it a reason that sounds like a requirement. AI's choices may be changed for a better idea.
- Notes are short. One home per fact: point, don't copy. Don't write down what the code already says.

## Commits

- Never add a `Co-Authored-By` line for an AI, a "Generated with" line or any other AI credit, to commits or pull requests.
- Never name other memory tools, or other projects on this machine, in anything that is committed. Names that belong to the file format are part of it and stay.

## Code

- Scan results stay in the engine, and clients ask only for the rows they show. Bulk memory never goes to the UI as JSON.
- Scans run in parallel, report progress and can be cancelled. Measure before and after a change that claims to be faster.
- No `unwrap` or `expect` outside tests, unless a comment explains why it can't fail.
- Keep `unsafe` small, wrapped in a safe function, with a `// SAFETY:` comment.

## Scope

- **In scope:** user-mode scanning, debugging, patching and scripting on local processes, 64 and 32 bit.
- **Out of scope:** anti-cheat bypass, hiding from detection, online multiplayer cheating and kernel drivers.
- Do not copy code from other projects. Check the licence and ask first.
- Licence: GPL-3.0-or-later.

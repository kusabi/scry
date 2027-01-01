# Session: the state, and every way to change it

Everything that changes something is an `Action`, for the UI, an AI and Lua alike.

## Tables and leaving

Decided by the human:

- Every change to the table is one step to undo. Several at once go through `Action::Together`.
- Scry never attaches by itself, and a table never makes it attach.
- Before leaving a program whose code is changed, the user is asked whether to reverse that. Frozen values are simply unfrozen.

## Scripts

- What a script looks for is searched in the background. Then `script::run` starts over with what was found, and writes in one go. So turning something on may return before anything happened: look at `is_turning`.
- Checking a script changes nothing in the program.
- A script that is on is turned off before its entry, table or program goes away. If that fails, nothing else happens and it says why.
- Not supported: `loadlibrary`, `include`, `loadbinary`, `aobscanex`, `kalloc`, `{$c}`, `{$try}`.

## Lua

- Tables come from strangers. Lua of a cheat that only reads runs unasked. Before Lua writes to the program or the table, the user sees all the code that will run and allows it. When to ask is a setting, and the default is always.
- A yes is for exactly the code that was shown. A new way into code (a callback, a timer) has to go through the hook on calls in `lua/consent.rs`, and a new function that writes goes into `WRITERS`.
- Files, programs and the network stay closed, also after a yes.
- Decided by the human: scripts get stand-ins for menus and for `openProcess` that do nothing outside (the latter only
  answers for the attached game), and a true answer about the process id of any name.
- Not for now, decided by the human: windows made by scripts, `compileCS`, `{$c}`, writing the clipboard.
  `decodeFunction` stays refused.
- Turning something off runs its Lua without asking, so that nothing is left on because of a question.
- When a script fails, what its Lua wrote is put back.
- Decided by the human: the table's own script asks to run when the table is opened, as tables expect, and then may do
  what the Lua of a cheat may. AI's choices: it asks even when it only reads, its timers go on in the next game, and a
  change to it starts it over (with a new question), but not while scripts are on.
- What is missing is listed in `lua/not_yet.txt` and fails by name.

## Names as addresses

`Class.staticField` and `Class:Method` work as addresses. When several classes fit, that is an error that names them, never a guess.

## What an AI may do (`ai.rs`)

- Decided by the human: off by default, and one setting of three levels, each including the one before (look, edit the table, change the game). The user plays on: no popups and no stolen focus. What the level does not allow is refused.
- The level is checked at every step of a tool: `Session::ai_may`, then `needs` for each `Action`. An `Action` that is not in `needs` is only for the user.
- Never for the AI: attaching, opening and saving tables, answers about Lua, the console, hotkeys, the collector.
- It only undoes its own last change, and only stops its own watches and breakpoints.

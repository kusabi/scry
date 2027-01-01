# Core: processes, memory, scans, code, debugging

Knows nothing of tables. **Never crash or corrupt the target**: a change here is not done because it compiles, so run `just test-live`.

## Breakpoints and steps

- Two debuggers, a setting: that of Windows, or code in the program that also sees threads hidden from debuggers.
- On code a breakpoint is in the processor or in the code, and can be changed from one to the other. On data it is always in the processor, which has four places.
- Detaching: no new stops, take breakpoints away, answer what is pending, then leave. Never leave while a thread may still report a breakpoint: that ends the program.
- Code is only written while no thread stands inside the bytes.
- A stopped program goes on by itself when no client has looked for a while, so that an app that crashed leaves no game frozen.
- A watch that holds the program up too much rests or turns itself off, and says so.
- Calls on the stack, and where a function starts, are exact from the unwind tables of 64-bit modules. Elsewhere they are a guess, and say so.

## Scans and pointers

- The first scan is kept for comparing, so its file (gigabytes for an unknown value) stays until a new scan.
- A percentage is of the change, `(new - old) / |old|`.
- The pointer scan reads the program once into a map of at most a quarter of the free memory and 2 GB. What does not fit is read again for each offset: slower, and nothing is missing.
- Measure before and after a change that should make a scan faster. For pointers: `crates/session/examples/crowd.rs`.

## Mono

- Everything is read from outside, without code in the program. Only the collector puts code there, after a warning.
- Places in Mono's structures are found in the program itself: there is no table of versions. When something is not recognised it says what, and shows no names.
- Never hand Mono what was not checked: it may end the program over it.

## .NET

Names come from the files in memory, as for Mono. Where things are is asked of `crates/inspector`, see its notes. A question holds up the session, so a hung inspector is ended after 3 s, and after three crashes or hangs it is not started again by itself (AI's choice).

## Game speed

Leads the program's clocks to code of ours, once another speed is chosen. Clocks never jump or go back, so that code stays until the program ends if the clock has a lead.

## Registers that come back

Windows keeps a thread's debug registers on that thread's own stack while it handles an exception and while a new thread is made ready, and loads them again afterwards. So a breakpoint that was taken away can return, and one that was set can get lost. The mark for a single step is in there too. `watch/kept.rs` cleans what was kept, `watch/veh.rs` compares at each hit, and letting go waits until nothing can return. All of it showed first as tests that failed now and then, so such a failure may well be a bug in the debugger.

Known limits of the VEH debugger: a thread that is nearly always handling exceptions may miss a new breakpoint, and in a 32-bit program a step is lost where the instruction fails, so a trace there ends only when its time is up. Writing new places into what Windows kept ended the test program, cause not found.

## Tests (AI's choice)

- Wait for the thing itself, with a limit. Never for a fixed time, and never count what happens within one.
- All run side by side, so each starts a program of its own.
- Open: under the VEH debugger a pause once did not stop the program within 20 s (`pauses_and_changes_registers`), in 1 of 10 full runs. Cause not found.

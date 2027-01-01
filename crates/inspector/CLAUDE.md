# Inspector: asks a program's runtime where things are

A process of its own, `scry-inspector-32.exe` and `-64.exe` (`tools/inspector.ts` builds both), started by `core/src/metadata/inspector.rs`. Decided by the human:

- It has the bitness of the program, and is used for 64-bit programs too: a crash in Microsoft's library ends nothing else.
- It only reads the program: no code, threads or writes in it.
- The engine starts it and ends it on detach, and it ends if the engine dies.
- Microsoft's library is loaded only if its signature is valid and Microsoft's, or from Windows' own .NET folder, and what it needs only from System32.
- General enough for another framework later. Only .NET is built.

## .NET

- The messages (`lib.rs`) are all that core knows of it. It does not use core, so that the 32-bit build stays small.
- In the library's interface addresses of a 32-bit program are sign-extended to 64 bits.
- `engine/tests/dotnet.rs` compares with what a program of our own says of itself: Framework 64 and 32 bit (with memory above 2 GB), Core 64 bit. Never run: 32-bit Core, a game.
- Known: a class that the program has not used yet has no static address. A method has code only once it ran. Single-file programs are not noticed. New code anywhere asks about every method of every used class again (84,000 in 2.7 s, in the background, on Windows PowerShell).

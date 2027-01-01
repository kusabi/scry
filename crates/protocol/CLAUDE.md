# Protocol: what the app and the engine say to each other

The types for TypeScript are made from this crate by `just types`, and `just check` fails when they are old. Addresses are hexadecimal text there, as a JavaScript number cannot hold them all.

## A new request

1. Add it to `Request` in `src/request.rs`, and to `Reply` if it answers something. The two have the same name: that is how `ask` in the UI knows the type of the answer.
2. Add a new type to the list in `examples/types.rs`, then run `just types`.
3. Raise `PROTOCOL` in `src/lib.rs`. An app and an engine of different numbers do not talk.
4. Handle it in `crates/engine/src`, through an `Action` of the session if it changes something. If it only looks, add it to `is_look` in `src/watch.rs`.
5. Test it in `crates/engine/tests`.
6. Use it in the UI, with a command.

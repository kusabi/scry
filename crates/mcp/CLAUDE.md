# The MCP server

- What an AI may do is decided in `crates/session/src/ai.rs`, never here. A tool changes things only through `Session::apply_for_ai`.
- It works on the same session as the app. Turning it on is in `crates/engine/src/options.rs`.
- Only 127.0.0.1, with a token in every request. A foreign `Host` and any `Origin` are refused.

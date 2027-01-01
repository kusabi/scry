//! Ends the engine in use: `just engine`. The app starts the one that was built last.

fn main() -> std::io::Result<()> {
    scry_protocol::Client::stop_running(&scry_protocol::pipe_name())
}

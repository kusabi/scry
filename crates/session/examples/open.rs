//! `open <table>...`: opens each table as the window would, without a game, and says what its script said.

use scry_session::{Action, Session};

fn main() {
    for path in std::env::args().skip(1) {
        let mut s = Session::default();
        let start = std::time::Instant::now();
        let result = s.apply(Action::OpenTable(path.clone().into()));
        for _ in 0..3 {
            s.tick();
            std::thread::sleep(std::time::Duration::from_millis(110));
        }
        println!("{path}: {result:?}, {:?}", start.elapsed() - std::time::Duration::from_millis(330));
        for m in &s.messages {
            println!("    {}", m.text);
        }
    }
}

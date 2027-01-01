//! Answers questions about a running program through its runtime's own reader, which has to run in a process of the
//! program's bitness. It only reads the program: it opens it with no more than that takes.

mod dac;
mod trust;

use dac::Dac;
use scry_inspector::{Answer, Request};
use std::io::{BufRead, Write};

fn main() {
    let input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    let mut dac = None;
    // Ends when whoever asks lets go of it.
    for line in input.lines() {
        let Ok(line) = line else { return };
        let reply = serde_json::from_str(&line).map_err(|e| e.to_string()).and_then(|r| answer(&mut dac, r));
        let Ok(mut reply) = serde_json::to_vec(&reply) else { return };
        reply.push(b'\n');
        if output.write_all(&reply).and_then(|()| output.flush()).is_err() {
            return;
        }
    }
}

fn answer(dac: &mut Option<Dac>, request: Request) -> Result<Answer, String> {
    if let Request::Open { pid, runtime, modules } = request {
        *dac = Some(Dac::open(pid, &runtime, modules)?);
        return Ok(Answer::Opened);
    }
    let dac = dac.as_ref().ok_or("no program was opened")?;
    // The program has gone on since the last question.
    dac.forget();
    Ok(match request {
        Request::Open { .. } => Answer::Opened,
        Request::Loaded => {
            let (domains, modules) = dac.loaded().ok_or("the runtime does not say what is loaded yet")?;
            Answer::Loaded { domains, modules }
        }
        Request::Classes { module } => Answer::Classes(dac.classes(module)),
        Request::Class { table } => Answer::Class(dac.class(table).ok_or("there is no such class")?),
        Request::Code { module, tokens } => {
            Answer::Code(tokens.into_iter().map(|token| dac.code(module, token)).collect())
        }
        Request::CodeStamp => Answer::CodeStamp(dac.code_heaps()),
    })
}

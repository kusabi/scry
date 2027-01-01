//! The functions that the table names, what they call and what calls them.

use crate::objects::known;
use crate::rows::module_offset;
use crate::{Engine, code, process};
use scry_core::Memory;
use scry_core::calls::How;
use scry_core::code::{Disassembler, Line};
use scry_protocol::{Address, CodeFind, ConnectionRow, ConnectionsView, FunctionRow, Reply, Request};
use scry_session::{Action, Session};
use std::collections::HashMap;

/// Lines read of a function at first, and of the few that are longer than that.
const FIRST: usize = 600;
const MOST: usize = 20_000;

/// `Param::FindRow` from `void* Param::FindRow(void* holder, int id)`.
fn name_of(signature: &str) -> &str {
    let before = signature.split('(').next().unwrap_or(signature).trim();
    // Without arguments it is a bare name, or a name and a sentence that should not be cut.
    if signature.contains('(') { before.rsplit(' ').next().unwrap_or(before) } else { before }
}

fn has_word(text: &str, word: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(word).any(|(at, _)| {
        !text[..at].chars().next_back().is_some_and(part) && !text[at + word.len()..].chars().next().is_some_and(part)
    })
}

fn functions(session: &mut Session) -> Vec<FunctionRow> {
    let types: Vec<String> = known(session).types.into_iter().map(|t| t.name).collect();
    let mut rows = Vec::new();
    for function in session.named_functions() {
        let (signature, note) = function.header.split_once('\n').unwrap_or((&function.header, ""));
        let signature = signature.trim_end();
        rows.push(FunctionRow {
            // Of one that only the script names: above all those of the table, and still exact in JavaScript.
            id: function.node.map_or(1 << 52 | function.address.unwrap_or(0), |node| node.number().into()),
            name: name_of(signature).into(),
            types: types.iter().filter(|t| has_word(signature, t)).cloned().collect(),
            signature: signature.into(),
            note: note.trim_end().into(),
            place: function.place.replace('"', ""),
            address: function.address.map(Address),
        });
    }
    rows.sort_by_cached_key(|f| f.name.to_lowercase());
    rows
}

/// The code of a function, from its first line on. Not more than `most` lines of it.
fn body(disassembler: &mut Disassembler, memory: &dyn Memory, start: u64, most: usize) -> Vec<Line> {
    let mut lines = disassembler.lines(memory, start, most);
    // It ends where nothing runs on and no jump leads further.
    let mut furthest = start;
    let end = lines.iter().position(|l| {
        let near = |t: &u64| (start..start + 0x4000).contains(t);
        if l.is_branch && l.bytes.first() != Some(&0xe8) {
            furthest = furthest.max(l.target.filter(near).unwrap_or(0));
        }
        l.ends_flow && furthest <= l.address
    });
    lines.truncate(end.map_or(lines.len(), |e| e + 1));
    lines
}

/// Where a call goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Callee {
    Function(u64),
    /// Only the running program knows: the line that calls.
    Pointer(u64),
}

/// What a line of the function at `own` calls. `start_of` finds the function around an address, where that is known.
fn callee(line: &Line, lines: &[Line], own: u64, start_of: &dyn Fn(u64) -> Option<u64>) -> Option<Callee> {
    let name = line.tokens.first()?.1.trim();
    if name != "call" && !name.starts_with('j') {
        return None;
    }
    // Not a table to jump by, which is how a `switch` is made.
    let is_fixed = line.target.is_some() && !line.text().contains('*');
    let callee = match line.target.filter(|_| line.is_branch) {
        Some(to) if name == "call" => Callee::Function(to),
        // Goes on in another function, which returns for it.
        Some(to) => {
            let is_own = match start_of(to) {
                Some(start) => start == own,
                None => lines.first()?.address <= to && to <= lines.last()?.address,
            };
            (!is_own).then_some(Callee::Function(to))?
        }
        None if name == "call" || name == "jmp" && is_fixed => Callee::Pointer(line.address),
        None => return None,
    };
    // Reading on to a jump may have led into the next function.
    start_of(line.address).is_none_or(|start| start == own).then_some(callee)
}

/// The functions of the table, by where they start.
type Names = HashMap<u64, (u64, String)>;

fn row(session: &Session, names: &Names, at: u64, lines: Vec<u64>) -> ConnectionRow {
    let own = names.get(&at);
    ConnectionRow {
        address: Address(at),
        place: module_offset(session, at),
        name: own.map(|(_, name)| name.clone()).or_else(|| code::name_of(session, at)),
        function: own.map(|(id, _)| *id),
        lines: lines.into_iter().map(Address).collect(),
    }
}

/// Those of the table first.
fn sorted(mut rows: Vec<ConnectionRow>) -> Vec<ConnectionRow> {
    rows.sort_by_cached_key(|r| (r.function.is_none(), r.name.as_ref().map(|n| n.to_lowercase()), r.address));
    rows
}

fn connections(session: &mut Session, at: u64) -> Result<ConnectionsView, String> {
    let process = process(session)?;
    let names: Names = functions(session).into_iter().filter_map(|f| Some((f.address?.0, (f.id, f.name)))).collect();
    let mut view = ConnectionsView { start: session.start_instead(at).map(Address), ..ConnectionsView::default() };
    let mut disassembler = session.disassembler(process.is_64);
    let mut lines = body(&mut disassembler, &*process, at, FIRST);
    if lines.len() == FIRST {
        lines = body(&mut disassembler, &*process, at, MOST);
    }
    let start_of = |a| session.function_start(a);
    let own = view.start.map(|s| s.0).or_else(|| start_of(at)).unwrap_or(at);
    let mut calls: HashMap<Callee, Vec<u64>> = HashMap::new();
    for line in &lines {
        if let Some(callee) = callee(line, &lines, own, &start_of) {
            calls.entry(callee).or_default().push(line.address);
        }
    }
    let call = |(callee, from): (Callee, Vec<u64>)| match callee {
        Callee::Function(to) => row(session, &names, to, from),
        Callee::Pointer(line) => {
            let text = lines.iter().find(|l| l.address == line).map(Line::text);
            ConnectionRow { name: text, ..row(session, &names, line, from) }
        }
    };
    view.calls = sorted(calls.into_iter().map(call).collect());

    if session.callers.target != at {
        return Ok(ConnectionsView { progress: Some(0.0), ..view });
    }
    view.progress = session.callers.is_running().then(|| session.callers.progress() as f32);
    let mut starts: Vec<u64> = names.keys().copied().collect();
    starts.sort_unstable();
    let mut ends: HashMap<u64, u64> = HashMap::new();
    // Where the program does not say, a function of the table that has the line in it.
    let mut around = |line: u64| {
        let start = *starts[..starts.partition_point(|s| *s <= line)].last().filter(|s| line - **s < 0x4000)?;
        let last = |d: &mut Disassembler| body(d, &*process, start, FIRST).last().map_or(start, |l| l.address);
        let end = *ends.entry(start).or_insert_with(|| last(&mut disassembler));
        (line <= end).then_some(start)
    };
    let mut found: [HashMap<u64, Vec<u64>>; 2] = Default::default();
    for caller in &session.callers.found {
        let function = caller.function.or_else(|| around(caller.at));
        if caller.how == How::Jumps && function == Some(at) {
            continue;
        }
        let rows = &mut found[usize::from(caller.how == How::Names)];
        rows.entry(function.unwrap_or(caller.at)).or_default().push(caller.at);
    }
    let [callers, takers] =
        found.map(|rows| sorted(rows.into_iter().map(|(from, lines)| row(session, &names, from, lines)).collect()));
    (view.callers, view.takers) = (callers, takers);
    Ok(view)
}

impl Engine {
    pub(crate) fn function_request(&self, request: Request) -> Result<Reply, String> {
        let mut own = self.own();
        let mut session = self.session();
        match request {
            Request::Functions => Ok(Reply::Functions(functions(&mut session))),
            Request::Connections { address } => {
                let key = (session.process_revision, address.0);
                // The search of the page Code for callers uses the same one: that goes first.
                let is_free =
                    own.search.as_ref().is_none_or(|s| !s.runs_for(|f| matches!(f, CodeFind::Callers { .. })));
                if is_free && (own.callers_of != Some(key) || session.callers.target != address.0) {
                    session.apply(Action::FindCallers(address.0))?;
                    own.callers_of = Some(key);
                }
                connections(&mut session, address.0).map(Reply::Connections)
            }
            _ => Err("that is not about functions".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    struct Code(Vec<u8>);

    impl Memory for Code {
        fn read(&self, address: u64, out: &mut [u8]) -> bool {
            let at = address as usize - 0x1000;
            self.0.get(at..at + out.len()).map(|b| out.copy_from_slice(b)).is_some()
        }
    }

    #[test]
    fn names_come_out_of_signatures() {
        for (signature, name) in [
            ("void* Param::FindRow(void* holder, int id)", "Param::FindRow"),
            ("Actor::virtual_4C(Actor* self@ecx, arg1)", "Actor::virtual_4C"),
            ("Character::HandleMeleeHit", "Character::HandleMeleeHit"),
        ] {
            assert_eq!(name_of(signature), name);
        }
        assert!(has_word("f(Actor* a)", "Actor") && !has_word("f(ActorList* a)", "Actor"));
    }

    #[test]
    fn calls_are_told_from_other_jumps() {
        let code = [
            &[0xe8, 0xfb, 0x0f, 0, 0][..],      // call 2000
            &[0x74, 0x06],                      // je 100D
            &[0xff, 0x90, 0xb0, 1, 0, 0],       // call [rax+1B0]
            &[0xff, 0x24, 0xc5, 0, 0x30, 0, 0], // jmp [rax*8+3000]
            &[0xff, 0x25, 0, 0, 0, 0],          // jmp [101A], through a pointer that has a place of its own
            &[0xe9, 0xe1, 0x1f, 0, 0],          // jmp 3000
            &[0xcc; 64],
        ];
        let memory = Code(code.concat());
        let lines = Disassembler::new(true, Arc::default()).lines(&memory, 0x1000, 6);
        let found = |start_of: &dyn Fn(u64) -> Option<u64>| -> Vec<_> {
            lines.iter().filter_map(|l| callee(l, &lines, 0x1000, start_of)).collect()
        };
        use Callee::*;
        assert_eq!(found(&|_| None), [Function(0x2000), Pointer(0x1007), Pointer(0x1014), Function(0x3000)]);
        // From 100D on it is another function, so the jump at 1005 leaves this one.
        let two = |at: u64| Some(if at < 0x100d { 0x1000 } else { 0x100d });
        assert_eq!(found(&two), [Function(0x2000), Function(0x100d), Pointer(0x1007)]);
    }
}

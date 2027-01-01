//! Lines of code as clients show them, and writing to memory by hand.

use crate::rows::{location, module_offset};
use crate::{Engine, PAGE, convert, process};
use scry_core::Memory;
use scry_core::code::{Disassembler, Line, Token};
use scry_protocol::{
    Address, CodeLine, CodeToken, Format, FunctionRef, MOST_BYTES, PatchRow, Replacement, Reply, Request, TargetRef,
    TokenKind, ValueType,
};
use scry_session::{Action, Session, Write};

/// Some bytes, as if they were at an address.
struct Bytes<'a>(u64, &'a [u8]);

impl Memory for Bytes<'_> {
    fn read(&self, address: u64, buffer: &mut [u8]) -> bool {
        let from = address.checked_sub(self.0).map(|o| o as usize);
        let part = from.and_then(|from| self.1.get(from..from.checked_add(buffer.len())?));
        part.map(|part| buffer.copy_from_slice(part)).is_some()
    }

    fn read_parts(&self, address: u64, buffer: &mut [u8]) -> Vec<std::ops::Range<usize>> {
        let from = address.checked_sub(self.0).map_or(self.1.len(), |o| (o as usize).min(self.1.len()));
        let there = (self.1.len() - from).min(buffer.len());
        buffer[..there].copy_from_slice(&self.1[from..from + there]);
        Some(there..buffer.len()).filter(|missing| !missing.is_empty()).into_iter().collect()
    }
}

fn hex_text(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

/// Pairs of hexadecimal digits, with spaces between as one likes.
fn hex(text: &str) -> Result<Vec<u8>, String> {
    let digits: Vec<u32> = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| c.to_digit(16))
        .collect::<Option<_>>()
        .filter(|d: &Vec<u32>| d.len().is_multiple_of(2))
        .ok_or_else(|| format!("\"{text}\" is not bytes in hexadecimal, two digits each"))?;
    Ok(digits.chunks(2).map(|pair| (pair[0] * 16 + pair[1]) as u8).collect())
}

fn token_kind(token: Token) -> TokenKind {
    match token {
        Token::Mnemonic => TokenKind::Mnemonic,
        Token::Register => TokenKind::Register,
        Token::Number => TokenKind::Number,
        Token::Address => TokenKind::Address,
        Token::Keyword => TokenKind::Keyword,
        Token::Plain => TokenKind::Plain,
    }
}

/// What a place is called, by the program's own classes or by what its modules say.
pub fn name_of(session: &Session, address: u64) -> Option<String> {
    session.method_at(address).or_else(|| session.library_names.name(address))
}

/// A line without what is around it.
pub fn plain_line(session: &Session, line: &Line) -> CodeLine {
    let name = line.target.and_then(|at| name_of(session, at));
    let token = |(kind, text): &(Token, String)| CodeToken {
        kind: token_kind(*kind),
        text: text.clone(),
        name: name.clone().filter(|_| *kind == Token::Address),
    };
    CodeLine {
        address: Address(line.address),
        location: location(session, line.address),
        bytes: hex_text(&line.bytes),
        text: line.text(),
        tokens: line.tokens.iter().map(token).collect(),
        function: None,
        target: None,
        comment: None,
        header: None,
    }
}

fn unreadable(session: &Session, address: u64) -> CodeLine {
    let text = String::from("(cannot be read)");
    CodeLine {
        address: Address(address),
        location: location(session, address),
        bytes: String::new(),
        tokens: vec![CodeToken { kind: TokenKind::Plain, text: text.clone(), name: None }],
        text,
        function: None,
        target: None,
        comment: None,
        header: None,
    }
}

/// The one instruction at an address, with the function it is in.
pub fn line_at(session: &Session, address: u64) -> Option<CodeLine> {
    let process = session.process.as_ref()?;
    let mut code = Disassembler::new(process.is_64, session.modules.clone());
    let line = code.lines(&**process, address, 1).pop()?;
    let mut shown = plain_line(session, &line);
    shown.function = session.function_start(address).map(|start| function(session, start, false));
    Some(shown)
}

/// The same, or a line that says it cannot be read.
pub fn line_or_gap(session: &Session, address: u64) -> CodeLine {
    line_at(session, address).unwrap_or_else(|| unreadable(session, address))
}

fn function(session: &Session, start: u64, guessed: bool) -> FunctionRef {
    FunctionRef {
        start: Address(start),
        name: session.method_at(start).or_else(|| session.library_names.at_start(start)),
        place: location(session, start),
        guessed,
    }
}

/// Where a line jumps or calls to.
fn target(session: &Session, line: &Line) -> Option<TargetRef> {
    let to = line.target.filter(|_| line.is_branch)?;
    let process = session.process.as_ref()?;
    // `call [game.exe+10]`: the place holds where it goes.
    let through = line.tokens.iter().any(|t| t.1.contains('['));
    let address = if through {
        let bytes = process.read_vec(to, process.pointer_size())?;
        let mut all = [0; 8];
        all[..bytes.len()].copy_from_slice(&bytes);
        u64::from_le_bytes(all)
    } else {
        to
    };
    Some(TargetRef {
        address: Address(address),
        through,
        name: name_of(session, address),
        place: location(session, address),
        note: None,
    })
}

fn listing(session: &mut Session, address: u64, before: usize, count: usize) -> Result<Vec<CodeLine>, String> {
    let process = process(session)?;
    if process.read_vec(address, 1).is_none() {
        return Err(format!("{address:X} cannot be read"));
    }
    let mut code = Disassembler::new(process.is_64, session.modules.clone());
    let from = if before == 0 { address } else { code.back(&*process, address, before) };
    let (lines, marks) = code.page(&*process, from, address, count);
    let mut shown = Vec::with_capacity(count);
    let mut current: Option<FunctionRef> = None;
    for (i, line) in lines.iter().enumerate() {
        let is_padding = marks.is_padding(line.address);
        if let Some(start) = marks.start(line.address) {
            current = Some(function(session, line.address, start == scry_core::starts::Start::Guessed));
        } else if session.library_names.at_start(line.address).is_some() {
            // A name for it, as of those that the program's tables leave out.
            current = Some(function(session, line.address, false));
        } else if i == 0 {
            current = session.function_start(line.address).map(|start| function(session, start, false));
        }
        let mut row = plain_line(session, line);
        row.function = current.clone().filter(|_| !is_padding);
        row.target = target(session, line);
        shown.push(row);
    }
    // One line for memory that cannot be read, so that it is seen where the code ends.
    if let Some(last) = lines.last().filter(|_| shown.len() < count) {
        shown.push(unreadable(session, last.address + last.bytes.len() as u64));
    }
    let comments = session.comments();
    let some = |text: &String| Some(text.clone()).filter(|t| !t.is_empty());
    for line in &mut shown {
        if let Some(own) = comments.get(&line.address.0) {
            (line.comment, line.header) = (some(&own.comment), some(&own.header));
        }
        if let Some(target) = &mut line.target
            && let Some(known) = comments.get(&target.address.0)
        {
            let text = [&known.header, &known.comment];
            target.note = text.into_iter().find_map(|t| t.lines().next()).map(str::to_owned);
        }
    }
    Ok(shown)
}

fn lines_in(session: &Session, address: u64, bytes: &[u8]) -> Vec<Line> {
    let is_64 = session.process.as_ref().is_none_or(|p| p.is_64);
    Disassembler::new(is_64, session.modules.clone()).lines(&Bytes(address, bytes), address, bytes.len())
}

/// Code that was written over, as it is listed.
pub fn patch_row(session: &Session, write: &Write) -> PatchRow {
    let text =
        |bytes: &[u8]| lines_in(session, write.address, bytes).iter().map(Line::text).collect::<Vec<_>>().join("; ");
    PatchRow {
        id: write.id,
        address: Address(write.address),
        original: hex_text(&write.before),
        bytes: hex_text(&write.after),
        before: text(&write.before),
        after: text(&write.after),
    }
}

/// The bytes that a `Write` asks for.
fn typed_bytes(kind: Option<ValueType>, value: &str, length: Option<usize>) -> Result<Vec<u8>, String> {
    let bytes = match kind {
        // Writing bits would overwrite the bits next to them.
        Some(ValueType::Bits { .. }) => return Err("bits can only be set in a table entry".into()),
        Some(kind) => {
            let format = Format::from(kind);
            convert::to_core(format, 0).parse(value, convert::core_style(format), &[])?
        }
        None => hex(value)?,
    };
    if bytes.is_empty() {
        return Err("there is nothing to write".into());
    }
    let length = length.unwrap_or(0).max(bytes.len());
    if length > MOST_BYTES {
        return Err(format!("at most {MOST_BYTES} bytes at once"));
    }
    Ok(bytes.iter().copied().cycle().take(length).collect())
}

impl Engine {
    pub(crate) fn code_request(&self, request: Request) -> Result<Reply, String> {
        let mut session = self.session();
        let session = &mut *session;
        match request {
            Request::Disassemble { address, before, count } => {
                let lines = listing(session, address.0, before.min(PAGE), count.min(PAGE))?;
                return Ok(Reply::Disassemble(lines));
            }
            Request::SetComment { address: Address(address), comment, header } => {
                process(session)?;
                let now = session.comments().remove(&address).unwrap_or_default();
                session.apply(Action::SetComment {
                    address,
                    comment: comment.unwrap_or(now.comment),
                    header: header.unwrap_or(now.header),
                })?;
            }
            Request::Write { address, kind, value, length } => {
                let bytes = typed_bytes(kind, &value, length)?;
                session.apply(Action::WriteMemory { address: address.0, bytes })?;
            }
            Request::UndoWrite => session.apply(Action::UndoWrite)?,
            Request::Restore { id } => session.apply(Action::RestoreWrite(id))?,
            Request::Assemble { address, text } => {
                let made = session.replacement(address.0, &text)?;
                let bytes = made.bytes();
                let expected: Vec<u8> = made.old.iter().flat_map(|l| l.bytes.clone()).collect();
                let lines = lines_in(session, address.0, &made.new);
                let rows = |lines: &[Line]| lines.iter().map(|l| plain_line(session, l)).collect();
                return Ok(Reply::Assemble(Replacement {
                    expected: hex_text(&expected),
                    bytes: hex_text(&bytes),
                    nops: made.nops(),
                    lines: rows(&lines),
                    overwritten: rows(&made.old[1..]),
                }));
            }
            Request::Patch { address: Address(address), expected, bytes } => {
                let (expected, bytes) = (hex(&expected)?, hex(&bytes)?);
                if expected.is_empty() || expected.len() != bytes.len() {
                    return Err("a patch replaces bytes with as many others".into());
                }
                if process(session)?.read_vec(address, expected.len()) != Some(expected) {
                    let place = module_offset(session, address);
                    return Err(format!("the code at {place} has changed since, so nothing was written"));
                }
                session.apply(Action::WriteMemory { address, bytes })?;
            }
            _ => return Err("that is not about code".into()),
        }
        Ok(Reply::Done)
    }
}

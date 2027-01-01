//! Auto Assembler scripts: finds the code to change, makes room for new code, and writes it.
//!
//! Looking for code can take long, so that is left to the caller: [`run`] says what it has to know
//! first, [`search`] finds it, and then `run` is called again.
//!
//! Nothing in the game is changed until the whole script has been understood. Differences to
//! The original: labels need no `label()`, and `[DISABLE]` still knows the names of `[ENABLE]`.

use crate::address::{Context, module_named};
use crate::asm::{assemble, literal, split_operands};
use crate::process::{Module, Process};
use crate::scan::Progress;
use crate::value::parse_pattern;
use crate::{Memory, exports};
use iced_x86::{Decoder, DecoderOptions, Encoder};
use rayon::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Enable,
    Disable,
}

/// Why a script cannot run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mistake {
    /// Where in the whole text, from 1. None when it is not about one line.
    pub line: Option<usize>,
    pub text: String,
}

impl Mistake {
    fn at(line: usize, text: impl Into<String>) -> Self {
        Mistake { line: Some(line), text: text.into() }
    }
}

impl<T: Into<String>> From<T> for Mistake {
    fn from(text: T) -> Self {
        Mistake { line: None, text: text.into() }
    }
}

impl fmt::Display for Mistake {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if let Some(line) = self.line {
            write!(f, "line {line}: ")?;
        }
        f.write_str(&self.text)
    }
}

/// What a script left in the game, for its `[DISABLE]` part.
#[derive(Clone, Debug, Default)]
pub struct Traces {
    names: HashMap<String, u64>,
    /// Memory made for it, with the names in it that are still in use.
    blocks: Vec<(u64, Vec<String>)>,
    /// From where to where a check only acts as if there was new memory.
    pretended: Vec<(u64, u64)>,
}

impl Traces {
    /// For the `[DISABLE]` of a script whose traces were kept elsewhere.
    pub fn of(names: HashMap<String, u64>, blocks: Vec<(u64, Vec<String>)>) -> Self {
        Traces { names, blocks, pretended: Vec::new() }
    }

    pub fn names(&self) -> &HashMap<String, u64> {
        &self.names
    }

    /// Memory made for it, with the names in it that are still in use.
    pub fn blocks(&self) -> &[(u64, Vec<String>)] {
        &self.blocks
    }

    /// Memory that a check only acts as if it was there, from where to where.
    pub fn pretend(&mut self, places: impl IntoIterator<Item = (u64, u64)>) {
        self.pretended.extend(places);
    }
}

#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub traces: Traces,
    /// Names for everyone, in lower case. They live on until taken back.
    pub registered: Vec<(String, u64)>,
    pub unregistered: Vec<String>,
    /// How many bytes were written, or would have been.
    pub written: usize,
    /// Address, bytes before and bytes after, in the order they were written.
    pub writes: Vec<(u64, Vec<u8>, Vec<u8>)>,
    /// New memory: its name as in the script, where it is, and its size.
    pub allocs: Vec<(String, u64, usize)>,
    /// Memory that it is done with and that is still there, see [`run_part`].
    pub freed: Vec<u64>,
}

#[derive(Clone, Debug)]
pub enum Ran {
    Done(Outcome),
    /// These come first. Nothing was changed yet.
    Search(Vec<Search>),
}

/// Code that a script looks for.
#[derive(Clone, Debug)]
pub struct Search {
    line: usize,
    name: String,
    /// None: all memory.
    places: Option<Vec<(u64, u64)>>,
    pattern: Vec<(u8, u8)>,
}

/// Where the code of a script was found, by the line that looks for it.
pub type Found = HashMap<usize, u64>;

pub struct Env<'a> {
    pub process: &'a Process,
    pub modules: &'a [Module],
    /// Names from other scripts and the table.
    pub lookup: &'a dyn Fn(&str) -> Option<u64>,
    /// What is wrong with a name that is known, but has no address now: it is not a label that nobody declared.
    pub no_address: &'a dyn Fn(&str) -> Option<String>,
}

#[derive(Clone)]
struct Line {
    /// From 1. Text from a Lua block gets numbers after the last one, see `Script::explain`.
    number: usize,
    text: String,
}

/// A line without its comments, and where it stands.
#[derive(Default)]
struct Plain {
    text: String,
    /// None before the first section: that belongs to both.
    section: Option<Section>,
    is_lua: bool,
    /// Whether the line below it, in the same section, is Lua.
    then_lua: bool,
}

/// The lines without their comments. Those inside Lua stay as they are: what is a comment here is none there.
fn plain_lines(text: &str) -> Vec<Plain> {
    let mut out: Vec<Plain> = Vec::new();
    let (mut section, mut is_lua, mut head_is_lua) = (None, false, false);
    // Puts a finished line away and says whether the next one is Lua.
    let mut finish = |text: String| {
        let was_lua = is_lua;
        let mark = match text.trim().to_lowercase().as_str() {
            "{$lua}" => {
                is_lua = true;
                true
            }
            "{$asm}" => {
                is_lua = false;
                true
            }
            name @ ("[enable]" | "[disable]") => {
                // A section goes on in what the part above both ended with, not in that of the other section.
                if section.is_none() {
                    head_is_lua = is_lua;
                }
                is_lua = head_is_lua;
                section = Some(if name == "[enable]" { Section::Enable } else { Section::Disable });
                true
            }
            _ => false,
        };
        out.push(Plain { text, section, is_lua: was_lua && !mark, then_lua: is_lua });
        is_lua
    };
    let mut rest = text;
    let mut line = String::new();
    let mut quote = None;
    let mut in_lua = false;
    while let Some(c) = rest.chars().next() {
        if in_lua {
            let end = rest.find('\n').unwrap_or(rest.len());
            line.push_str(&rest[..end]);
            in_lua = finish(std::mem::take(&mut line));
            rest = rest.get(end + 1..).unwrap_or("");
            continue;
        }
        let skip = match quote {
            None if rest.starts_with("//") => rest.find('\n').unwrap_or(rest.len()),
            None if rest.starts_with("/*") => rest.find("*/").map_or(rest.len(), |end| end + 2),
            None if c == '{' && !rest.starts_with("{$") => rest.find('}').map_or(rest.len(), |end| end + 1),
            _ => 0,
        };
        if skip > 0 {
            // Line numbers stay right.
            for _ in rest[..skip].matches('\n') {
                in_lua = finish(std::mem::take(&mut line));
            }
            rest = &rest[skip..];
            continue;
        }
        rest = &rest[c.len_utf8()..];
        if c == '\n' {
            quote = None;
            in_lua = finish(std::mem::take(&mut line));
            continue;
        }
        quote = match quote {
            Some(q) if c == q => None,
            None if c == '"' || c == '\'' => Some(c),
            other => other,
        };
        line.push(c);
    }
    if !line.is_empty() {
        finish(line);
    }
    out
}

/// Lua in a script, from `{$lua}` to `{$asm}` or the end of the section.
#[derive(Clone, Debug)]
pub struct Block {
    /// Where its `{$lua}` stands.
    pub line: usize,
    /// Every line of it at the place it has in the script, with empty ones before and between them. So a line
    /// that Lua names is one of the script.
    pub code: String,
}

enum Part {
    Line(Line),
    Lua(Block),
}

/// One section of a script. What its Lua returns has to be put in before it can run.
pub struct Draft {
    parts: Vec<Part>,
    /// How many lines the whole script has.
    count: usize,
}

/// One section of a script, ready for [`run_script`].
pub struct Script {
    lines: Vec<Line>,
    count: usize,
    /// The lines that Lua returned: the line of the block, and what it says.
    returned: Vec<(usize, String)>,
    has_lua: bool,
}

/// Takes one section, and what stands above both, out of a script.
pub fn read(text: &str, section: Section) -> Result<Draft, Mistake> {
    let mut parts = Vec::new();
    let plain = plain_lines(text);
    let count = plain.len();
    let mut is_in_block = false;
    for (i, line) in plain.into_iter().enumerate() {
        if line.section.is_some_and(|s| s != section) {
            continue;
        }
        let number = i + 1;
        if line.is_lua {
            if !is_in_block {
                parts.push(Part::Lua(Block { line: number - 1, code: String::new() }));
                is_in_block = true;
            }
            if let Some(Part::Lua(block)) = parts.last_mut() {
                let above = block.code.matches('\n').count();
                block.code.extend(std::iter::repeat_n('\n', number - 1 - above));
                block.code.push_str(&line.text);
            }
            continue;
        }
        is_in_block &= line.then_lua;
        let text = line.text.trim();
        match text.to_lowercase().as_str() {
            "" | "{$asm}" | "{$lua}" | "{$strict}" | "[enable]" | "[disable]" => {}
            lower if lower.starts_with("{$") => return Err(Mistake::at(number, unknown_part(lower))),
            _ => match luacall(text) {
                // As a block of its own, which returns nothing: the text is Lua, as tables expect.
                Some(code) => parts.push(Part::Lua(Block {
                    line: number,
                    code: format!(
                        "{}{code}",
                        "
"
                        .repeat(number - 1)
                    ),
                })),
                None => parts.push(Part::Line(Line { number, text: text.into() })),
            },
        }
    }
    Ok(Draft { parts, count })
}

/// The Lua in `luacall(...)`.
fn luacall(text: &str) -> Option<&str> {
    let head = text.get(..8).filter(|h| h.eq_ignore_ascii_case("luacall("))?;
    let inner = text[head.len()..].trim_end().trim_end_matches(';').trim_end().strip_suffix(')')?;
    Some(inner)
}

fn unknown_part(mark: &str) -> String {
    let name = mark.trim_start_matches("{$").trim_end_matches('}');
    format!("this script needs {name}, which Scry cannot run yet")
}

impl Draft {
    pub fn blocks(&self) -> Vec<Block> {
        let block = |part: &Part| match part {
            Part::Lua(block) => Some(block.clone()),
            Part::Line(_) => None,
        };
        self.parts.iter().filter_map(block).collect()
    }

    /// Puts what each block returned in its place.
    pub fn fill(self, texts: &[String]) -> Result<Script, Mistake> {
        let (mut lines, mut returned) = (Vec::new(), Vec::new());
        let mut texts = texts.iter();
        let mut has_lua = false;
        for part in self.parts {
            let block = match part {
                Part::Line(line) => {
                    lines.push(line);
                    continue;
                }
                Part::Lua(block) => block,
            };
            has_lua = true;
            let text = texts.next().ok_or_else(|| Mistake::at(block.line, "this script needs Lua"))?;
            for line in plain_lines(text) {
                let text = line.text.trim();
                let lower = text.to_lowercase();
                if lower.is_empty() || lower == "{$asm}" || lower == "{$strict}" {
                    continue;
                }
                if line.section.is_some() || line.then_lua || lower.starts_with("{$") {
                    return Err(Mistake::at(block.line, format!("this Lua returned {text}, which cannot stand there")));
                }
                returned.push((block.line, text.to_string()));
                lines.push(Line { number: self.count + returned.len(), text: text.into() });
            }
        }
        let mut anonymous = 0;
        for line in &mut lines {
            if line.text == "@@:" {
                anonymous += 1;
                line.text = format!("@@{anonymous}:");
            }
            let text = replace_word(&line.text, "@f", &format!("@@{}", anonymous + 1));
            line.text = replace_word(&text, "@b", &format!("@@{anonymous}"));
        }
        Ok(Script { lines, count: self.count, returned, has_lua })
    }
}

impl Script {
    pub fn has_lua(&self) -> bool {
        self.has_lua
    }

    /// Whether code of it may go on in the game even when it fails.
    pub fn starts_threads(&self) -> bool {
        self.lines.iter().any(|l| command(&l.text).is_some_and(|c| c.0.starts_with("createthread")))
    }

    /// A mistake in a line that Lua returned is shown at its block.
    pub fn explain(&self, mistake: Mistake) -> Mistake {
        let returned = |line: usize| self.returned.get(line.checked_sub(self.count + 1)?);
        match mistake.line.and_then(returned) {
            Some((line, text)) => {
                Mistake::at(*line, format!("in \"{text}\", which this Lua returned: {}", mistake.text))
            }
            None => mistake,
        }
    }
}

/// The lines of each `[DISABLE]` part, from 1, its head included. A script may go back and forth.
pub fn disable_lines(text: &str) -> Vec<std::ops::Range<usize>> {
    let lines = plain_lines(text);
    let (mut out, mut start) = (Vec::new(), None);
    for (i, line) in lines.iter().enumerate() {
        match line.text.trim().to_ascii_lowercase().as_str() {
            "[disable]" => _ = start.get_or_insert(i + 1),
            "[enable]" => out.extend(start.take().map(|start| start..i + 1)),
            _ => {}
        }
    }
    // The last one goes on to the end, past a last line that is empty.
    out.extend(start.map(|start| start..text.split('\n').count() + 1));
    out
}

/// Puts lines at the end of both sections of a script. One without any text gets both.
pub fn add_to(text: &str, enable: &str, disable: &str) -> Result<String, String> {
    if text.trim().is_empty() {
        return Ok(format!("[ENABLE]\n{enable}\n[DISABLE]\n{disable}"));
    }
    let mut plain = plain_lines(text);
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let is = |line: &Plain, name: &str| line.text.trim().eq_ignore_ascii_case(name);
    plain.resize_with(lines.len(), Plain::default);
    // Where a section ends, and whether another language is spoken there.
    let end = |name: &str| {
        let start = plain.iter().position(|l| is(l, name))? + 1;
        let is_head = |l: &Plain| is(l, "[ENABLE]") || is(l, "[DISABLE]");
        let end = plain[start..].iter().position(is_head).map_or(lines.len(), |n| start + n);
        let section = plain[start - 1].section;
        let own = plain[..end].iter().filter(|l| !l.is_lua && (l.section.is_none() || l.section == section));
        let last = own.rev().map(|l| l.text.trim().to_lowercase()).find(|l| l.starts_with("{$"));
        let is_known = |l: String| matches!(l.as_str(), "{$asm}" | "{$strict}");
        Some((end, last.is_some_and(|l| !is_known(l))))
    };
    let missing = |name| format!("this script has no {name}: write [ENABLE] and [DISABLE] first, each on its own line");
    let ends = [
        (end("[ENABLE]").ok_or_else(|| missing("[ENABLE]"))?, enable),
        (end("[DISABLE]").ok_or_else(|| missing("[DISABLE]"))?, disable),
    ];
    if ends.iter().any(|((_, is_other), _)| *is_other) {
        return Err("one part of this script ends in Lua: write {$asm} on a line below that first".into());
    }
    let mut ends = ends.map(|((end, _), new)| (end, new));
    ends.sort_by_key(|e| std::cmp::Reverse(e.0));
    for (end, new) in ends {
        let mut at = end;
        while at > 0 && lines[at - 1].trim().is_empty() {
            at -= 1;
        }
        let is_first = is(&plain[at - 1], "[ENABLE]") || is(&plain[at - 1], "[DISABLE]");
        let new = new.trim_end().lines().map(str::to_string);
        let gap = |wanted: bool| wanted.then(String::new);
        let new: Vec<String> = gap(!is_first).into_iter().chain(new).chain(gap(end < lines.len())).collect();
        lines.splice(at..end, new);
    }
    let out = lines.join("\n") + "\n";
    // A comment that nobody closed swallows what comes after it.
    let count = |text: &str| plain_lines(text).iter().filter(|l| !l.text.trim().is_empty()).count();
    if count(&out) != count(text) + count(enable) + count(disable) {
        return Err("a comment in this script does not end: close it first".into());
    }
    Ok(out)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '@'
}

fn replace_word(text: &str, word: &str, new: &str) -> String {
    let mut out = String::new();
    let mut from = 0;
    for (at, _) in text.match_indices(word) {
        let free = !text[..at].ends_with(is_word) && !text[at + word.len()..].starts_with(is_word);
        if free && at >= from {
            out.push_str(&text[from..at]);
            out.push_str(new);
            from = at + word.len();
        }
    }
    out + &text[from..]
}

/// `name(a, b)` in its parts, for the names we know.
fn command(text: &str) -> Option<(String, Vec<&str>)> {
    const KNOWN: [&str; 21] = [
        "alloc",
        "globalalloc",
        "dealloc",
        "label",
        "registersymbol",
        "unregistersymbol",
        "define",
        "aobscan",
        "aobscanmodule",
        "aobscanregion",
        "assert",
        "readmem",
        "reassemble",
        "fullaccess",
        "createthread",
        "createthreadandwait",
        "loadlibrary",
        "include",
        "loadbinary",
        "aobscanex",
        "kalloc",
    ];
    let open = text.find('(')?;
    let name = text[..open].trim().to_lowercase();
    let inner = text[open + 1..].trim_end_matches(';').trim_end().strip_suffix(')')?;
    KNOWN.contains(&name.as_str()).then(|| (name, split_operands(inner)))
}

/// Sizes are decimal here, unlike everything else.
fn size(text: &str) -> Result<usize, String> {
    let text = text.trim();
    let hex = text.strip_prefix('$').or(text.strip_prefix("0x")).or(text.strip_prefix("0X"));
    let number = hex.map_or_else(|| text.parse().ok(), |h| usize::from_str_radix(h, 16).ok());
    number.filter(|n| *n <= 1 << 30).ok_or_else(|| format!("'{text}' is not a size"))
}

/// Does the searches of a script, up to the first that fails or until it is cancelled.
pub fn search(process: &Process, searches: &[Search], progress: &Progress) -> Result<Found, Mistake> {
    let all = || process.regions().iter().map(|r| (r.base, r.base + r.size)).collect();
    let places: Vec<Vec<(u64, u64)>> = searches.iter().map(|s| s.places.clone().unwrap_or_else(all)).collect();
    progress.total.store(places.iter().flatten().map(|p| p.1.saturating_sub(p.0)).sum(), Relaxed);
    let mut found = Found::new();
    for (search, places) in searches.iter().zip(&places) {
        let Search { line, name, pattern, .. } = search;
        // One that ends early counts as a whole.
        let before = progress.done.load(Relaxed);
        let at = find_pattern(process, places, pattern, progress);
        if progress.cancel.load(Relaxed) {
            return Err("cancelled".into());
        }
        progress.done.store(before + places.iter().map(|p| p.1.saturating_sub(p.0)).sum::<u64>(), Relaxed);
        let why = || format!("the code for {name} was not found; the game may have been updated");
        found.insert(*line, at.ok_or_else(|| Mistake::at(*line, why()))?);
    }
    Ok(found)
}

fn fits(bytes: &[u8], pattern: &[(u8, u8)]) -> bool {
    bytes.len() == pattern.len() && bytes.iter().zip(pattern).all(|(b, p)| b & p.1 == p.0 & p.1)
}

/// Memory is gone through in pieces of this size.
const PIECE: u64 = 1 << 20;

fn in_pieces(places: &[(u64, u64)]) -> Vec<(u64, u64)> {
    places.iter().flat_map(|&(start, end)| (start..end).step_by(PIECE as usize).map(move |at| (at, end))).collect()
}

/// Finds the places where bytes match.
struct Hunt<'a> {
    memory: &'a dyn Memory,
    pattern: &'a [(u8, u8)],
    /// The longest stretch of known bytes is looked for first: where it starts in the pattern.
    start: usize,
    finder: memchr::memmem::Finder<'static>,
}

impl<'a> Hunt<'a> {
    fn new(memory: &'a dyn Memory, pattern: &'a [(u8, u8)]) -> Self {
        let mut best = 0..0;
        let mut from = 0;
        for i in 0..=pattern.len() {
            if pattern.get(i).is_none_or(|p| p.1 != 0xff) {
                if i - from > best.len() {
                    best = from..i;
                }
                from = i + 1;
            }
        }
        let known: Vec<u8> = pattern[best.clone()].iter().map(|p| p.0).collect();
        Hunt { memory, pattern, start: best.start, finder: memchr::memmem::Finder::new(&known).into_owned() }
    }

    /// The matches that start in one piece, up to the first that is `last`.
    fn go(&self, (start, end): (u64, u64), progress: &Progress, mut last: impl FnMut(u64) -> bool) {
        if progress.cancel.load(Relaxed) {
            return;
        }
        progress.done.fetch_add(PIECE.min(end - start), Relaxed);
        let size = self.pattern.len();
        let len = (PIECE + size as u64 - 1).min(end - start) as usize;
        if len < size {
            return;
        }
        let mut bytes = vec![0; len];
        let failed = self.memory.read_parts(start, &mut bytes);
        let mut from = self.start;
        while let Some(at) = bytes.get(from..).and_then(|rest| self.finder.find(rest)) {
            let first = from + at - self.start;
            from += at + 1;
            let Some(here) = bytes.get(first..first + size) else { continue };
            if fits(here, self.pattern)
                && !failed.iter().any(|f| f.start < first + size && f.end > first)
                && last(start + first as u64)
            {
                return;
            }
        }
    }
}

/// The first place where the bytes match.
pub fn find_pattern(
    memory: &dyn Memory,
    places: &[(u64, u64)],
    pattern: &[(u8, u8)],
    progress: &Progress,
) -> Option<u64> {
    let hunt = Hunt::new(memory, pattern);
    in_pieces(places).par_iter().find_map_first(|&piece| {
        let mut found = None;
        hunt.go(piece, progress, |at| {
            found = Some(at);
            true
        });
        found
    })
}

/// All places in memory where bytes match, in order. None when there are more than `most`, or once cancelled.
pub fn find_all(
    memory: &dyn Memory,
    places: &[(u64, u64)],
    pattern: &[(u8, u8)],
    most: usize,
    progress: &Progress,
) -> Option<Vec<u64>> {
    let hunt = Hunt::new(memory, pattern);
    let count = AtomicUsize::new(0);
    let pieces = in_pieces(places);
    let found = pieces.par_iter().map(|&piece| {
        let mut found = Vec::new();
        hunt.go(piece, progress, |at| {
            found.push(at);
            count.fetch_add(1, Relaxed) >= most
        });
        found
    });
    let found = found.collect::<Vec<_>>().concat();
    (found.len() <= most && !progress.cancel.load(Relaxed)).then_some(found)
}

/// How many bytes of a pattern it takes, `least` or more, until nothing but `own` matches them.
/// None when the whole of it is not enough.
pub(crate) fn length_alone(
    memory: &dyn Memory,
    places: &[(u64, u64)],
    pattern: &[(u8, u8)],
    least: usize,
    own: u64,
    progress: &Progress,
) -> Option<usize> {
    let hunt = Hunt::new(memory, &pattern[..least]);
    // How far another place is the same.
    let same = |at: u64| {
        let mut bytes = vec![0; pattern.len()];
        let failed = memory.read_parts(at, &mut bytes);
        let end = failed.first().map_or(bytes.len(), |f| f.start);
        bytes[..end].iter().zip(pattern).take_while(|(b, p)| *b & p.1 == p.0 & p.1).count()
    };
    let pieces = in_pieces(places);
    let most = pieces.par_iter().map(|&piece| {
        let mut most = 0;
        hunt.go(piece, progress, |at| {
            if at != own {
                most = most.max(same(at));
            }
            most == pattern.len()
        });
        most
    });
    let most = most.max().unwrap_or(0);
    (most < pattern.len()).then_some(least.max(most + 1))
}

struct Run<'a> {
    env: &'a Env<'a>,
    /// Names with a fixed place: found code, new memory, and what `[ENABLE]` knew.
    fixed: HashMap<String, u64>,
    /// Where labels ended up in the last pass.
    labels: HashMap<String, u64>,
    /// Labels that were used before a place for them was known.
    missing: RefCell<Vec<Mistake>>,
    /// The line that is being worked out.
    line: Cell<usize>,
    wanted: Vec<String>,
    exports: &'a RefCell<HashMap<String, Option<u64>>>,
    pretended: Vec<(u64, u64)>,
}

impl Run<'_> {
    fn name(&self, name: &str, here: u64) -> Option<u64> {
        let lower = name.to_lowercase();
        if let Some(at) = self.labels.get(&lower) {
            return Some(*at);
        }
        if self.wanted.contains(&lower) {
            // Close by, until we know better.
            let text = format!("the label {name} is used but never placed");
            self.missing.borrow_mut().push(Mistake::at(self.line.get(), text));
            return Some(here);
        }
        self.fixed.get(&lower).copied().or_else(|| (self.env.lookup)(name)).or_else(|| {
            let mut known = self.exports.borrow_mut();
            *known.entry(lower).or_insert_with(|| exports::find(self.env.process, self.env.modules, name))
        })
    }

    fn eval(&self, text: &str, here: u64) -> Result<u64, String> {
        let text = text.trim();
        if let Some(value) = literal(text) {
            return value;
        }
        // Before numbers: a label may be called `add` or `face`.
        let lower = text.to_lowercase();
        if self.labels.contains_key(&lower) || self.wanted.contains(&lower) || self.fixed.contains_key(&lower) {
            return Ok(self.name(text, here).unwrap());
        }
        let symbol = |name: &str| self.name(name, here);
        let pointer_size = self.env.process.pointer_size();
        Context { memory: self.env.process, modules: self.env.modules, pointer_size, symbol: &symbol }.eval(text)
    }
}

/// [`run_script`] for one section of a script without Lua.
pub fn run(
    env: &Env,
    text: &str,
    section: Section,
    before: &Traces,
    found: &Found,
    check: bool,
) -> Result<Ran, Mistake> {
    run_script(env, &read(text, section)?.fill(&[])?, section, before, found, check)
}

/// Compiles one section and, unless this is only a check, carries it out. Does not search by itself: what it
/// looks for and is not in `found` comes back instead. That may happen more than once.
pub fn run_script(
    env: &Env,
    script: &Script,
    section: Section,
    before: &Traces,
    found: &Found,
    check: bool,
) -> Result<Ran, Mistake> {
    let ran = run_part(env, script, section, before, found, check);
    if let Ok(Ran::Done(outcome)) = &ran {
        for at in &outcome.freed {
            let _ = env.process.free(*at);
        }
    }
    ran
}

/// The same for what may be put back later on: the memory it is done with is left to the caller, as code that is put
/// back may lead there again.
pub fn run_part(
    env: &Env,
    script: &Script,
    section: Section,
    before: &Traces,
    found: &Found,
    check: bool,
) -> Result<Ran, Mistake> {
    let mut lines = script.lines.clone();
    // Lua may have done all there is to do.
    if section == Section::Enable && lines.is_empty() && !script.has_lua {
        return Err("there is nothing in this script".into());
    }
    let mut made = Vec::new();
    let result = run_lines(env, &mut lines, before, found, check, &mut made);
    if result.is_err() {
        // Nothing points there yet.
        for (at, _) in made {
            let _ = env.process.free(at);
        }
    }
    result.map_err(|e| script.explain(e))
}

fn run_lines(
    env: &Env,
    lines: &mut Vec<Line>,
    before: &Traces,
    found: &Found,
    check: bool,
    made: &mut Vec<(u64, Vec<String>)>,
) -> Result<Ran, Mistake> {
    let process = env.process;
    let at_line = |line: &Line, e: String| Mistake::at(line.number, e);

    // Defines are plain text, so they come first.
    let mut defines: Vec<(String, String)> = Vec::new();
    for line in lines.iter_mut() {
        if let Some((name, args)) = command(&line.text).filter(|c| c.0 == "define") {
            let [word, value] = args[..] else {
                return Err(at_line(line, format!("{name} needs a name and a value")));
            };
            let value = defines.iter().fold(value.to_string(), |v, (w, new)| replace_word(&v, w, new));
            defines.push((word.into(), value));
            line.text.clear();
        } else {
            for (word, value) in &defines {
                line.text = replace_word(&line.text, word, value);
            }
        }
    }
    lines.retain(|l| !l.text.is_empty());

    let known = RefCell::default();
    let mut state = Run {
        env,
        fixed: before.names.clone(),
        labels: HashMap::new(),
        missing: RefCell::default(),
        line: Cell::default(),
        wanted: Vec::new(),
        exports: &known,
        pretended: before.pretended.clone(),
    };

    // Then the code to look for: anything else may count from it.
    let mut allocs: Vec<(usize, String, usize, Option<String>, bool)> = Vec::new();
    let mut searches = Vec::new();
    // As they are written, for the caller.
    let mut spelled = HashMap::new();
    for line in lines.iter() {
        let Some((name, args)) = command(&line.text) else { continue };
        let fail = |e: String| at_line(line, e);
        let need = |n: usize| match args.len() >= n {
            true => Ok(()),
            false => Err(fail(format!("{name} needs {n} values"))),
        };
        match name.as_str() {
            "aobscan" | "aobscanmodule" | "aobscanregion" => {
                let count = match name.as_str() {
                    "aobscan" => 2,
                    "aobscanmodule" => 3,
                    _ => 4,
                };
                need(count)?;
                let pattern = parse_pattern(&args[count - 1..].join(" ")).map_err(fail)?;
                if let Some(&at) = found.get(&line.number) {
                    // The game went on meanwhile.
                    if !process.read_vec(at, pattern.len()).is_some_and(|now| fits(&now, &pattern)) {
                        return Err(fail(format!("the code for {} changed while it was looked for", args[0])));
                    }
                    state.fixed.insert(args[0].to_lowercase(), at);
                    continue;
                }
                let places = match count {
                    2 => None,
                    3 => {
                        let wanted = args[1].trim_matches('"');
                        let module = module_named(env.modules, &env.process.name, wanted);
                        let module = module.ok_or_else(|| fail(format!("the game has no module {wanted}")))?;
                        Some(vec![(module.base, module.base + module.size)])
                    }
                    // It may count from what is not found yet.
                    _ if !searches.is_empty() => return Ok(Ran::Search(searches)),
                    _ => Some(vec![(state.eval(args[1], 0).map_err(fail)?, state.eval(args[2], 0).map_err(fail)?)]),
                };
                searches.push(Search { line: line.number, name: args[0].into(), places, pattern });
            }
            "alloc" | "globalalloc" => {
                need(2)?;
                let near = args.get(2).map(|n| n.to_string());
                let bytes = size(args[1]).map_err(fail)?.max(1);
                spelled.insert(args[0].to_lowercase(), args[0].to_string());
                allocs.push((line.number, args[0].to_lowercase(), bytes, near, name == "globalalloc"));
            }
            "label" => state.wanted.extend(args.iter().map(|a| a.to_lowercase())),
            "loadlibrary" | "include" | "loadbinary" | "aobscanex" | "kalloc" => {
                return Err(fail(format!("{name} is not supported yet")));
            }
            _ => {}
        }
    }
    if !searches.is_empty() {
        return Ok(Ran::Search(searches));
    }
    for line in lines.iter() {
        let Some((_, args)) = command(&line.text).filter(|c| c.0 == "assert") else { continue };
        let fail = |e: String| at_line(line, e);
        let [place, bytes @ ..] = &args[..] else { return Err(fail("assert needs an address and bytes".into())) };
        let pattern = parse_pattern(&bytes.join(" ")).map_err(fail)?;
        let at = state.eval(place, 0).map_err(fail)?;
        if !process.read_vec(at, pattern.len()).is_some_and(|now| fits(&now, &pattern)) {
            return Err(fail(format!("the game's code at {place} is not what this script expects")));
        }
    }

    // One block for all new memory near the same place, so that its parts reach each other.
    let mut registered = Vec::new();
    let nearest = allocs.iter().find_map(|a| a.3.clone());
    let mut groups: Vec<Group> = Vec::new();
    let mut placed = Vec::new();
    for (line, name, bytes, near, global) in allocs {
        // Memory for everyone is made once and then stays.
        if global && let Some(at) = (env.lookup)(&name) {
            state.fixed.insert(name, at);
            continue;
        }
        let near = near.or(nearest.clone());
        match groups.iter_mut().find(|g| g.0 == near && g.1 == global) {
            Some(group) => group.2.push((name, bytes)),
            None => groups.push((near, global, vec![(name, bytes)], line)),
        }
    }
    for (near, global, parts, line) in groups {
        let near = near.map(|n| state.eval(&n, 0)).transpose().map_err(|e| Mistake::at(line, e))?;
        let total: usize = parts.iter().map(|p| p.1.next_multiple_of(16)).sum();
        let mut at = match check {
            true => near.unwrap_or(0x1000_0000).wrapping_add(0x100_0000) & !0xffff,
            false => {
                let why = |e| Mistake::at(line, format!("no memory for the script: {e}"));
                process.alloc(total, near).map_err(why)?
            }
        };
        if check {
            state.pretended.push((at, at + total as u64));
        }
        if !check && !global {
            made.push((at, parts.iter().map(|p| p.0.clone()).collect()));
        }
        for (name, bytes) in parts {
            if global {
                registered.push((name.clone(), at));
            }
            placed.push((spelled.remove(&name).unwrap_or_else(|| name.clone()), at, bytes));
            state.fixed.insert(name, at);
            at += bytes.next_multiple_of(16) as u64;
        }
    }

    // A place that nobody knows yet is a label, declared or not.
    for line in lines.iter() {
        if let Some(name) = place(&line.text) {
            let lower = name.to_lowercase();
            let plain = name.chars().all(|c| is_word(c) || c == '.') && u64::from_str_radix(name, 16).is_err();
            if plain && !state.wanted.contains(&lower) && state.name(name, 0).is_none() {
                if let Some(why) = (env.no_address)(name) {
                    return Err(Mistake { line: Some(line.number), text: why });
                }
                state.wanted.push(lower);
            }
        }
    }

    // Jumps have different lengths, which moves the labels, which changes the jumps.
    let mut lengths = vec![0; lines.len()];
    let mut writes = Vec::new();
    let mut too_long = None;
    for pass in 0.. {
        if pass == 50 {
            return Err("the labels in this script do not settle".into());
        }
        state.missing.borrow_mut().clear();
        let (new_writes, labels, cramped) =
            one_pass(&state, lines, &mut lengths).map_err(|(i, e)| at_line(&lines[i], e))?;
        let settled = labels == state.labels;
        writes = new_writes;
        state.labels = labels;
        if settled {
            too_long = cramped;
            break;
        }
    }
    if let Some(mistake) = state.missing.borrow().first() {
        return Err(mistake.clone());
    }
    if let Some((i, e)) = too_long {
        return Err(at_line(&lines[i], e));
    }

    // From here on names are only looked up, and then the game is changed.
    let mut unregistered = Vec::new();
    let mut threads = Vec::new();
    let mut open = Vec::new();
    let mut gone = Vec::new();
    for line in lines.iter() {
        let Some((name, args)) = command(&line.text) else { continue };
        let fail = |e: String| at_line(line, e);
        match name.as_str() {
            "registersymbol" => {
                for name in args.iter().flat_map(|a| a.split_whitespace()) {
                    let at = state.eval(name, 0).map_err(fail)?;
                    registered.push((name.to_lowercase(), at));
                }
            }
            "unregistersymbol" => {
                unregistered.extend(args.iter().flat_map(|a| a.split_whitespace()).map(str::to_lowercase));
            }
            "createthread" | "createthreadandwait" if !args.is_empty() => {
                let wait = args.get(1).and_then(|t| size(t).ok()).unwrap_or(5000).min(10_000) as u64;
                let wait = (name == "createthreadandwait").then_some(Duration::from_millis(wait));
                threads.push((state.eval(args[0], 0).map_err(fail)?, wait));
            }
            "fullaccess" if args.len() >= 2 => {
                open.push((state.eval(args[0], 0).map_err(fail)?, size(args[1]).map_err(fail)?));
            }
            "dealloc" => gone.extend(args.iter().map(|a| a.to_lowercase())),
            _ => {}
        }
    }
    let written = writes.iter().map(|w| w.1.len()).sum();
    let mut traces =
        Traces { names: state.fixed.clone(), blocks: before.blocks.clone(), pretended: state.pretended.clone() };
    traces.names.extend(state.labels.clone());
    if check {
        let (writes, freed) = Default::default();
        let allocs = placed;
        return Ok(Ran::Done(Outcome { traces, registered, unregistered, written, writes, allocs, freed }));
    }

    for (at, len) in open {
        process.allow_everything(at, len).map_err(|e| format!("fullaccess({at:X}): {e}"))?;
    }
    let mut undo: Vec<(u64, Vec<u8>, Vec<u8>)> = Vec::new();
    let put_back = |undo: &[(u64, Vec<u8>, Vec<u8>)]| {
        for (at, old, _) in undo.iter().rev() {
            let _ = process.write(*at, old);
        }
    };
    // New memory first and the game's own code last: that is what leads there.
    let is_new = |at: u64| made.iter().chain(&traces.blocks).any(|b| at >= b.0 && at - b.0 < 1 << 30);
    writes.sort_by_key(|w| !is_new(w.0) || env.modules.iter().any(|m| w.0 >= m.base && w.0 - m.base < m.size));
    for (at, bytes) in writes {
        let old = process.read_vec(at, bytes.len());
        if let Err(e) = process.write(at, &bytes) {
            put_back(&undo);
            return Err(format!("cannot write at {at:X}: {e}").into());
        }
        undo.extend(old.map(|old| (at, old, bytes)));
    }
    traces.blocks.append(made);
    for (at, wait) in threads {
        if let Err(e) = process.run_thread(at, wait) {
            put_back(&undo);
            // The game may be in our memory by now, so that must stay.
            let text = "What the script wrote was put back, but not what its threads did, and its new memory stays";
            return Err(format!("createthread({at:X}): {e}. {text}").into());
        }
    }
    let mut freed = Vec::new();
    for block in &mut traces.blocks {
        block.1.retain(|name| !gone.contains(name));
        if block.1.is_empty() {
            freed.push(block.0);
        }
    }
    traces.blocks.retain(|b| !b.1.is_empty());
    Ok(Ran::Done(Outcome { traces, registered, unregistered, written, writes: undo, allocs: placed, freed }))
}

/// New memory in one block: near what, for everyone, names with sizes, and the line it is from.
type Group = (Option<String>, bool, Vec<(String, usize)>, usize);

/// The name in `name:`, which says where the following lines go.
fn place(text: &str) -> Option<&str> {
    let name = text.strip_suffix(':')?.trim();
    (!name.is_empty()).then_some(name)
}

/// Last a line that is wrong if this turns out to be the final pass.
type Pass = (Vec<(u64, Vec<u8>)>, HashMap<String, u64>, Option<(usize, String)>);

fn one_pass(state: &Run, lines: &[Line], lengths: &mut [usize]) -> Result<Pass, (usize, String)> {
    let mut writes: Vec<(u64, Vec<u8>)> = Vec::new();
    let mut labels = HashMap::new();
    let mut here: Option<u64> = None;
    // Jumps that take more than the usual five bytes: the line, from where and to where.
    let mut long: Vec<(usize, u64, u64)> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let fail = |e: String| (i, e);
        state.line.set(line.number);
        if let Some(name) = place(&line.text) {
            let lower = name.to_lowercase();
            if state.wanted.contains(&lower) {
                let at = here.ok_or_else(|| fail(format!("{name} comes before any address")))?;
                if labels.insert(lower, at).is_some() {
                    return Err(fail(format!("the label {name} is there twice")));
                }
            } else {
                let at = state.eval(name, 0).map_err(fail)?;
                here = Some(at);
                writes.push((at, Vec::new()));
            }
            continue;
        }
        let bytes = match command(&line.text) {
            Some((name, _)) if name != "readmem" && name != "reassemble" => continue,
            other => {
                let Some(at) = here else {
                    return Err(fail(format!("'{}' comes before any address", line.text)));
                };
                let bytes = match &other {
                    Some((name, args)) => copied(state, name, args, at),
                    None => emit(state, &line.text, at, lengths[i]),
                };
                bytes.map_err(fail)?
            }
        };
        lengths[i] = bytes.len();
        if let Some(at) = here.filter(|_| bytes.len() == 14 && bytes.starts_with(&FAR_JUMP)) {
            long.push((i, at, at + bytes.len() as u64));
        }
        here = here.map(|at| at + bytes.len() as u64);
        writes.last_mut().unwrap().1.extend(bytes);
    }
    // Nops after a jump fill what a short one leaves over.
    let filled = long.iter().find(|&&(i, ..)| {
        let next = lines[i + 1..].iter().find(|l| command(&l.text).is_none());
        next.is_some_and(|l| l.text.split_whitespace().next().is_some_and(|w| w.eq_ignore_ascii_case("nop")))
    });
    let filled = filled.map(|&(i, ..)| {
        let text =
            "this jump goes further than 2 GB, which takes 14 bytes, but the nops after it are what a jump of 5 leaves";
        (i, text.to_string())
    });
    // Whoever wrote the script made room for a short one.
    let cramped = long.iter().find_map(|&(i, from, to)| {
        let next = writes.iter().map(|w| w.0).find(|at| *at > from && *at < to)?;
        let text = "this jump goes further than 2 GB, which takes 14 bytes, but the script goes on";
        Some((i, format!("{text} {} bytes after its start", next - from)))
    });
    writes.retain(|w| !w.1.is_empty());
    Ok((writes, labels, cramped.or(filled)))
}

/// How a jump beyond 2 GB starts. The address comes after it.
pub(crate) const FAR_JUMP: [u8; 6] = [0xff, 0x25, 0, 0, 0, 0];

/// What is in the game now: as it is, or as code that also works from another place.
fn copied(state: &Run, name: &str, args: &[&str], at: u64) -> Result<Vec<u8>, String> {
    let process = state.env.process;
    let from = state.eval(args.first().ok_or("an address is missing")?, at)?;
    let unreadable = || format!("cannot read {from:X}");
    if name == "readmem" {
        let len = size(args.get(1).ok_or("readmem needs a size")?)?;
        if state.pretended.iter().any(|p| from >= p.0 && from < p.1) {
            return Ok(vec![0; len]);
        }
        return process.read_vec(from, len).ok_or_else(unreadable);
    }
    let mut bytes = vec![0; 15];
    let failed = process.read_parts(from, &mut bytes);
    bytes.truncate(failed.first().map_or(15, |f| f.start));
    let bits = if process.is_64 { 64 } else { 32 };
    let mut i = Decoder::with_ip(bits, &bytes, from, DecoderOptions::NONE).decode();
    if i.is_invalid() {
        return Err(unreadable());
    }
    i.as_near_branch();
    let mut encoder = Encoder::new(bits);
    encoder.encode(&i, at).map_err(|e| format!("the code at {from:X} cannot be moved here: {e}"))?;
    Ok(encoder.take_buffer())
}

fn emit(state: &Run, text: &str, at: u64, min_len: usize) -> Result<Vec<u8>, String> {
    let (word, rest) = match text.find(char::is_whitespace) {
        Some(end) => (text[..end].to_lowercase(), text[end..].trim()),
        None => (text.to_lowercase(), ""),
    };
    let width = match word.as_str() {
        "db" | "resb" => 1,
        "dw" | "resw" => 2,
        "dd" | "resd" => 4,
        "dq" | "resq" => 8,
        "align" => {
            let mut parts = rest.split([' ', ',']).filter(|p| !p.is_empty());
            let to = parts.next().and_then(|n| u64::from_str_radix(n, 16).ok()).filter(|n| (1..=0x10000).contains(n));
            let to = to.ok_or("align needs a number")?;
            let fill = parts.next().map_or(Ok(0), |f| u8::from_str_radix(f, 16)).map_err(|_| "not a byte")?;
            return Ok(vec![fill; (at.next_multiple_of(to) - at) as usize]);
        }
        _ => return assemble(text, at, state.env.process.is_64, min_len, &|t| state.eval(t, at)),
    };
    if word.starts_with("res") {
        return Ok(vec![0; size(rest)? * width]);
    }
    let mut out = Vec::new();
    for value in values(rest) {
        let text = value.strip_prefix(['\'', '"']).and_then(|v| v.strip_suffix(['\'', '"']));
        // In quotes: letters in `db`, a module's name elsewhere.
        if let (Some(text), 1) = (text, width) {
            out.extend(text.bytes());
        } else if value.starts_with('?') {
            out.extend(vec![0; width]);
        } else {
            let number = state.eval(value, at)?;
            let bits = width as u32 * 8;
            let fits = bits == 64 || number >> bits == 0 || (number as i64) < 0 && number as i64 >= -(1 << (bits - 1));
            if !fits {
                return Err(format!("'{value}' does not fit into {width} bytes"));
            }
            out.extend(&number.to_le_bytes()[..width]);
        }
    }
    if out.is_empty() { Err(format!("{word} needs values")) } else { Ok(out) }
}

/// Between commas, or between spaces where that does not cut something in two.
fn values(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for part in split_operands(text) {
        let (mut from, mut quoted) = (0, false);
        let bytes = part.as_bytes();
        for i in 0..bytes.len() {
            quoted ^= bytes[i] == b'\'' || bytes[i] == b'"';
            if bytes[i] != b' ' || quoted {
                continue;
            }
            let (left, right) = (part[from..i].trim_end(), part[i..].trim_start());
            let joined = left.is_empty() || left.ends_with([')', '+', '-', '*']) || right.starts_with(['+', '-', '*']);
            if !joined {
                out.push(left);
                from = i;
            }
        }
        out.push(&part[from..]);
    }
    out.into_iter().map(str::trim).filter(|v| !v.is_empty()).collect()
}

/// The instructions of a section, for checking that we know them all.
pub fn instructions(text: &str, section: Section) -> Result<Vec<String>, String> {
    let is_data = |t: &str| {
        let word = t.split_whitespace().next().unwrap_or("").to_lowercase();
        matches!(word.as_str(), "db" | "dw" | "dd" | "dq" | "align" | "resb" | "resw" | "resd" | "resq")
    };
    let script = read(text, section).and_then(|draft| draft.fill(&[])).map_err(|e| e.to_string())?;
    let lines = script.lines.into_iter().map(|l| l.text);
    Ok(lines.filter(|t| command(t).is_none() && place(t).is_none() && !is_data(t)).collect())
}

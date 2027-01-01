//! Ways to a value through pointers: searched for, kept, compared with a later run of the game, and saved.

use crate::{Running, Session, WayList};
use scry_core::Memory;
use scry_core::address::{describe, module_at};
use scry_core::pointers::{Cut, Path, Settings, Starts, find, follow};
use scry_core::process::{Module, Process};
use scry_core::scan::Progress;
use scry_core::value::{Style, ValueType};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{TryRecvError, channel};

/// A [`Path`] that also means something in the next run, where the modules are elsewhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Way {
    pub module: String,
    /// Where it starts, from the beginning of the module.
    pub start: u64,
    pub offsets: Vec<u64>,
}

impl Way {
    fn new(path: Path, modules: &[Module]) -> Option<Self> {
        let module = module_at(path.base, modules)?;
        Some(Way { module: module.name.clone(), start: path.base - module.base, offsets: path.offsets })
    }

    /// Where it starts, as a table has it: `"game.exe"+1A0`.
    pub fn address(&self) -> String {
        format!("\"{}\"+{:X}", self.module, self.start)
    }

    /// Where it leads right now. None when its module is not there, or a pointer on the way leads nowhere.
    pub fn follow(&self, process: &Process, modules: &[Module]) -> Option<u64> {
        self.follow_from(process, base_of(&self.module, modules)?)
    }

    pub(crate) fn follow_from(&self, process: &Process, base: u64) -> Option<u64> {
        let path = Path { base: base.wrapping_add(self.start), offsets: self.offsets.clone() };
        follow(process, process.pointer_size(), &path)
    }
}

pub(crate) fn base_of(name: &str, modules: &[Module]) -> Option<u64> {
    modules.iter().find(|m| m.name.eq_ignore_ascii_case(name)).map(|m| m.base)
}

/// What a search found, or what comparing left of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ways {
    /// What the value is called.
    pub name: String,
    /// The program they were found in.
    pub game: String,
    /// What the search was told.
    pub settings: Settings,
    /// What the search left out.
    pub cut: Cut,
    pub all: Vec<Way>,
    /// The process they were last found or compared in. None when they come from a file.
    pub process: Option<u32>,
    /// Where they led then. None from a file, or after comparing with a value.
    pub target: Option<u64>,
    /// How many there were before they were compared.
    pub before: Option<usize>,
    /// The search was slower than it could be: [`scry_core::pointers::Found::was_reread`].
    pub was_reread: bool,
}

/// The first line of a file. The number goes up when an older Scry would misread what comes after it;
/// lines with an unknown first word are skipped, so those can be added without that.
const HEAD: &str = "scry pointers ";
const VERSION: u32 = 1;

impl Ways {
    /// A line for each: `way "game.exe"+1A0 18 24`, the offset that is added first in front.
    pub fn to_text(&self) -> String {
        let line = |text: &str| text.replace(char::is_control, " ");
        let mut out = format!("{HEAD}{VERSION}\nname {}\ngame {}\n", line(&self.name), line(&self.game));
        out += &settings_text(&self.settings);
        if self.cut.ways {
            out += "cut-ways\n";
        }
        if let Some(pointers) = self.cut.places {
            out += &format!("cut-places {pointers}\n");
        }
        for way in &self.all {
            out += &format!("way {}", way.address());
            for offset in &way.offsets {
                out += &format!(" {offset:X}");
            }
            out.push('\n');
        }
        out
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut lines = text.lines();
        let version = lines.next().and_then(|l| l.strip_prefix(HEAD)?.trim().parse::<u32>().ok());
        match version {
            None => return Err("this file holds no pointers of Scry".into()),
            Some(version) if version > VERSION => return Err("this file was saved by a newer Scry".into()),
            Some(_) => {}
        }
        let mut out = Ways::default();
        let mut settings = Settings::default();
        for (i, line) in lines.enumerate() {
            let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
            match word {
                "name" => out.name = rest.into(),
                "game" => out.game = rest.into(),
                "cut-ways" => out.cut.ways = true,
                "cut-places" => out.cut.places = rest.trim().parse().ok(),
                "way" => out.all.push(parse_way(rest).ok_or(format!("line {} makes no sense: {line}", i + 2))?),
                _ => read_setting(&mut settings, word, rest).unwrap_or_default(),
            }
        }
        // The ways are of use without them.
        if settings.check().is_ok() {
            out.settings = settings;
        }
        if out.all.is_empty() { Err("there are no pointers in this file".into()) } else { Ok(out) }
    }
}

/// A line for each: `depth 5`, `reach FFF`, `start not-windows` or `start "game.exe" "engine.dll"`, `end 18 24`.
/// The last two are only there when they say something.
fn settings_text(settings: &Settings) -> String {
    let mut out = format!("depth {}\nreach {:X}\n", settings.depth, settings.reach);
    match &settings.starts {
        Starts::Any => {}
        Starts::NotWindows => out += "start not-windows\n",
        Starts::Only(names) => {
            let names: Vec<_> = names.iter().map(|name| format!("\"{name}\"")).collect();
            out += &format!("start {}\n", names.join(" "));
        }
    }
    if !settings.ends.is_empty() {
        let ends: Vec<_> = settings.ends.iter().map(|offset| format!("{offset:X}")).collect();
        out += &format!("end {}\n", ends.join(" "));
    }
    out
}

/// None, and nothing changed, for a line that is something else.
fn read_setting(settings: &mut Settings, word: &str, rest: &str) -> Option<()> {
    match word {
        "depth" => settings.depth = rest.trim().parse().ok()?,
        "reach" => settings.reach = u64::from_str_radix(rest.trim(), 16).ok()?,
        "start" if rest.trim() == "not-windows" => settings.starts = Starts::NotWindows,
        "start" => {
            // Every second part is between quotes.
            let names: Vec<_> = rest.split('"').skip(1).step_by(2).map(String::from).collect();
            settings.starts = (!names.is_empty()).then_some(Starts::Only(names))?;
        }
        "end" => {
            let offsets = rest.split_whitespace().map(|n| u64::from_str_radix(n, 16).ok());
            settings.ends = offsets.collect::<Option<_>>()?;
        }
        _ => return None,
    }
    Some(())
}

fn parse_way(text: &str) -> Option<Way> {
    let (module, rest) = text.trim().strip_prefix('"')?.split_once("\"+")?;
    let mut numbers = rest.split_whitespace().map(|n| u64::from_str_radix(n, 16).ok());
    let start = numbers.next()??;
    let offsets = numbers.collect::<Option<Vec<_>>>()?;
    (!offsets.is_empty()).then(|| Way { module: module.into(), start, offsets })
}

const REREAD: &str = "The pointers of this game did not all fit in a quarter of the free memory (at most 2 GB), so the \
                      pointer scan read part of the game again for each offset. That takes longer; nothing is missing.";

/// What the ways have to lead to in order to be kept.
#[derive(Clone, Debug)]
pub enum Aim {
    Address(u64),
    /// Any place that holds this value.
    Value {
        text: String,
        kind: ValueType,
        style: Style,
    },
}

#[derive(Default)]
pub struct PointerSearch {
    /// Stay until something else takes their place, also when the game ends.
    pub kept: Option<Arc<Ways>>,
    earlier: Vec<Arc<Ways>>,
    running: Option<Running<Result<Ways, String>>>,
    is_comparing: bool,
    /// Those that fit a filter, in another order.
    pub list: WayList,
}

impl PointerSearch {
    /// How far a running search or comparison is, from 0 to 1.
    pub fn progress(&self) -> Option<f32> {
        self.running.as_ref().map(|r| r.progress.fraction())
    }

    /// What runs is no search, but compares what was found.
    pub fn is_comparing(&self) -> bool {
        self.running.is_some() && self.is_comparing
    }

    /// Without the session's lock: both can take long.
    fn start(&mut self, is_comparing: bool, work: impl FnOnce(&Progress) -> Result<Ways, String> + Send + 'static) {
        self.cancel();
        let progress = Arc::new(Progress::default());
        let (send, result) = channel();
        self.running = Some(Running { result, progress: progress.clone() });
        self.is_comparing = is_comparing;
        std::thread::spawn(move || drop(send.send(work(&progress))));
    }

    pub fn can_undo(&self) -> bool {
        !self.earlier.is_empty() && self.running.is_none()
    }

    fn replace(&mut self, new: Ways) {
        self.earlier.extend(self.kept.replace(Arc::new(new)));
    }

    pub(crate) fn undo(&mut self) {
        if self.can_undo() {
            self.kept = self.earlier.pop();
        }
    }

    pub(crate) fn forget(&mut self) {
        self.cancel();
        self.earlier.extend(self.kept.take());
    }

    /// Ends a running search. What was there before it stays.
    pub(crate) fn cancel(&mut self) {
        if let Some(running) = self.running.take() {
            running.progress.cancel.store(true, Relaxed);
        }
    }
}

impl Session {
    pub(crate) fn find_pointers(&mut self, name: String, target: u64, settings: Settings) -> Result<(), String> {
        let process = self.process()?;
        settings.check()?;
        if !self.modules.iter().any(|m| settings.starts.allows(m)) {
            return Err("this program has none of the chosen modules".into());
        }
        let modules = self.modules.clone();
        self.pointers.start(false, move |progress| {
            let (regions, size) = (process.regions(), process.pointer_size());
            let found = find(&*process, &regions, &modules, size, target, &settings, progress);
            let all = found.all.into_iter().filter_map(|path| Way::new(path, &modules)).collect();
            let (game, process) = (process.name.clone(), Some(process.pid));
            let (cut, was_reread) = (found.cut, found.was_reread);
            Ok(Ways { name, game, settings, cut, all, process, target: Some(target), before: None, was_reread })
        });
        Ok(())
    }

    pub(crate) fn poll_pointers(&mut self) {
        self.pointers.list.poll();
        let Some(running) = &self.pointers.running else { return };
        match running.result.try_recv() {
            Ok(done) => {
                self.pointers.running = None;
                match done {
                    Ok(ways) => {
                        if ways.was_reread {
                            self.say(REREAD, false);
                        }
                        self.pointers.replace(ways);
                    }
                    Err(text) => self.say(text, true),
                }
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.pointers.running = None;
                self.say("the pointer search stopped unexpectedly", true);
            }
        }
    }

    /// Keeps only the ways that lead there now. When none does, that is more likely a mistake: all stay.
    pub(crate) fn compare_pointers(&mut self, aim: Aim) -> Result<(), String> {
        let process = self.process()?;
        if self.pointers.running.is_some() {
            return Err("the search or comparison before it has not ended yet".into());
        }
        let old = self.pointers.kept.clone().ok_or("there is no search to compare with")?;
        if let Aim::Value { text, kind, style } = &aim {
            // So that a mistake in it is told, and not taken for a value that is nowhere.
            holds(&vec![0; kind.size()], text, *kind, *style)?;
        }
        let modules = self.modules.clone();
        self.pointers.start(true, move |progress| compare(&old, &aim, &process, &modules, progress));
        Ok(())
    }

    pub(crate) fn save_pointers(&mut self, path: PathBuf) -> Result<(), String> {
        let kept = self.pointers.kept.clone().ok_or("there are no pointers to save")?;
        std::fs::write(&path, kept.to_text()).map_err(|e| format!("cannot save {}: {e}", path.display()))?;
        self.say(format!("Saved {}", path.display()), false);
        Ok(())
    }

    pub(crate) fn open_pointers(&mut self, path: PathBuf) -> Result<(), String> {
        let text = std::fs::read(&path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
        let ways = Ways::parse(&String::from_utf8_lossy(&text))?;
        self.pointers.cancel();
        self.pointers.replace(ways);
        Ok(())
    }
}

fn compare(old: &Ways, aim: &Aim, process: &Process, modules: &[Module], progress: &Progress) -> Result<Ways, String> {
    progress.total.store(old.all.len() as u64, Relaxed);
    let mut bases: HashMap<&str, Option<u64>> = HashMap::new();
    for way in &old.all {
        bases.entry(&way.module).or_insert_with(|| base_of(&way.module, modules));
    }
    let fits = |way: &&Way| {
        // Nobody waits for the answer any more.
        if progress.cancel.load(Relaxed) {
            return false;
        }
        progress.done.fetch_add(1, Relaxed);
        let Some(at) = bases[way.module.as_str()].and_then(|base| way.follow_from(process, base)) else { return false };
        match aim {
            Aim::Address(target) => at == *target,
            Aim::Value { text, kind, style } => {
                let bytes = process.read_vec(at, kind.size());
                bytes.is_some_and(|b| holds(&b, text, *kind, *style) == Ok(true))
            }
        }
    };
    let all: Vec<Way> = old.all.iter().filter(fits).cloned().collect();
    let target = match aim {
        Aim::Address(target) => Some(*target),
        Aim::Value { .. } => None,
    };
    if all.is_empty() {
        let to = match aim {
            Aim::Address(target) => describe(*target, modules),
            Aim::Value { text, .. } => format!("the value {}", text.trim()),
        };
        return Err(format!("None of the {} ways leads to {to} now. They are kept as they were.", old.all.len()));
    }
    Ok(Ways {
        name: old.name.clone(),
        game: process.name.clone(),
        settings: old.settings.clone(),
        cut: old.cut,
        all,
        process: Some(process.pid),
        target,
        before: Some(old.all.len()),
        was_reread: false,
    })
}

/// Whether these bytes are the value as typed. As in a scan, 1.5 is everything that rounds to 1.5.
pub(crate) fn holds(bytes: &[u8], text: &str, kind: ValueType, style: Style) -> Result<bool, String> {
    let typed = kind.parse(text, style, bytes)?;
    if let ValueType::Number { kind: number, .. } = kind
        && number.is_float()
        && !style.hex
    {
        let decimal = text.trim().replace(',', ".");
        if let (Ok(want), Ok(now)) = (decimal.parse::<f64>(), kind.format(bytes, style).parse::<f64>())
            && !decimal.contains(['e', 'E'])
        {
            let decimals = decimal.split('.').nth(1).map_or(0, str::len);
            return Ok((now - want).abs() <= 0.5 * 10f64.powi(-(decimals as i32)));
        }
    }
    // Text ends with a zero, for which there may be no room.
    let len = typed.len().min(bytes.len());
    Ok(typed[..len] == bytes[..len])
}

#[cfg(test)]
mod tests {
    use super::*;
    use scry_core::value::Number;

    #[test]
    fn a_file_brings_back_the_ways() {
        let way = |start, offsets: &[u64]| Way { module: "My Game+.exe".into(), start, offsets: offsets.into() };
        let all = vec![way(0x1a0, &[0x18, 0x24]), way(0, &[0])];
        let starts = Starts::Only(vec!["My Game+.exe".into(), "engine.dll".into()]);
        let settings = Settings { depth: 7, reach: 0x1f00, starts, ends: vec![0x18, 0x24] };
        let game = "My Game+.exe".to_string();
        let cut = Cut { ways: true, places: Some(3) };
        let ways = Ways { name: "HP\nof you".into(), game, settings, cut, all, ..Default::default() };
        let text = ways.to_text();
        assert!(text.contains("\nway \"My Game+.exe\"+1A0 18 24\n"), "{text}");
        assert_eq!(Ways::parse(&text), Ok(Ways { name: "HP of you".into(), ..ways.clone() }));
        // What a later version adds, and how Windows ends lines.
        let more = text.replace("game ", "colour 5\ngame ").replace('\n', "\r\n");
        assert_eq!(Ways::parse(&more).unwrap().all, ways.all);
        let settings = |lines: &str| Ways::parse(&format!("scry pointers 1\n{lines}way \"a\"+1 1\n")).unwrap().settings;
        assert_eq!(settings(""), Settings::default(), "from before they were saved");
        assert_eq!(settings("start not-windows\n").starts, Starts::NotWindows);
        assert_eq!(settings("depth 99\nreach 10\nend x\n"), Settings::default(), "nothing that cannot be searched for");
        assert!(Ways::parse(&text.replace("pointers 1", "pointers 2")).unwrap_err().contains("newer"));
        for bad in ["", "<CheatTable>", "scry pointers 1\nway \"a\"+x 1\n", "scry pointers 1\nway \"a\"+1\n"] {
            assert!(Ways::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_value_is_compared_as_it_is_typed() {
        let is = |bytes: &[u8], text: &str, kind| holds(bytes, text, kind, Style::default());
        let float = ValueType::number(Number::Float);
        assert_eq!(is(&99.6f32.to_le_bytes(), "100", float), Ok(true));
        assert_eq!(is(&99.6f32.to_le_bytes(), "100.0", float), Ok(false));
        assert_eq!(is(&(-5i32).to_le_bytes(), " -5", ValueType::number(Number::Int)), Ok(true));
        assert!(is(&[0; 4], "many", ValueType::number(Number::Int)).is_err());
        let text = ValueType::Text { len: 5, wide: false, stop_at_zero: true };
        assert_eq!((is(b"Arlen", "Arlen", text), is(b"Arlen", "Arl", text)), (Ok(true), Ok(false)));
        assert_eq!(is(&[0b1010_0000], "5", ValueType::Bits { start: 5, len: 3 }), Ok(true));
    }
}

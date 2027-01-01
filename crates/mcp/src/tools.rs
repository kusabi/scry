//! What the AI can ask for. Each tool has the level it needs; what changes something is checked again, and only
//! done, by `Session::apply_for_ai`.

use crate::args::{self, Compare, StepKind, StopsAt, Uses};
use crate::show::{self, cut, hex, place};
use rmcp::handler::server::tool::schema_for_type;
use rmcp::model::{JsonObject, ToolAnnotations};
use schemars::JsonSchema;
use scry_core::Memory;
use scry_core::address::module_at;
use scry_core::code::Disassembler;
use scry_core::metadata::Place as FieldPlace;
use scry_core::pointer_path;
use scry_core::scan::{Kind, Need, Options, Test};
use scry_core::value::{Style, ValueType};
use scry_core::watch::{Access, Flow, Step};
use scry_session::{Action, AiLevel, EntryKind, FieldChange, Session};
use scry_table::{NodeId, Place};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::{Duration, Instant};

type Answer = Result<Value, String>;
type Run = Box<dyn Fn(&Desk, Value) -> Answer + Send + Sync>;

pub struct Tool {
    name: &'static str,
    /// For the user, who sees what the AI did.
    title: &'static str,
    needs: AiLevel,
    about: &'static str,
    schema: Arc<JsonObject>,
    run: Run,
}

/// One request at work.
struct Desk {
    session: Weak<Mutex<Session>>,
    needs: AiLevel,
    /// It tells what is open, so it need not be known yet.
    looks: bool,
}

/// How long a tool waits before it says that something still goes on.
const PATIENCE: Duration = Duration::from_secs(20);
/// Of a list.
const PAGE: usize = 100;

impl Desk {
    /// Every time anew: the user may have lowered the level, or opened something else, while a tool waited.
    fn with<R>(&self, work: impl FnOnce(&mut Session) -> Result<R, String>) -> Result<R, String> {
        let session = self.session.upgrade().ok_or("scry is closing")?;
        let mut s = session.lock().unwrap_or_else(|e| e.into_inner());
        s.ai_may(self.needs)?;
        s.ai_knows(self.looks)?;
        work(&mut s)
    }

    /// Looks until there is an answer. None when that takes too long. The session is free in between.
    fn wait<R>(&self, mut look: impl FnMut(&mut Session) -> Result<Option<R>, String>) -> Result<Option<R>, String> {
        let start = Instant::now();
        loop {
            if let Some(found) = self.with(&mut look)? {
                return Ok(Some(found));
            }
            if start.elapsed() > PATIENCE {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}

impl Tool {
    pub fn described(&self) -> rmcp::model::Tool {
        let about = format!("{} Needs the level \"{}\".", self.about, self.needs.name());
        let hints = ToolAnnotations::with_title(self.title)
            .read_only(self.needs == AiLevel::Look)
            .destructive(self.needs == AiLevel::Game)
            .open_world(false);
        rmcp::model::Tool::new(self.name, about, self.schema.clone()).with_title(self.title).with_annotations(hints)
    }
}

/// Does it if it may be done, and lists it for the user.
pub fn call(session: &Weak<Mutex<Session>>, name: &str, args: JsonObject) -> Answer {
    let tool = ALL.iter().find(|tool| tool.name == name).ok_or_else(|| format!("there is no tool '{name}'"))?;
    let desk = Desk { session: session.clone(), needs: tool.needs, looks: tool.name == "status" };
    let text = told(tool.title, &args);
    let done = (tool.run)(&desk, args.into());
    if let Some(session) = session.upgrade() {
        let mut s = session.lock().unwrap_or_else(|e| e.into_inner());
        if done.is_ok() && tool.needs > AiLevel::Look {
            s.say(format!("AI: {text}"), false);
        }
        s.ai_did(text, done.as_ref().err().cloned());
    }
    done
}

/// `Write memory: game.exe+10, 4 Bytes, 5`, on one line.
fn told(title: &str, args: &JsonObject) -> String {
    let each = args.values().filter(|v| !v.is_null()).map(|value| match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    });
    let all: String = each.collect::<Vec<_>>().join(", ").split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = all.chars().take(120).collect();
    let end = if short.len() < all.len() { "..." } else { "" };
    if all.is_empty() { title.into() } else { format!("{title}: {short}{end}") }
}

fn tool<A: DeserializeOwned + JsonSchema + 'static>(
    needs: AiLevel,
    (name, title): (&'static str, &'static str),
    about: &'static str,
    run: fn(&Desk, A) -> Answer,
) -> Tool {
    let run = move |desk: &Desk, args: Value| {
        // Also for a call that is wrong anyway: the AI is to hear of the level first.
        desk.with(|_| Ok(()))?;
        run(desk, serde_json::from_value(args).map_err(|e| e.to_string())?)
    };
    Tool { name, title, needs, about, schema: schema_for_type::<A>(), run: Box::new(run) }
}

#[rustfmt::skip]
pub static ALL: LazyLock<Vec<Tool>> = LazyLock::new(|| {
    use AiLevel::{Game, Look, Table};
    vec![
        tool(Look, ("status", "Look at what is open"), "What game and table are open, what you may do, what is on, and whether the game runs. Call it first, and again when told that something else is open.", status),
        tool(Look, ("list_modules", "List modules"), "The game's modules with their base and size.", list_modules),
        tool(Look, ("list_entries", "List entries"), "The entries of the table with their values now, 100 at a time.", list_entries),
        tool(Look, ("get_entry", "Read an entry"), "All of one entry, with its script.", get_entry),
        tool(Look, ("list_comments", "List functions and comments"), "What the table says about addresses: names of functions and notes.", list_comments),
        tool(Look, ("list_structures", "List types"), "The names of the table's types (structures).", list_structures),
        tool(Look, ("get_structure", "Read a type"), "The fields of one of the table's types.", get_structure),
        tool(Look, ("read_memory", "Read memory"), "Values in the game's memory.", read_memory),
        tool(Look, ("disassemble", "Read code"), "The game's code: address | bytes | instruction.", disassemble),
        tool(Look, ("find_references", "Find references"), "Code of the game that names this address: calls, jumps and fixed addresses.", find_references),
        tool(Look, ("scan_first", "Scan"), "Starts a new scan of the game's memory. The user sees it in Scry, which has one scan at a time.", scan_first),
        tool(Look, ("scan_next", "Scan again"), "Keeps the results that fit, compared with the scan before.", scan_next),
        tool(Look, ("scan_results", "Read scan results"), "The results of the scan, 100 at a time, or how far it is.", scan_results),
        tool(Look, ("scan_undo", "Undo a scan"), "Back to the results before the last scan.", scan_undo),
        tool(Look, ("watch_value", "Watch a value"), "Finds the code that uses a value while the game runs, until `stop_watch`. At most four at once, and it slows the game a little. Then have the user do in the game what changes it, and read `watch_results`.", watch_value),
        tool(Look, ("watch_results", "Read a watch"), "The code that a watch has found so far, with the registers of the last time.", watch_results),
        tool(Look, ("stop_watch", "Stop a watch"), "What it found stays. Stop each when you have what you need.", stop_watch),
        tool(Look, ("search_classes", "Search classes"), "Classes of a game made with Mono (Unity), by name.", search_classes),
        tool(Look, ("get_class", "Read a class"), "Fields and methods of such a class. `Class.staticField` and `Class:Method` work as addresses.", get_class),

        tool(Table, ("add_entry", "Add an entry"), "Adds a value to the table. One step to undo, as every change of the table.", add_entry),
        tool(Table, ("add_group", "Add a group"), "Adds a group that entries can go in.", add_group),
        tool(Table, ("add_script", "Add a script"), "Adds a script to the table, turned off.", add_script),
        tool(Table, ("edit_entry", "Edit an entry"), "Changes what is given, the rest stays.", edit_entry),
        tool(Table, ("move_entry", "Move an entry"), "Puts an entry inside another one, or at the end of the table.", move_entry),
        tool(Table, ("delete_entries", "Delete entries"), "Not those that are on.", delete_entries),
        tool(Table, ("set_comment", "Write a comment"), "Names a function or says something about an address, in the table.", set_comment),
        tool(Table, ("set_field", "Edit a type"), "Adds or changes a field of one of the table's types.", set_field),
        tool(Table, ("check_script", "Check a script"), "Looks for mistakes in a script without changing the game.", check_script),
        tool(Table, ("undo", "Undo"), "Takes back your last change of the table, not those of the user. Not what was done to the game.", undo),

        tool(Game, ("set_active", "Turn on or off"), "Turns a script on or off, or holds a value or lets go of it.", set_active),
        tool(Game, ("set_value", "Set a value"), "Writes the value of an entry once.", set_value),
        tool(Game, ("write_memory", "Write memory"), "Writes data. Not code: that takes a script, which can be turned off. Gives what was there.", write_memory),
        tool(Game, ("set_speed", "Set the game's speed"), "Makes the game run faster or slower.", set_speed),
        tool(Game, ("pause", "Pause the game"), "Stops the whole game until `resume`. The user cannot play meanwhile.", pause),
        tool(Game, ("resume", "Let the game run"), "Lets a stopped game go on.", resume),
        tool(Game, ("step", "Step"), "One step of the thread that stopped.", step),
        tool(Game, ("add_breakpoint", "Set a breakpoint"), "The game stops there each time, until `resume`. `status` says when. To only find code, `watch_value` does not stop it.", add_breakpoint),
        tool(Game, ("remove_breakpoint", "Remove a breakpoint"), "One that you made.", remove_breakpoint),
    ]
});

/// One the AI named, if there is such an entry.
fn known(s: &Session, id: args::Id) -> Result<NodeId, String> {
    let is_there = s.table.all_entries().contains(&id.0);
    is_there.then_some(id.0).ok_or_else(|| "there is no entry with this id: `list_entries` has them".into())
}

fn inside(s: &Session, id: Option<args::Id>) -> Result<Option<NodeId>, String> {
    id.map(|id| known(s, id)).transpose()
}

fn game(s: &Session) -> Result<Arc<scry_core::process::Process>, String> {
    s.game().cloned().ok_or_else(|| "scry is not attached to a game: ask the user to attach it".into())
}

fn at(s: &mut Session, address: &str) -> Result<u64, String> {
    game(s)?;
    s.eval(address)
}

// --- Look ---------------------------------------------------------------------

fn status(desk: &Desk, _: args::Nothing) -> Answer {
    desk.with(|s| {
        let game = s.game().map(|p| json!({ "name": p.name, "pid": p.pid, "bits": if p.is_64 { 64 } else { 32 } }));
        let on: Vec<NodeId> = s.table.all_entries().into_iter().filter(|e| s.is_active(*e)).collect();
        let on: Vec<Value> = on.into_iter().map(|e| show::entry(s, e, false)).collect();
        let breakpoints =
            s.breakpoints.all.iter().map(
                |b| json!({ "breakpoint": b.id, "address": place(s, b.watch.address), "on": b.watch.is_running() }),
            );
        let watches = s.watches.all.iter().map(|w| {
            json!({ "watch": w.id, "name": w.name, "address": place(s, w.watch.address), "on": w.watch.is_running() })
        });
        // What fails by itself, such as a cheat that is turned on in the background, is said there.
        let problems = s.messages.iter().rev().filter(|m| m.is_error).take(5).map(|m| m.text.clone());
        Ok(json!({
            "you_may": s.ai.level.name(),
            "game": game,
            "game_flow": show::flow(s),
            "speed": s.speed(),
            "table": s.table.path.as_ref().map(|p| p.display().to_string()),
            "table_has_unsaved_changes": s.table.is_changed(),
            "entries": s.table.all_entries().len(),
            "on": on,
            "breakpoints": breakpoints.collect::<Vec<_>>(),
            "watches": watches.collect::<Vec<_>>(),
            "classes_by_name": s.metadata.found.is_some(),
            "latest_problems": problems.collect::<Vec<_>>(),
        }))
    })
}

fn list_modules(desk: &Desk, _: args::Nothing) -> Answer {
    desk.with(|s| {
        game(s)?;
        let each = s
            .modules
            .iter()
            .map(|m| json!({ "name": m.name, "base": hex(m.base), "size": hex(m.size), "of_windows": m.is_system() }));
        Ok(each.collect())
    })
}

fn list_entries(desk: &Desk, a: args::Entries) -> Answer {
    desk.with(|s| {
        let within = inside(s, a.inside)?;
        let wanted = a.search.map(|text| text.to_lowercase());
        let doc = s.table.doc();
        let fits = |entry: &NodeId| {
            let has = |text: &str| {
                let texts = [s.table.description(*entry), s.table.value(*entry, text).unwrap_or_default()];
                wanted.as_ref().is_none_or(|wanted| texts.iter().any(|t| t.to_lowercase().contains(wanted)))
            };
            within.is_none_or(|within| within != *entry && doc.is_inside(*entry, within))
                && (has("Address") || has("AssemblerScript"))
        };
        let all: Vec<NodeId> = s.table.all_entries().into_iter().filter(fits).collect();
        let shown: Vec<Value> = all
            .iter()
            .skip(a.from)
            .take(PAGE)
            .map(|entry| {
                let mut out = show::entry(s, *entry, false);
                out["inside"] = json!(s.table.parent_entry(*entry));
                out
            })
            .collect();
        Ok(json!({ "found": all.len(), "from": a.from, "entries": shown }))
    })
}

fn get_entry(desk: &Desk, a: args::Entry) -> Answer {
    desk.with(|s| known(s, a.id).map(|entry| show::entry(s, entry, true)))
}

fn list_comments(desk: &Desk, a: args::Search) -> Answer {
    desk.with(|s| {
        let wanted = a.search.unwrap_or_default().to_lowercase();
        let mut all: Vec<_> = s.comments().into_iter().collect();
        all.retain(|(_, c)| format!("{}\n{}", c.header, c.comment).to_lowercase().contains(&wanted));
        all.sort_by_key(|(at, _)| *at);
        let shown = all.iter().take(2 * PAGE).map(|(at, c)| {
            json!({ "address": place(s, *at), "header": cut(c.header.clone()), "comment": cut(c.comment.clone()) })
        });
        Ok(json!({ "found": all.len(), "comments": shown.collect::<Vec<_>>() }))
    })
}

fn list_structures(desk: &Desk, a: args::Search) -> Answer {
    let wanted = a.search.unwrap_or_default().to_lowercase();
    desk.with(|s| {
        let all = s.table.structures().into_iter().map(|(_, name)| name);
        Ok(all.filter(|name| name.to_lowercase().contains(&wanted)).collect())
    })
}

fn get_structure(desk: &Desk, a: args::Named) -> Answer {
    desk.with(|s| {
        let node = s.find_structure(&a.name).ok_or("there is no type with this name")?;
        let each = s.table.fields(node).into_iter().map(|f| {
            json!({
                "offset": f.offset, "name": f.description, "type": f.var_type, "size": f.size, "points_to": f.child,
            })
        });
        Ok(each.collect())
    })
}

fn read_memory(desk: &Desk, a: args::ReadMemory) -> Answer {
    desk.with(|s| {
        let kind = show::value_type(s, &a.kind, a.length.unwrap_or(64).clamp(1, 4096))?;
        let from = at(s, &a.address)?;
        let each = (0..a.count.unwrap_or(1).clamp(1, 256) as u64).map(|i| {
            let at = from.wrapping_add(i * kind.size() as u64);
            json!({ "address": place(s, at), "value": show::read(s, at, kind) })
        });
        Ok(each.collect())
    })
}

fn disassemble(desk: &Desk, a: args::Disassemble) -> Answer {
    desk.with(|s| {
        let (game, at) = (game(s)?, at(s, &a.address)?);
        let before = a.before.min(100);
        let mut code = Disassembler::new(game.is_64, s.modules.clone());
        let from = if before > 0 { code.back(&*game, at, before) } else { at };
        let lines = code.lines(&*game, from, before + a.lines.unwrap_or(30).clamp(1, 200));
        if lines.is_empty() {
            return Err(format!("there is nothing at {at:X}"));
        }
        let comments = s.comments();
        let each = lines.iter().map(|line| {
            let text = show::line(s, line);
            match comments.get(&line.address) {
                Some(c) => format!("{text} ; {}", [&*c.header, &*c.comment].join(" ").trim()),
                None => text,
            }
        });
        Ok(each.collect())
    })
}

fn find_references(desk: &Desk, a: args::Address) -> Answer {
    let target = desk.with(|s| {
        let target = at(s, &a.address)?;
        s.apply_for_ai(Action::FindReferences(target))?;
        Ok(target)
    })?;
    let found = desk.wait(|s| {
        if s.references.target != target {
            return Err("the user looks for references to something else now: try again later".into());
        }
        Ok((!s.references.is_running()).then(|| s.references.found.clone()))
    })?;
    let found = found.ok_or("still searching: ask again in a while")?;
    desk.with(|s| {
        let game = game(s)?;
        let mut code = Disassembler::new(game.is_64, s.modules.clone());
        let lines = found.iter().take(PAGE).flat_map(|at| code.lines(&*game, *at, 1)).collect::<Vec<_>>();
        let lines: Vec<String> = lines.iter().map(|line| show::line(s, line)).collect();
        Ok(json!({ "found": found.len(), "lines": lines }))
    })
}

fn test(compare: Compare, value: Option<String>, value2: Option<String>) -> Result<Test, String> {
    let value = || value.clone().ok_or("this comparison needs a `value`");
    Ok(match compare {
        Compare::Exact => Test::Exact(value()?),
        Compare::Bigger => Test::Bigger(value()?),
        Compare::Smaller => Test::Smaller(value()?),
        Compare::Between => Test::Between(value()?, value2.ok_or("this comparison needs a `value2`")?),
        Compare::Unknown => Test::Unknown,
        Compare::Changed => Test::Changed,
        Compare::Unchanged => Test::Unchanged,
        Compare::Increased => Test::Increased,
        Compare::Decreased => Test::Decreased,
        Compare::IncreasedBy => Test::IncreasedBy(value()?),
        Compare::DecreasedBy => Test::DecreasedBy(value()?),
    })
}

fn scan_first(desk: &Desk, a: args::ScanFirst) -> Answer {
    desk.with(|s| {
        let (kind, align) = match show::value_type(s, &a.kind, 1)? {
            ValueType::Number { kind, big_endian } => (Kind::Number { kind, big_endian }, kind.size().min(4)),
            ValueType::Text { wide, .. } => (Kind::Text { wide, match_case: false }, 1),
            ValueType::Bytes { .. } => (Kind::Bytes, 1),
            _ => return Err("scan for a pointer as a number".into()),
        };
        let test = test(a.compare, a.value, a.value2)?;
        if test.needs_previous() {
            return Err("this compares with an earlier scan: use it in `scan_next`".into());
        }
        let writable = if a.read_only_too { Need::Either } else { Need::Yes };
        let mut options = Options { kind, align, writable, ..Options::default() };
        if let Some(name) = &a.module {
            let module = s.modules.iter().find(|m| m.name.eq_ignore_ascii_case(name));
            let module = module.ok_or_else(|| format!("the game has no module {name}"))?;
            (options.start, options.end) = (module.base, module.base + module.size);
        }
        s.apply_for_ai(Action::FirstScan(options, test))
    })?;
    scanned(desk)
}

fn scan_next(desk: &Desk, a: args::ScanNext) -> Answer {
    let test = test(a.compare, a.value, a.value2)?;
    desk.with(|s| s.apply_for_ai(Action::NextScan(test)))?;
    scanned(desk)
}

/// The first results, once there are any.
fn scanned(desk: &Desk) -> Answer {
    let problems = |s: &Session| s.messages.iter().rfind(|m| m.is_error && m.text.starts_with("Scan: ")).map(|m| m.at);
    let start = Instant::now();
    let done = desk.wait(|s| match problems(s).filter(|at| *at >= start) {
        _ if s.scan.progress().is_some() => Ok(None),
        Some(_) => Err("the scan failed: `status` has the reason under latest_problems".into()),
        None => results(s, 0).map(Some),
    })?;
    Ok(done.unwrap_or_else(|| json!({ "still_running": true, "then": "ask `scan_results`" })))
}

fn results(s: &Session, from: usize) -> Answer {
    if let Some(done) = s.scan.progress() {
        return Ok(json!({ "still_running": true, "percent": (done * 100.0).round() }));
    }
    let results = s.scan.results.clone().ok_or("there are no scan results")?;
    let size = results.value_size();
    let kind = match results.options.kind {
        Kind::Number { kind, big_endian } => ValueType::Number { kind, big_endian },
        Kind::Text { wide, .. } => {
            ValueType::Text { len: if wide { size / 2 } else { size }, wide, stop_at_zero: true }
        }
        Kind::Bytes => ValueType::Bytes { len: size },
    };
    let shown = results.get(from.min(results.len()), PAGE.min(results.len().saturating_sub(from)));
    let shown = shown.into_iter().map(|(at, then)| {
        json!({ "address": place(s, at), "then": kind.format(&then, Style::default()), "now": show::read(s, at, kind) })
    });
    Ok(json!({ "found": results.len(), "from": from, "results": shown.collect::<Vec<_>>() }))
}

fn scan_results(desk: &Desk, a: args::Page) -> Answer {
    desk.with(|s| results(s, a.from))
}

fn scan_undo(desk: &Desk, _: args::Nothing) -> Answer {
    desk.with(|s| {
        if !s.scan.can_undo() {
            return Err("there is no scan to undo".into());
        }
        s.apply_for_ai(Action::UndoScan)?;
        results(s, 0)
    })
}

fn sized(size: usize) -> Result<usize, String> {
    if matches!(size, 1 | 2 | 4 | 8) { Ok(size) } else { Err("a size is 1, 2, 4 or 8 bytes".into()) }
}

fn watch_value(desk: &Desk, a: args::WatchValue) -> Answer {
    desk.with(|s| {
        let (address, size) = (at(s, &a.address)?, sized(a.size)?);
        let access = match a.finds {
            Uses::Writes => Access::Writes,
            Uses::ReadsOrWrites => Access::Any,
        };
        let watch = s.ai_watch(address, size, access, a.name)?;
        Ok(json!({ "watch": watch }))
    })
}

fn watch_results(desk: &Desk, a: args::WatchId) -> Answer {
    desk.with(|s| {
        let game = game(s)?;
        let watching = s.watches.find(a.watch).ok_or("there is no watch with this number")?;
        let (name, hits, is_on) = (watching.name.clone(), watching.watch.hits(), watching.watch.is_running());
        let mut code = Disassembler::new(game.is_64, s.modules.clone());
        let each = hits.iter().take(PAGE).map(|hit| {
            let lines = code.lines(&*game, hit.address, 1);
            json!({
                "line": lines.first().map(|line| show::line(s, line)),
                "reads": hit.does.reads, "writes": hit.does.writes, "times": hit.count,
                "last": show::moment(s, hit.address, &hit.last),
            })
        });
        Ok(json!({ "name": name, "on": is_on, "found": hits.len(), "code": each.collect::<Vec<_>>() }))
    })
}

fn stop_watch(desk: &Desk, a: args::WatchId) -> Answer {
    desk.with(|s| s.apply_for_ai(Action::StopWatch(a.watch)).map(|()| json!("stopped")))
}

fn names(s: &Session) -> Result<Arc<scry_core::metadata::Metadata>, String> {
    let none =
        || s.metadata.error.clone().unwrap_or_else(|| "this game has no names of classes that can be read".into());
    s.metadata.found.clone().ok_or_else(none)
}

fn search_classes(desk: &Desk, a: args::Named) -> Answer {
    desk.with(|s| {
        let all = names(s)?;
        let found = all.search(&a.name, false);
        let shown = found.iter().take(PAGE).map(|(class, _)| {
            let class = &all.classes[*class];
            json!({ "name": class.full_name(), "kind": class.kind.name(), "file": all.assemblies[class.assembly] })
        });
        Ok(json!({ "found": found.len(), "classes": shown.collect::<Vec<_>>() }))
    })
}

fn get_class(desk: &Desk, a: args::Named) -> Answer {
    desk.with(|s| {
        let (game, all) = (game(s)?, names(s)?);
        let index = all.classes.iter().position(|c| c.full_name() == a.name || c.name == a.name);
        let index = index.ok_or("there is no class with this name: `search_classes` finds them")?;
        let levels = all.look(&*game, index);
        let fields = levels.iter().flat_map(|level| level.fields.iter().map(move |member| (level, member)));
        let fields = fields.map(|(level, member)| {
            let place = match member.place {
                FieldPlace::Offset(at) => json!({ "offset": format!("{at:X}") }),
                FieldPlace::Address(at) => json!({ "static_at": hex(at) }),
                FieldPlace::Constant => json!({ "constant": member.field.value }),
                FieldPlace::PerThread => json!("one for each thread"),
                FieldPlace::Unknown => json!("not known yet: the game has not used it"),
            };
            json!({ "name": member.field.name, "type": member.kind.text, "place": place, "of": level.class.full_name() })
        });
        let class = &all.classes[index];
        let methods = class.methods.iter().map(|m| {
            let args = m.args.iter().map(|(kind, name)| format!("{} {name}", kind.text)).collect::<Vec<_>>().join(", ");
            format!("{} {}({args})", m.returns.text, m.name)
        });
        Ok(json!({
            "name": class.full_name(),
            "made_from": all.parents(index).into_iter().map(|(name, _)| name).collect::<Vec<_>>(),
            "fields": fields.collect::<Vec<_>>(),
            "methods": methods.collect::<Vec<_>>(),
        }))
    })
}

// --- Edit the table -----------------------------------------------------------

/// One that the entry editor offers too.
fn entry_type(s: &Session, name: &str) -> Result<String, String> {
    let kinds = ["Byte", "2 Bytes", "4 Bytes", "8 Bytes", "Float", "Double", "String", "Array of byte"];
    if let Some(kind) = kinds.into_iter().find(|kind| kind.eq_ignore_ascii_case(name.trim())) {
        return Ok(kind.into());
    }
    match show::value_type(s, name, 1)? {
        ValueType::Number { .. } => Ok(name.trim().into()),
        _ => {
            Err("an entry is a number, String or Array of byte. For a pointer use 8 Bytes, or 4 in a 32-bit game"
                .into())
        }
    }
}

fn add_entry(desk: &Desk, a: args::NewEntry) -> Answer {
    desk.with(|s| {
        let (kind, inside) = (entry_type(s, &a.kind)?, inside(s, a.inside)?);
        let (address, offsets) = pointer_path::split(&a.address);
        let add = |place| Action::AddAddress { address, description: a.name, var_type: kind, place };
        let entry = s.ai_add(add, inside, |change| {
            change.offsets = offsets;
            change.length = a.length.unwrap_or(change.length).min(1 << 16);
        })?;
        Ok(show::entry(s, entry, true))
    })
}

fn add_group(desk: &Desk, a: args::NewGroup) -> Answer {
    desk.with(|s| {
        let inside = inside(s, a.inside)?;
        let entry = s.ai_add(|place| Action::AddGroup { description: a.name, place }, inside, |_| {})?;
        Ok(show::entry(s, entry, true))
    })
}

fn add_script(desk: &Desk, a: args::NewScript) -> Answer {
    desk.with(|s| {
        let inside = inside(s, a.inside)?;
        let add = |place| Action::AddWrittenScript { description: a.name, text: a.script, place };
        let entry = s.ai_add(add, inside, |_| {})?;
        Ok(json!({ "id": entry }))
    })
}

fn edit_entry(desk: &Desk, a: args::EditEntry) -> Answer {
    desk.with(|s| {
        let entry = known(s, a.id)?;
        let kind = s.kind(entry);
        if a.script.is_some() && kind != EntryKind::Script {
            return Err("this is not a script".into());
        }
        let is_place = a.address.is_some() || a.kind.is_some() || a.length.is_some() || a.hex.is_some();
        if is_place && matches!(kind, EntryKind::Script | EntryKind::Group) {
            return Err("a script or group has no address or type".into());
        }
        let mut change = s.entry_change(entry);
        if let Some(address) = &a.address {
            (change.address, change.offsets) = pointer_path::split(address);
        }
        if let Some(kind) = &a.kind {
            change.var_type = entry_type(s, kind)?;
        }
        change.length = a.length.unwrap_or(change.length).min(1 << 16);
        change.description = a.name.unwrap_or(change.description);
        change.script = a.script.unwrap_or(change.script);
        change.hex = a.hex.unwrap_or(change.hex);
        let is_on = s.is_active(entry);
        s.apply_for_ai(Action::EditEntry { entry, change: Box::new(change) })?;
        let mut out = show::entry(s, entry, false);
        if is_on && kind == EntryKind::Script {
            out["note"] = "it is on with its old text: turn it off and on for the new one".into();
        }
        Ok(out)
    })
}

fn move_entry(desk: &Desk, a: args::MoveEntry) -> Answer {
    desk.with(|s| {
        let (entry, inside) = (known(s, a.id)?, inside(s, a.inside)?);
        if inside.is_some_and(|inside| s.table.doc().is_inside(inside, entry)) {
            return Err("an entry cannot go inside itself".into());
        }
        s.apply_for_ai(Action::MoveEntry { entry, place: Place::Inside(inside) })?;
        Ok(json!("moved"))
    })
}

fn delete_entries(desk: &Desk, a: args::Ids) -> Answer {
    desk.with(|s| {
        let entries = a.ids.into_iter().map(|id| known(s, id)).collect::<Result<Vec<_>, _>>()?;
        // One inside another of them goes with it.
        let doc = s.table.doc();
        let is_top = |e: &NodeId| !entries.iter().any(|other| other != e && doc.is_inside(*e, *other));
        let mut top: Vec<NodeId> = entries.iter().copied().filter(is_top).collect();
        top.sort();
        top.dedup();
        if top.is_empty() {
            return Err("no entries were named".into());
        }
        s.apply_for_ai(Action::RemoveEntries(top)).map(|()| json!("deleted: `undo` brings them back"))
    })
}

fn set_comment(desk: &Desk, a: args::SetComment) -> Answer {
    desk.with(|s| {
        let address = at(s, &a.address)?;
        let old = s.comments().remove(&address).unwrap_or_default();
        let (comment, header) = (a.comment.unwrap_or(old.comment), a.header.unwrap_or(old.header));
        s.apply_for_ai(Action::SetComment { address, comment, header })?;
        let is_fixed = module_at(address, &s.modules).is_some();
        let note = "this address is in no module, so it is another one the next time the game runs";
        Ok(json!({ "address": place(s, address), "note": (!is_fixed).then_some(note) }))
    })
}

fn set_field(desk: &Desk, a: args::SetField) -> Answer {
    desk.with(|s| {
        if a.structure.trim().is_empty() {
            return Err("a type needs a name".into());
        }
        let len = a.size.unwrap_or(16).clamp(1, 1 << 16);
        let kind = show::value_type(s, &a.kind, len as usize)?;
        let size = match kind {
            ValueType::Text { .. } | ValueType::Bytes { .. } => len,
            kind => kind.size() as u32,
        };
        let field = s
            .find_structure(&a.structure)
            .and_then(|node| s.table.fields(node).into_iter().find(|f| f.offset == a.offset).map(|f| f.node));
        let (var_type, points_to) = (a.kind.trim().to_string(), a.points_to);
        let change = FieldChange { offset: a.offset, var_type, size, description: a.name, points_to };
        s.apply_for_ai(Action::EditField { structure: a.structure, field, change })?;
        Ok(json!("done"))
    })
}

fn check_script(desk: &Desk, a: args::CheckScript) -> Answer {
    let text = a.script.clone();
    desk.with(|s| {
        game(s)?;
        s.apply_for_ai(Action::CheckScript { text, entry: None })
    })?;
    let result = desk.wait(|s| match &s.check {
        Some(check) if check.text == a.script => Ok(check.result.clone()),
        _ => Err("the user checks another script now: try again later".into()),
    })?;
    match result {
        Some(Ok(text)) => Ok(json!({ "ok": true, "text": text })),
        Some(Err(e)) => Ok(json!({ "ok": false, "line": e.line, "text": e.text })),
        None => Err("it still searches the game: try again in a while".into()),
    }
}

fn undo(desk: &Desk, _: args::Nothing) -> Answer {
    desk.with(|s| s.apply_for_ai(Action::Undo).map(|()| json!("undone")))
}

// --- Change the game ----------------------------------------------------------

fn set_active(desk: &Desk, a: args::SetActive) -> Answer {
    let entry = desk.with(|s| {
        let entry = known(s, a.id)?;
        game(s)?;
        if s.is_active(entry) != a.on {
            s.apply_for_ai(Action::Freeze { entry, on: a.on })?;
        }
        Ok(entry)
    })?;
    // A script may have to search the game first.
    let done = desk.wait(|s| match s.turning(entry) {
        Some(_) => Ok(None),
        None if s.is_active(entry) == a.on => Ok(Some(())),
        None => Err(s.turn_error.clone().unwrap_or_else(|| "it was cancelled".into())),
    })?;
    Ok(match done {
        Some(()) => json!({ "on": a.on }),
        None => json!({ "still_at_it": true, "then": "ask `status`" }),
    })
}

fn set_value(desk: &Desk, a: args::SetValue) -> Answer {
    desk.with(|s| {
        let entry = known(s, a.id)?;
        let before = s.read_value(entry);
        s.apply_for_ai(Action::SetValue { entry, text: a.value })?;
        Ok(json!({ "before": before, "now": s.read_value(entry) }))
    })
}

fn write_memory(desk: &Desk, a: args::WriteMemory) -> Answer {
    desk.with(|s| {
        let address = at(s, &a.address)?;
        let len = match a.kind.trim().to_lowercase().as_str() {
            "string" => a.value.len(),
            "unicode string" => a.value.encode_utf16().count(),
            _ => a.value.split_whitespace().count(),
        };
        let kind = show::value_type(s, &a.kind, len)?;
        let old = game(s)?.read_vec(address, kind.size()).ok_or_else(|| format!("cannot read {address:X}"))?;
        let bytes = kind.parse(&a.value, Style::default(), &old)?;
        s.apply_for_ai(Action::WriteMemory { address, bytes })?;
        Ok(json!({ "before": kind.format(&old, Style::default()), "now": show::read(s, address, kind) }))
    })
}

fn set_speed(desk: &Desk, a: args::SetSpeed) -> Answer {
    desk.with(|s| s.apply_for_ai(Action::SetSpeed(a.speed)).map(|()| json!({ "speed": s.speed() })))
}

/// Where the game is once it stopped.
fn stopped(desk: &Desk, before: Option<u64>) -> Answer {
    let done = desk.wait(|s| match s.flow() {
        Flow::Stopped(stop) if Some(stop.id) != before => Ok(Some(show::flow(s))),
        Flow::Runs if before.is_some() => Ok(Some(show::flow(s))),
        _ => Ok(None),
    })?;
    done.ok_or_else(|| "the game has not stopped yet: `status` says when it does".into())
}

fn pause(desk: &Desk, _: args::Nothing) -> Answer {
    desk.with(|s| match s.flow() {
        Flow::Stopped(_) => Ok(()),
        _ => s.apply_for_ai(Action::Pause),
    })?;
    stopped(desk, None)
}

fn resume(desk: &Desk, _: args::Nothing) -> Answer {
    desk.with(|s| s.apply_for_ai(Action::Continue).map(|()| json!("the game goes on")))
}

fn step(desk: &Desk, a: args::Step) -> Answer {
    let kind = match a.kind {
        StepKind::Into => Step::Into,
        StepKind::Over => Step::Over,
        StepKind::Out => Step::Out,
    };
    let before = desk.with(|s| {
        let Flow::Stopped(stop) = s.flow() else { return Err("the game is not stopped".into()) };
        s.apply_for_ai(Action::Step(kind)).map(|()| stop.id)
    })?;
    stopped(desk, Some(before))
}

fn add_breakpoint(desk: &Desk, a: args::AddBreakpoint) -> Answer {
    desk.with(|s| {
        let address = at(s, &a.address)?;
        let (access, size) = match a.at {
            StopsAt::Code => (Access::Code, 1),
            StopsAt::Writes => (Access::Writes, sized(a.size.unwrap_or(4))?),
            StopsAt::ReadsOrWrites => (Access::Any, sized(a.size.unwrap_or(4))?),
        };
        s.apply_for_ai(Action::AddBreakpoint { address, size, access, condition: String::new() })?;
        let is_it = |b: &&scry_session::Breakpoint| b.watch.address == address && b.watch.access == access;
        Ok(json!({ "breakpoint": s.breakpoints.all.iter().find(is_it).map(|b| b.id) }))
    })
}

fn remove_breakpoint(desk: &Desk, a: args::BreakpointId) -> Answer {
    desk.with(|s| s.apply_for_ai(Action::RemoveBreakpoint(a.breakpoint)).map(|()| json!("removed")))
}

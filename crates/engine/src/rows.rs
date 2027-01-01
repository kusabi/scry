//! How things are, as clients see it.

use crate::code::{line_at, patch_row};
use crate::{Engine, convert, process};
use scry_core::Memory;
use scry_core::address::module_at;
use scry_core::keys;
use scry_core::watch::{Access as CoreAccess, Flow, Kind, MOST_PLACES, SLOTS, Why, hides_threads};
use scry_protocol::{
    Access, Address, BreakKind, BreakpointRow, Collected, DebuggerState, EntryRow, GroupRow, GroupState, MessageRow,
    PausedRow, ProcessState, Rows, Status, TouchRow, WatchRow,
};
use scry_session::{Action, EntryKind, Session, Watching};
use scry_table::{NodeId, Table};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How many messages go with each status.
const LATEST: usize = 20;

/// `module+offset`, if the address is in a module.
pub fn location(session: &Session, address: u64) -> Option<String> {
    module_at(address, &session.modules).map(|m| format!("{}+{:X}", m.name, address - m.base))
}

/// The same, or the address alone.
pub fn module_offset(session: &Session, address: u64) -> String {
    location(session, address).unwrap_or_else(|| format!("{address:X}"))
}

pub fn messages(session: &Session, most: usize) -> Vec<MessageRow> {
    let skip = session.messages.len().saturating_sub(most);
    let row = |m: &scry_session::Message| MessageRow {
        id: m.id,
        text: crate::sentence(m.text.clone()),
        error: m.is_error,
        asked: m.is_asked,
        // In steps, or every status would differ from the one before.
        age: m.at.elapsed().as_secs() / 10 * 10,
    };
    session.messages.iter().skip(skip).map(row).collect()
}

pub fn color_text(color: Option<[u8; 3]>) -> Option<String> {
    color.map(|[r, g, b]| format!("{r:02X}{g:02X}{b:02X}"))
}

/// An address of a table without the quotes around a module's name.
pub fn without_quotes(text: &str) -> String {
    text.trim().replace('"', "")
}

/// Signs for the offsets, as `split_path` reads them.
pub fn whole_path(base: &str, offsets: &[String]) -> String {
    offsets.iter().fold(base.to_string(), |path, offset| match offset.trim() {
        "" | "0" => format!("[{path}]"),
        negative if negative.starts_with('-') => format!("[{path}]{negative}"),
        offset => format!("[{path}]+{offset}"),
    })
}

struct Walk<'a> {
    session: &'a mut Session,
    sources: HashMap<String, NodeId>,
    order: Vec<u64>,
    entries: Vec<EntryRow>,
    groups: Vec<GroupRow>,
}

impl Walk<'_> {
    /// How many entries are in here, and whether one of them is on.
    fn inside(&mut self, parent: Option<NodeId>, depth: usize) -> (usize, bool) {
        let (mut count, mut active) = (0, false);
        for entry in self.session.table.entries(parent) {
            let id = u64::from(entry.number());
            self.order.push(id);
            let parent = parent.map(|p| u64::from(p.number()));
            let kind = self.session.kind(entry);
            active |= self.session.is_active(entry);
            if let EntryKind::Value(..) = kind {
                let row = self.entry(entry, kind, parent, depth);
                let at = self.entries.len();
                self.entries.push(row);
                let inner = self.inside(Some(entry), depth + 1);
                self.entries[at].count = inner.0;
                (count, active) = (count + 1 + inner.0, active | inner.1);
            } else {
                let at = self.groups.len();
                let row = self.group(entry, kind, parent, depth);
                self.groups.push(row);
                let inner = self.inside(Some(entry), depth + 1);
                let group = &mut self.groups[at];
                group.count = inner.0;
                if inner.1 && group.toggles_entries && group.state == GroupState::Off && !group.script {
                    group.state = GroupState::Some;
                }
                (count, active) = (count + inner.0, active | inner.1);
            }
        }
        (count, active)
    }

    fn hotkeys(&self, entry: NodeId) -> Vec<String> {
        self.session.table.hotkeys(entry).iter().map(|h| keys::names(&h.keys)).collect()
    }

    fn entry(&mut self, entry: NodeId, kind: EntryKind, parent: Option<u64>, depth: usize) -> EntryRow {
        let EntryKind::Value(kind, style) = kind else { unreachable!("only values are entries") };
        let session = &mut *self.session;
        let format = convert::format_of(kind, style, session.table.flag(entry, "ShowAsBinary"));
        let address = session.table.value(entry, "Address").unwrap_or_default();
        let mut offsets = session.table.offsets(entry);
        offsets.reverse();
        let steps = match session.process {
            Some(_) => session.steps(Some(entry), &address, &offsets).unwrap_or_default(),
            None => Vec::new(),
        };
        let end = steps.get(offsets.len()).copied();
        let bytes = end.and_then(|at| session.process.as_ref()?.read_vec(at, kind.size()));
        let value = bytes.map(|b| convert::show(&b, kind, format));
        let base = without_quotes(&address);
        let choices = session.table.drop_down(entry, &self.sources);
        let label = choices.as_ref().zip(value.as_ref()).and_then(|(all, value)| {
            let found = all.choices.iter().find(|c| c.value.eq_ignore_ascii_case(value))?;
            Some(found.label.clone())
        });
        EntryRow {
            id: u64::from(entry.number()),
            parent,
            depth,
            description: session.table.description(entry),
            place: whole_path(&base, &offsets),
            base,
            offsets,
            steps: steps.into_iter().map(Address).collect(),
            address: end.map(Address),
            kind: format.kind,
            notation: format.notation,
            style: format.style,
            length: kind.size(),
            value,
            frozen: session.is_active(entry),
            count: 0,
            hide_when_off: session.table.option(entry, "moHideChildren"),
            color: color_text(session.table.color(entry)),
            label,
            choices: choices.is_some(),
            hotkeys: self.hotkeys(entry),
        }
    }

    fn group(&self, entry: NodeId, kind: EntryKind, parent: Option<u64>, depth: usize) -> GroupRow {
        let session = &*self.session;
        let option = |name| session.table.option(entry, name);
        GroupRow {
            id: u64::from(entry.number()),
            parent,
            depth,
            description: session.table.description(entry),
            hide_when_off: option("moHideChildren"),
            toggles_entries: option("moActivateChildrenAsWell") || option("moDeactivateChildrenAsWell"),
            passes_values: option("moRecursiveSetValue"),
            state: if session.is_active(entry) { GroupState::On } else { GroupState::Off },
            count: 0,
            script: kind == EntryKind::Script,
            turning: session.turning(entry),
            timer: session.timer(entry).map(|each| each.as_millis() as u32),
            color: color_text(session.table.color(entry)),
            hotkeys: self.hotkeys(entry),
            note: match kind {
                EntryKind::Unknown(name) => Some(name),
                _ => None,
            },
        }
    }
}

fn paused(session: &Session, flow: &Flow) -> Option<PausedRow> {
    let Flow::Stopped(stop) = flow else { return None };
    let at = stop.moment.ip;
    let all = &session.breakpoints.all;
    let breakpoint = match stop.why {
        Why::Breakpoint => session.breakpoints.at_code(at),
        // It says which instruction, and not which value.
        Why::Used(by) => {
            let process = session.process.as_ref()?;
            let places = by.map(|by| scry_core::moment::touched(&**process, by, process.is_64, &stop.moment));
            let data: Vec<_> = all.iter().filter(|b| !b.watch.access.is_code() && b.watch.is_running()).collect();
            let has = |b: &&&scry_session::Breakpoint| {
                let range = b.watch.address..b.watch.address + b.watch.size() as u64;
                places.iter().flatten().any(|(place, _)| range.contains(place))
            };
            data.iter().find(has).or(data.first()).copied()
        }
        _ => None,
    };
    Some(PausedRow {
        thread: stop.moment.thread,
        address: Address(at),
        location: location(session, at),
        breakpoint: breakpoint.map(|b| b.id),
    })
}

fn watch_row(session: &Session, watching: &Watching) -> WatchRow {
    let watch = &watching.watch;
    let hits = watch.hits();
    let collects = watch.access == CoreAccess::Code;
    let touch = |hit: &scry_core::watch::Hit| TouchRow {
        instruction: line_at(session, hit.address),
        next: Address(hit.address),
        next_location: location(session, hit.address),
        count: hit.count,
    };
    WatchRow {
        id: watching.id,
        address: Address(watch.address),
        location: location(session, watch.address),
        size: watch.size() as u64,
        access: match watch.access {
            CoreAccess::Writes => Access::Write,
            CoreAccess::Reads => Access::Read,
            CoreAccess::Any | CoreAccess::Code => Access::ReadOrWrite,
            CoreAccess::Callers => Access::Callers,
        },
        active: watch.is_running(),
        limited: watch.was_too_much(),
        collected: collects.then_some(Collected {
            count: hits.len(),
            most: MOST_PLACES,
            full: hits.len() >= MOST_PLACES,
        }),
        // Of a collection the instruction itself is the one row.
        found: if collects {
            let count = hits.iter().map(|h| h.count).sum();
            line_at(session, watch.address)
                .map(|line| TouchRow {
                    next: line.address,
                    next_location: line.location.clone(),
                    instruction: Some(line),
                    count,
                })
                .into_iter()
                .collect()
        } else {
            hits.iter().map(touch).collect()
        },
    }
}

pub fn table_rows(session: &mut Session) -> (Vec<u64>, Vec<EntryRow>, Vec<GroupRow>) {
    let sources = session.table.drop_down_sources();
    let mut walk = Walk { session, sources, order: Vec::new(), entries: Vec::new(), groups: Vec::new() };
    walk.inside(None, 0);
    (walk.order, walk.entries, walk.groups)
}

impl Engine {
    pub(crate) fn status(&self, rows: Option<Rows>) -> Status {
        let mut own = self.own();
        let mut session = self.session();
        let session = &mut *session;
        // A client that looks gets what is finished now, not what was at the last tick.
        session.poll();
        let flow = session.flow();
        let hides = session.process.as_ref().is_some_and(|process| match own.hidden {
            Some((of, at, hides)) if of == process.pid && at.elapsed() < Duration::from_secs(5) => hides,
            _ => {
                let hides = hides_threads(process);
                own.hidden = Some((process.pid, Instant::now(), hides));
                hides
            }
        });
        let scan = own.scans.state(session);
        let (order, entries, groups) = table_rows(session);
        // Without what a step uses for a moment.
        let is_ours = |w: &std::sync::Arc<scry_core::watch::Watch>| {
            let watches = session.watches.all.iter().map(|own| &own.watch);
            watches
                .chain(session.breakpoints.all.iter().map(|own| &own.watch))
                .any(|own| std::sync::Arc::ptr_eq(own, w))
        };
        let placed = session.watches.placed().iter().flatten().filter(|w| is_ours(w)).count();
        let is_watched = session.watches.running() + session.breakpoints.running() > 0;
        let breakpoint = |b: &scry_session::Breakpoint| BreakpointRow {
            id: b.id,
            address: Address(b.watch.address),
            location: location(session, b.watch.address),
            size: b.watch.size() as u64,
            kind: match b.watch.access {
                CoreAccess::Writes => BreakKind::Written,
                CoreAccess::Code | CoreAccess::Callers => BreakKind::Code,
                _ => BreakKind::Accessed,
            },
            enabled: b.watch.is_running(),
            hits: b.watch.count(),
            condition: b.watch.condition().map(|c| c.text.clone()),
            software: b.watch.kind() == Kind::Software,
        };
        Status {
            process: session.process.as_ref().map(|p| ProcessState {
                pid: p.pid,
                name: p.name.clone(),
                running: p.is_alive(),
            }),
            debugger: match flow {
                Flow::Stopped(_) => Some(DebuggerState::Paused),
                Flow::Steps => Some(DebuggerState::Stepping),
                Flow::Runs => is_watched.then_some(DebuggerState::Attached),
            },
            rows: rows.map(|rows| own.scans.rows(session, rows)).unwrap_or_default(),
            progress: session.scan.progress().map(f64::from),
            scan_error: session.scan.error.clone(),
            scan,
            table: own.files.state(session),
            order,
            entries,
            groups,
            watches: session.watches.all.iter().map(|w| watch_row(session, w)).collect(),
            undoable: session.writes().len(),
            patches: session.writes().iter().filter(|w| w.in_code).map(|w| patch_row(session, w)).collect(),
            scripts_on: session.would_lose(&Action::Detach).into_iter().map(|(_, name)| name).collect(),
            breakpoints: session.breakpoints.all.iter().map(breakpoint).collect(),
            slots_used: placed.min(SLOTS),
            hidden_threads: usize::from(hides),
            paused: paused(session, &flow),
            code_search: own.search.as_mut().and_then(|search| search.state(session)),
            messages: messages(session, LATEST),
            speed: crate::options::speed(session),
            question: crate::scripts::question(session),
            lua_box: crate::scripts::lua_box(session),
            recovery: crate::options::recovery(session),
            ai: session.ai.seen().map(|_| session.ai.level.name().to_string()),
            framework: session.metadata.is_there().then(|| session.metadata.title()),
        }
    }
}

/// The entry with this number, if it is in the table.
pub fn entry(table: &Table, id: u64) -> Result<NodeId, String> {
    let entry = u32::try_from(id).ok().map(NodeId::from_number);
    entry.filter(|e| table.doc().attached(*e)).ok_or_else(|| "there is no such entry any more".into())
}

/// What a place holds now, in hexadecimal, if it is up to 8 bytes and can be read.
pub fn value_at(session: &Session, address: u64, size: usize) -> Option<String> {
    let bytes = process(session).ok().filter(|_| size <= 8)?.read_vec(address, size)?;
    let mut all = [0; 8];
    all[..size].copy_from_slice(&bytes);
    Some(format!("{:X}", u64::from_le_bytes(all)))
}

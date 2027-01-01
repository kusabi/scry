//! Pointer scans, as clients see them.

use crate::rows::entry;
use crate::{Engine, Own, PAGE, convert, process};
use scry_core::Memory;
use scry_core::address::describe;
use scry_core::pointers::{MOST_PLACES, MOST_WAYS, Settings, Starts};
use scry_core::value::{Style, ValueType};
use scry_protocol::{
    Address, PointerAim, PointerDo, PointerRow, PointerSettings, PointerSort, PointerStarts, PointerWish, PointersView,
    Reply, Request, Rows,
};
use scry_session::{Action, Aim, EntryChange, Session, SortBy, Way, Wish};
use std::path::PathBuf;
use std::sync::Arc;

/// Ways that go into the table at once, at most.
const MOST_ADDED: usize = 200;

fn hex(text: &str) -> Result<u64, String> {
    let digits = text.trim().trim_start_matches('+').trim_start_matches("0x");
    u64::from_str_radix(digits, 16).map_err(|_| format!("\"{}\" is not a hexadecimal number", text.trim()))
}

fn settings(typed: PointerSettings) -> Result<Settings, String> {
    let settings = Settings {
        depth: typed.depth,
        reach: hex(&typed.reach)?,
        starts: match typed.starts {
            PointerStarts::Any => Starts::Any,
            PointerStarts::NotWindows => Starts::NotWindows,
            PointerStarts::Only { names } => Starts::Only(names),
        },
        ends: typed.ends.iter().map(|end| hex(end)).collect::<Result<_, _>>()?,
    };
    settings.check()?;
    Ok(settings)
}

/// The type that the ways lead to.
fn kind_of(like: Option<&EntryChange>) -> Option<(ValueType, Style)> {
    like.and_then(Session::kind_of)
}

fn wish(typed: PointerWish, like: Option<&EntryChange>) -> Result<Wish, String> {
    let order = typed.sort.map(|sort| {
        let by = match sort {
            PointerSort::Base => SortBy::Start,
            PointerSort::Offset { number } => SortBy::Offset(number),
            PointerSort::Address => SortBy::Address,
            PointerSort::Value => SortBy::Value,
        };
        (by, typed.descending)
    });
    Ok(Wish {
        module: typed.module,
        pointers: typed.length,
        offsets: typed.offsets.iter().map(|offset| hex(offset)).collect::<Result<_, _>>()?,
        value: typed.value.filter(|value| !value.trim().is_empty()),
        kind: kind_of(like),
        order,
    })
}

/// The way in a row of the list.
fn way(session: &Session, row: usize) -> Option<Way> {
    let kept = session.pointers.kept.as_ref()?;
    let listed = session.pointers.list.latest.as_ref().filter(|list| Arc::ptr_eq(&list.of, kept));
    let at = match listed {
        Some(list) => *list.rows.get(row)?,
        None => row,
    };
    kept.all.get(at).cloned()
}

fn full(path: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(path);
    if path.is_absolute() { Ok(path) } else { Err("give the full path of the file".into()) }
}

fn view(own: &Own, session: &Session, rows: Rows) -> PointersView {
    let search = &session.pointers;
    let mut out = PointersView {
        progress: search.progress(),
        comparing: search.is_comparing(),
        can_undo: search.can_undo(),
        arranging: search.list.is_running(),
        ..PointersView::default()
    };
    let Some(kept) = &search.kept else { return out };
    out.name = kept.name.clone();
    (out.total, out.count, out.before) = (kept.all.len(), kept.all.len(), kept.before);
    if let Some(list) = search.list.latest.as_ref().filter(|list| Arc::ptr_eq(&list.of, kept)) {
        out.count = list.rows.len();
    }
    out.depth = kept.all.iter().map(|way| way.offsets.len()).max().unwrap_or(0);
    out.modules = kept.all.iter().map(|way| way.module.clone()).collect();
    out.modules.sort();
    out.modules.dedup();
    out.cut = match (kept.cut.ways, kept.cut.places) {
        (true, _) => Some(format!("There are more than {MOST_WAYS} ways: these are the shortest. Fewer offsets, a smaller largest offset or fewer modules leave less out.")),
        (_, Some(pointers)) => Some(format!("More than {MOST_PLACES} places lead there with {pointers} offsets: some longer ways may be missing.")),
        _ if kept.was_reread => Some("The pointers of this program did not fit in a quarter of the free memory, so it was read again for each offset. Nothing is missing.".into()),
        _ => None,
    };
    let kind = kind_of(own.pointer_like.as_ref());
    let row = |way: Way| {
        let at = session.process.as_ref().and_then(|process| way.follow(process, &session.modules));
        PointerRow {
            base: format!("{}+{:X}", way.module, way.start),
            offsets: way.offsets.iter().map(|offset| format!("{offset:X}")).collect(),
            address: at.map(Address),
            value: at.zip(kind).and_then(|(at, (kind, style))| {
                let bytes = session.process.as_ref()?.read_vec(at, kind.size())?;
                Some(kind.format(&bytes, style))
            }),
        }
    };
    let wanted = rows.from..rows.from.saturating_add(rows.count.min(PAGE)).min(out.count);
    out.rows = wanted.filter_map(|at| way(session, at)).map(row).collect();
    out
}

impl Engine {
    pub(crate) fn pointer_request(&self, request: Request) -> Result<Reply, String> {
        let mut own = self.own();
        let mut session = self.session();
        let session = &mut *session;
        let what = match request {
            Request::Pointers(rows) => return Ok(Reply::Pointers(view(&own, session, rows))),
            Request::Pointer(what) => what,
            _ => return Err("that is not about pointers".into()),
        };
        let action = match what {
            PointerDo::Find { entry: of, address, kind, settings: typed } => {
                process(session)?;
                let settings = settings(typed)?;
                let (target, like) = match of {
                    Some(id) => {
                        let of = entry(&session.table, id)?;
                        (session.address(of)?, session.entry_change(of))
                    }
                    None => {
                        let target = address.ok_or("say which address to find pointers to")?.0;
                        let mut like = EntryChange {
                            description: describe(target, &session.modules).replace('"', ""),
                            signed: true,
                            ..EntryChange::default()
                        };
                        convert::set_format(&mut like, kind.into(), 16);
                        (target, like)
                    }
                };
                let name = like.description.clone();
                own.pointer_like = Some(like);
                Action::FindPointers { name, target, settings }
            }
            PointerDo::Cancel => Action::CancelPointers,
            PointerDo::Compare { aim } => Action::ComparePointers(match aim {
                PointerAim::Address { address } => Aim::Address(session.eval(&address)?),
                PointerAim::Value { value } => {
                    let (kind, style) = kind_of(own.pointer_like.as_ref()).unwrap_or_else(four_bytes);
                    Aim::Value { text: value, kind, style }
                }
                PointerAim::Row { row } => {
                    let process = process(session)?;
                    let way = way(session, row).ok_or("this row is gone")?;
                    Aim::Address(way.follow(&process, &session.modules).ok_or("this way leads nowhere now")?)
                }
            }),
            PointerDo::Undo => Action::UndoPointers,
            PointerDo::Save { path } => Action::SavePointers(full(&path)?),
            PointerDo::Open { path } => {
                if own.pointer_like.is_none() {
                    let mut like = EntryChange { signed: true, ..EntryChange::default() };
                    convert::set_format(&mut like, scry_protocol::ValueType::Int.into(), 16);
                    own.pointer_like = Some(like);
                }
                Action::OpenPointers(full(&path)?)
            }
            PointerDo::Forget => Action::ForgetPointers,
            PointerDo::List { wish: typed } => Action::ListPointers(wish(typed, own.pointer_like.as_ref())?),
            PointerDo::Add { rows } => {
                if rows.len() > MOST_ADDED {
                    return Err(format!("at most {MOST_ADDED} at once"));
                }
                let like = own.pointer_like.clone().unwrap_or_default();
                let ways: Vec<Way> = rows.into_iter().filter_map(|row| way(session, row)).collect();
                crate::table::step(session, |session| {
                    ways.into_iter().try_for_each(|way| session.apply(Action::AddPointer { like: like.clone(), way }))
                })?;
                return Ok(Reply::Done);
            }
        };
        session.apply(action)?;
        Ok(Reply::Done)
    }
}

fn four_bytes() -> (ValueType, Style) {
    (ValueType::number(scry_core::value::Number::Int), Style::default())
}

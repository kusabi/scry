//! Scans: running them, and the rows of their results.

use crate::{Engine, Own, PAGE, convert, process, rows::location};
use scry_core::Memory;
use scry_core::address::describe;
use scry_core::scan::Results;
use scry_protocol::{Address, Compare, Format, HitRow, MOST_BYTES, Notation, Reply, Request, Rows, ScanState, Test};
use scry_session::{Action, Against, Session};
use scry_table::{NodeId, Place};
use std::collections::HashSet;
use std::sync::Arc;

/// What the client said of a scan that its results do not keep.
#[derive(Default)]
pub struct Look {
    unsigned: bool,
    /// Goes up with other results.
    id: u64,
    seen: (Option<Arc<Results>>, Option<Arc<Results>>),
}

impl Look {
    fn format(&self, results: &Results) -> Format {
        convert::scanned(&results.options, self.unsigned)
    }

    pub fn state(&mut self, session: &Session) -> Option<ScanState> {
        let now = (session.scan.results.clone(), session.scan.saved.clone());
        let same = |a: &Option<Arc<Results>>, b: &Option<Arc<Results>>| match (a, b) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same(&now.0, &self.seen.0) || !same(&now.1, &self.seen.1) {
            self.id += 1;
            self.seen = now;
        }
        let results = session.scan.results.as_ref()?;
        let Format { kind, notation, style } = self.format(results);
        Some(ScanState {
            id: self.id,
            kind,
            notation,
            style,
            count: results.len(),
            can_undo: session.scan.can_undo(),
            saved: session.scan.saved.is_some(),
        })
    }

    pub fn rows(&self, session: &Session, rows: Rows) -> Vec<HitRow> {
        let (Some(results), Some(process)) = (&session.scan.results, &session.process) else { return Vec::new() };
        let format = self.format(results);
        let size = results.value_size();
        let kind = convert::to_core(format, size);
        let show = |bytes: &[u8]| convert::show(bytes, kind, format);
        let hit = |(address, kept): (u64, Vec<u8>)| {
            let value = process.read_vec(address, size).map(|b| show(&b));
            // Of text and bytes nothing is kept: they are what was looked for.
            let was = |bytes: Vec<u8>| if bytes.is_empty() { value.clone().unwrap_or_default() } else { show(&bytes) };
            HitRow {
                address: Address(address),
                location: location(session, address),
                previous: was(kept),
                first: session.scan.first.as_ref().and_then(|f| f.value_at(address)).map(was),
                value,
            }
        };
        results.get(rows.from, rows.count.min(PAGE)).into_iter().map(hit).collect()
    }
}

impl Engine {
    pub(crate) fn scan_request(&self, request: Request) -> Result<Reply, String> {
        let mut own = self.own();
        let mut session = self.session();
        let session = &mut *session;
        let idle = |session: &Session| match session.scan.progress() {
            Some(_) => Err("wait for the scan to finish".to_string()),
            None => Ok(()),
        };
        match request {
            Request::Results(rows) => return Ok(Reply::Results(own.scans.rows(session, rows))),
            Request::Scan { kind, test, scope, notation, style, compare } => {
                if let (Test::Between(..) | Test::Exact(_) | Test::Bigger(_) | Test::Smaller(_), true) =
                    (&test, notation == Notation::Binary)
                {
                    return Err("a scan cannot look for single bits".into());
                }
                let test = convert::test(test);
                if session.scan.results.is_none() {
                    if test.needs_previous() {
                        return Err("there is no earlier scan to compare with: start with a first scan".into());
                    }
                    let options = convert::options(Format { kind, notation, style }, scope)?;
                    own.scans.unsigned = notation == Notation::Unsigned;
                    session.apply(Action::FirstScan(options, test))?;
                } else {
                    session.apply(match compare {
                        Compare::Previous => Action::NextScan(test),
                        Compare::First => Action::NextScanAgainst(Against::First, test),
                        Compare::Saved => Action::NextScanAgainst(Against::Saved, test),
                    })?;
                }
            }
            Request::CancelScan => session.apply(Action::CancelScan)?,
            Request::UndoScan => {
                idle(session)?;
                if !session.scan.can_undo() {
                    return Err("there is no scan to go back to".into());
                }
                session.apply(Action::UndoScan)?;
            }
            Request::SaveScan => session.apply(Action::SaveScan)?,
            Request::NewScan => session.apply(Action::NewScan)?,
            Request::RemoveResults { addresses } => {
                session.apply(Action::RemoveResults(addresses.into_iter().map(|a| a.0).collect()))?;
            }
            Request::AddResults { addresses } => {
                let results = session.scan.results.clone().ok_or("there are no scan results")?;
                let format = own.scans.format(&results);
                own.add_entries(session, addresses, format, results.value_size())?;
            }
            Request::WriteResults { addresses, value } => {
                return Ok(Reply::WriteResults(own.write_results(session, &addresses, &value)?));
            }
            _ => return Err("that is not about a scan".into()),
        }
        Ok(Reply::Done)
    }
}

impl Own {
    /// Entries for addresses of the program, all of them one step to undo. `size` is in bytes.
    pub fn add_entries(
        &mut self,
        session: &mut Session,
        addresses: Vec<Address>,
        format: Format,
        size: usize,
    ) -> Result<(), String> {
        process(session)?;
        let before = session.table.revision();
        for Address(address) in addresses {
            let entry = add(session, &describe(address, &session.modules), &[], Place::Inside(None))?;
            let mut change = session.entry_change(entry);
            convert::set_format(&mut change, format, size);
            session.apply(Action::EditEntry { entry, change: Box::new(change) })?;
        }
        session.table.join_since(before);
        Ok(())
    }

    /// How many could not be written.
    fn write_results(&self, session: &mut Session, addresses: &[Address], value: &str) -> Result<usize, String> {
        let results = session.scan.results.clone().ok_or("there are no scan results")?;
        let process = process(session)?;
        let (format, size) = (self.scans.format(&results), results.value_size());
        let kind = convert::to_core(format, size.min(MOST_BYTES));
        let mut failed = 0;
        for &Address(address) in addresses {
            let old = process.read_vec(address, size).unwrap_or_default();
            let bytes = kind.parse(value, convert::core_style(format), &old)?;
            if bytes.len() > size {
                return Err(format!("the value must be {size} bytes long, as the results are"));
            }
            failed += usize::from(session.apply(Action::WriteMemory { address, bytes }).is_err());
        }
        Ok(failed)
    }
}

/// A new entry of four bytes, to be changed into what it is to be. The offsets are in the order they are followed.
pub fn add(session: &mut Session, address: &str, offsets: &[String], place: Place) -> Result<NodeId, String> {
    let before: HashSet<NodeId> = session.table.all_entries().into_iter().collect();
    let revision = session.table.revision();
    session.apply(Action::AddAddress {
        address: address.into(),
        description: "No description".into(),
        var_type: "4 Bytes".into(),
        place,
    })?;
    let new = session.table.all_entries().into_iter().find(|e| !before.contains(e));
    let entry = new.ok_or("the entry was not added")?;
    if !offsets.is_empty() {
        let offsets = offsets.iter().rev().cloned().collect();
        session.apply(Action::SetAddress { entry, address: address.into(), offsets })?;
        session.table.join_since(revision);
    }
    Ok(entry)
}

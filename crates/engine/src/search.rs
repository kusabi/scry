//! Searching the code: running a search, and the rows of its results.

use crate::code::line_or_gap;
use crate::rows::module_offset;
use crate::{Engine, PAGE, process};
use scry_core::Memory;
use scry_protocol::{Address, CodeFind, CodeHit, CodeSearchState, FoundText, Reply, Request};
use scry_session::{Action, Session};
use std::sync::Arc;

/// How many hits of a text are kept.
const MOST: usize = 10_000;
/// How much of a text is shown.
const SHOWN: usize = 120;

enum Hits {
    /// Where the instruction is.
    Code(Vec<u64>),
    /// And where the text is that it uses.
    Text(Vec<(u64, u64, String)>),
}

pub struct Search {
    id: u64,
    what: String,
    find: CodeFind,
    /// None while it runs.
    hits: Option<Arc<Hits>>,
}

const CANNOT_USE: &str = "Finds code that names the address itself. Code that reaches it through a pointer or a register, such as a field of a structure, an item of an array or a virtual call, cannot be found this way: watch the address for that.";
const CANNOT_CALL: &str = "Finds direct calls and jumps to the start of the function, and code that takes its address. Calls through a register, a pointer or a table, such as virtual functions and imported ones, cannot be found this way.";
const CANNOT_TEXT: &str = "Finds texts that the code of the game's own modules names itself. Texts reached through a table, a pointer or a register, and texts that are put together while running, cannot be found this way.";

impl Search {
    /// Whether it still runs, and is such a one.
    pub fn runs_for(&self, is_such: impl Fn(&CodeFind) -> bool) -> bool {
        self.hits.is_none() && is_such(&self.find)
    }

    /// Takes over what the session has found, once it is done.
    fn poll(&mut self, session: &Session) {
        let Some(process) = session.process.as_ref().filter(|_| self.hits.is_none()) else { return };
        let hits = match &self.find {
            CodeFind::Uses { .. } if !session.references.is_running() => Hits::Code(session.references.found.clone()),
            CodeFind::Callers { address } if !session.callers.is_running() && session.callers.target == address.0 => {
                Hits::Code(session.callers.found.iter().map(|c| c.at).collect())
            }
            CodeFind::Text { text } if !session.game_code.is_running() => {
                let mut found = Vec::new();
                for module in &session.game_code.modules {
                    for (at, text) in module.texts_with(text.trim()) {
                        let shown: String = text.chars().take(SHOWN).collect();
                        let uses = module.references(&**process, at);
                        found.extend(uses.into_iter().map(|line| (line, at, shown.clone())));
                        if found.len() > MOST {
                            break;
                        }
                    }
                }
                found.sort();
                Hits::Text(found)
            }
            _ => return,
        };
        self.hits = Some(Arc::new(hits));
    }

    pub fn state(&mut self, session: &Session) -> Option<CodeSearchState> {
        self.poll(session);
        session.process.as_ref()?;
        let count = match self.hits.as_deref() {
            Some(Hits::Code(all)) => all.len(),
            Some(Hits::Text(all)) => all.len(),
            None => 0,
        };
        let progress = match &self.find {
            _ if self.hits.is_some() => None,
            CodeFind::Uses { .. } => Some(session.references.progress()),
            CodeFind::Callers { .. } => Some(session.callers.progress()),
            CodeFind::Text { .. } => Some(0.0),
        };
        Some(CodeSearchState {
            id: self.id,
            what: self.what.clone(),
            count: count.min(MOST),
            progress,
            error: None,
            cannot: match &self.find {
                CodeFind::Uses { .. } => CANNOT_USE,
                CodeFind::Callers { .. } => CANNOT_CALL,
                CodeFind::Text { .. } => CANNOT_TEXT,
            }
            .into(),
            cut: count > MOST,
        })
    }
}

impl Engine {
    pub(crate) fn search_request(&self, request: Request) -> Result<Reply, String> {
        let mut own = self.own();
        let mut session = self.session();
        let session = &mut *session;
        match request {
            Request::FindCode { find } => {
                process(session)?;
                let what = match &find {
                    CodeFind::Uses { address } => format!("Uses of {}", module_offset(session, address.0)),
                    CodeFind::Callers { address } => format!("Callers of {}", module_offset(session, address.0)),
                    CodeFind::Text { text } if text.trim().is_empty() => return Err("type a text to look for".into()),
                    CodeFind::Text { text } => format!("Texts with “{}”", text.trim()),
                };
                session.apply(match &find {
                    CodeFind::Uses { address } => Action::FindReferences(address.0),
                    CodeFind::Callers { address } => Action::FindCallers(address.0),
                    CodeFind::Text { .. } => Action::ReadGameCode,
                })?;
                own.searches += 1;
                own.search = Some(Search { id: own.searches, what, find, hits: None });
            }
            Request::CancelFindCode => {
                session.references.cancel();
                session.callers.cancel();
                own.search = None;
            }
            Request::CodeResults(rows) => {
                process(session)?;
                let Some(search) = own.search.as_mut() else { return Ok(Reply::CodeResults(Vec::new())) };
                search.poll(session);
                let take = rows.count.min(PAGE);
                let found = match search.hits.as_deref() {
                    None => Vec::new(),
                    Some(Hits::Code(all)) => {
                        let hit = |at: &u64| CodeHit { line: line_or_gap(session, *at), text: None };
                        all.iter().skip(rows.from).take(take).map(hit).collect()
                    }
                    Some(Hits::Text(all)) => {
                        let hit = |(at, place, text): &(u64, u64, String)| CodeHit {
                            line: line_or_gap(session, *at),
                            text: Some(FoundText {
                                address: Address(*place),
                                text: text.clone(),
                                // One byte for each letter would have no zero after the first.
                                wide: process(session)
                                    .ok()
                                    .and_then(|p| p.read_vec(*place, 2))
                                    .is_some_and(|b| b[1] == 0),
                            }),
                        };
                        all.iter().take(MOST).skip(rows.from).take(take).map(hit).collect()
                    }
                };
                return Ok(Reply::CodeResults(found));
            }
            _ => return Err("that is not about a search".into()),
        }
        Ok(Reply::Done)
    }
}

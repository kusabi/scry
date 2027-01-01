//! The file of the table, and those used lately.

use crate::Engine;
use scry_protocol::{Reply, Request, TableState};
use scry_session::{Action, CHANGED_ON_DISK, RelatedSearch, Session, is_same};
use std::fs;
use std::path::{Path, PathBuf};

/// How many recent files are kept.
const RECENT: usize = 10;
/// Larger files are not tables: reading one would only use up memory.
pub const LARGEST: u64 = 64 << 20;

pub struct Files {
    recent: Vec<PathBuf>,
    /// The tables that are about the program that is attached to.
    offers: Vec<PathBuf>,
    looking: Option<RelatedSearch>,
    /// Where the recent ones are kept. None if they are not.
    data: Option<PathBuf>,
}

/// Where the engine keeps what outlasts it. `SCRY_DATA` names another folder, for tests.
pub fn data_folder() -> Option<PathBuf> {
    match std::env::var_os("SCRY_DATA") {
        Some(folder) => Some(folder.into()),
        None => std::env::var_os("LOCALAPPDATA").map(|local| Path::new(&local).join("Scry")),
    }
}

impl Files {
    pub fn new(data: Option<PathBuf>) -> Self {
        let recent = data.as_ref().and_then(|folder| {
            let text = fs::read(folder.join("tables.json")).ok()?;
            serde_json::from_slice(&text).ok()
        });
        Files { recent: recent.unwrap_or_default(), offers: Vec::new(), looking: None, data }
    }

    pub fn look_for_offers(&mut self, pid: u32, program: &str) {
        self.offers.clear();
        self.looking = Some(RelatedSearch::start(pid, program, self.recent.clone()));
    }

    /// Whether the search for tables to offer is over.
    pub fn has_looked(&mut self) -> bool {
        if let Some(found) = self.looking.as_ref().and_then(RelatedSearch::poll) {
            (self.offers, self.looking) = (found, None);
        }
        self.looking.is_none()
    }

    pub fn state(&mut self, session: &Session) -> TableState {
        self.has_looked();
        let table = &session.table;
        let text = |path: &PathBuf| path.display().to_string();
        // With one of them in use already, there is nothing to offer.
        let is_open = |offer: &PathBuf| table.path.as_ref().is_some_and(|p| is_same(p, offer));
        let has_offers = session.process.is_some() && !self.offers.iter().any(is_open);
        TableState {
            path: table.path.as_ref().map(text),
            unsaved: table.is_changed(),
            can_undo: table.can_undo(),
            can_redo: table.can_redo(),
            recent: self.recent.iter().map(text).collect(),
            offers: if has_offers { self.offers.iter().map(text).collect() } else { Vec::new() },
        }
    }

    fn remember(&mut self, path: &Path) {
        self.recent.retain(|r| !is_same(r, path));
        self.recent.insert(0, path.into());
        self.recent.truncate(RECENT);
        // Only a convenience: the table is saved, whether this works or not.
        if let Some(folder) = &self.data
            && let Ok(text) = serde_json::to_vec_pretty(&self.recent)
        {
            fs::create_dir_all(folder).ok();
            fs::write(folder.join("tables.json"), text).ok();
        }
    }
}

/// Paths are those of the client, not of the folder the engine happens to run in.
fn full(path: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(path);
    if path.is_absolute() { Ok(path) } else { Err("give the full path of the file".into()) }
}

/// Nobody could turn a script off any more that is on when its table goes.
pub fn keep_scripts(session: &Session, action: &Action) -> Result<(), String> {
    let on = session.would_lose(action);
    if on.is_empty() {
        return Ok(());
    }
    let names: Vec<String> = on.into_iter().map(|(_, name)| format!("\"{name}\"")).collect();
    Err(format!("turn off {} first: after this nobody could", names.join(", ")))
}

impl Engine {
    pub(crate) fn file_request(&self, request: Request) -> Result<Reply, String> {
        let mut own = self.own();
        let mut session = self.session();
        let may_drop = |session: &Session, discard: bool| {
            if discard || !session.table.is_changed() {
                Ok(())
            } else {
                Err("the table has unsaved changes: save it first, or discard them".to_string())
            }
        };
        match request {
            Request::NewTable { discard } => {
                may_drop(&session, discard)?;
                keep_scripts(&session, &Action::NewTable)?;
                session.apply(Action::NewTable)?;
            }
            Request::OpenTable { path, discard } => {
                may_drop(&session, discard)?;
                let path = full(&path)?;
                let size = fs::metadata(&path).map_err(|e| format!("cannot open {}: {e}", path.display()))?.len();
                if size > LARGEST {
                    return Err(format!("{} is too large to be a table", path.display()));
                }
                let action = Action::OpenTable(path.clone());
                keep_scripts(&session, &action)?;
                session.apply(action)?;
                own.files.remember(&path);
            }
            Request::SaveTable { path, overwrite } => {
                let path = match path {
                    Some(path) => full(&path)?,
                    None => session.table.path.clone().ok_or("say where to save the table")?,
                };
                let is_ours = session.table.path.as_ref().is_some_and(|p| is_same(p, &path));
                if !overwrite && !is_ours && path.exists() {
                    return Ok(Reply::SaveTable(false));
                }
                match session.apply(Action::SaveTable { path: path.clone(), overwrite }) {
                    Err(e) if e == CHANGED_ON_DISK => return Ok(Reply::SaveTable(false)),
                    done => done?,
                }
                own.files.remember(&path);
                return Ok(Reply::SaveTable(true));
            }
            _ => return Err("that is not about a file".into()),
        }
        Ok(Reply::Done)
    }
}

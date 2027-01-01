//! What the user has set, which outlasts the engine in `options.json`.

use crate::rows::{entry, module_offset};
use crate::{Engine, sentence};
use scry_core::keys;
use scry_core::watch::Kind;
use scry_protocol::{
    Address, AiLevel, AiView, ChangedRow, ChangedView, DeedRow, EntryKeys, GameKeyRow, HotkeyAction, HotkeyRow,
    KeyName, LuaRule, NamedValue, OptionDo, OptionsView, RecoveryRow, Reply, Request, SpeedView,
};
use scry_session::{Action, GameKey, Method, Session};
use scry_table::Hotkey;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Code that was allowed: more than this is from long ago.
const MOST_SEEN: usize = 1000;
/// What an AI did, as much as fits in a list.
const MOST_DEEDS: usize = 100;

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Kept {
    /// By its name in the session.
    lua: String,
    lua_seen: Vec<String>,
    inside: bool,
    hotkeys_off: bool,
    sounds_off: bool,
    game_keys: BTreeMap<String, Vec<u16>>,
    ai_on: bool,
    ai_level: String,
    /// What an AI proves with that the user let it in.
    ai_token: String,
}

pub struct Options {
    kept: Kept,
    file: Option<PathBuf>,
    /// At a port that is always the same, so that an AI finds it. Not in tests.
    port: u16,
}

impl Options {
    pub fn load(data: Option<&PathBuf>) -> Self {
        let file = data.map(|folder| folder.join("options.json"));
        let kept =
            file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|text| serde_json::from_slice(&text).ok());
        let port = if data.is_some() && std::env::var_os("SCRY_DATA").is_none() { scry_mcp::PORT } else { 0 };
        Options { kept: kept.unwrap_or_default(), file, port }
    }

    fn save(&self) -> Result<(), String> {
        let Some(file) = &self.file else { return Ok(()) };
        let text = serde_json::to_vec_pretty(&self.kept).map_err(|e| e.to_string())?;
        file.parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(file, text))
            .map_err(|e| format!("cannot save the settings: {e}"))
    }

    /// Makes the session do as they say.
    pub fn apply(&mut self, shared: &Arc<Mutex<Session>>, session: &mut Session) -> Result<(), String> {
        let kept = &self.kept;
        session.consent.rule = scry_session::LuaRule::of(&kept.lua);
        session.consent.seen.extend(kept.lua_seen.iter().cloned());
        session.debugger = if kept.inside { Method::Veh } else { Method::Windows };
        session.hotkeys.is_on = !kept.hotkeys_off;
        // A test makes no noise.
        session.hotkeys.has_sound = !kept.sounds_off && self.file.is_some();
        let keys = |key: &GameKey| Some((*key, kept.game_keys.get(key.id())?.clone()));
        session.set_game_keys(GameKey::ALL.iter().filter_map(keys).collect());
        self.follow_ai(shared, session)
    }

    /// Starts or ends the server.
    fn follow_ai(&mut self, shared: &Arc<Mutex<Session>>, session: &mut Session) -> Result<(), String> {
        session.ai.level = scry_session::AiLevel::of(&self.kept.ai_level);
        if !self.kept.ai_on {
            session.ai.close();
            return Ok(());
        }
        if session.ai.is_open() {
            return Ok(());
        }
        if self.kept.ai_token.is_empty() {
            self.kept.ai_token = scry_mcp::new_token()?;
        }
        let server = scry_mcp::serve(shared, self.port, &self.kept.ai_token)?;
        session.ai.open(Box::new(server));
        Ok(())
    }

    /// Code that was allowed since.
    pub fn keep_seen(&mut self, session: &Session) {
        let new: Vec<String> =
            session.consent.seen.iter().filter(|print| !self.kept.lua_seen.contains(print)).cloned().collect();
        if new.is_empty() {
            return;
        }
        self.kept.lua_seen.extend(new);
        let over = self.kept.lua_seen.len().saturating_sub(MOST_SEEN);
        self.kept.lua_seen.drain(..over);
        // Then it asks once more: nothing is lost.
        let _ = self.save();
    }

    fn set(&mut self, what: OptionDo) -> Result<(), String> {
        let kept = &mut self.kept;
        match what {
            OptionDo::Lua { rule } => {
                let rule = match rule {
                    LuaRule::Always => scry_session::LuaRule::Always,
                    LuaRule::New => scry_session::LuaRule::New,
                    LuaRule::Ask => scry_session::LuaRule::Ask,
                    LuaRule::Never => scry_session::LuaRule::Never,
                };
                kept.lua = rule.id().into();
            }
            OptionDo::Debugger { inside } => kept.inside = inside,
            OptionDo::Hotkeys { on } => kept.hotkeys_off = !on,
            OptionDo::Sounds { on } => kept.sounds_off = !on,
            OptionDo::GameKey { id, keys } => {
                if !GameKey::ALL.iter().any(|key| key.id() == id) {
                    return Err("there is no such action".into());
                }
                if keys.is_empty() {
                    kept.game_keys.remove(&id);
                } else {
                    kept.game_keys.insert(id, keys);
                }
            }
            OptionDo::Ai { on, level } => {
                kept.ai_on = on;
                let level = match level {
                    AiLevel::Look => scry_session::AiLevel::Look,
                    AiLevel::Table => scry_session::AiLevel::Table,
                    AiLevel::Game => scry_session::AiLevel::Game,
                };
                kept.ai_level = level.id().into();
            }
        }
        Ok(())
    }

    fn view(&self, session: &Session) -> OptionsView {
        let game_key = |key: &GameKey| {
            let keys = self.kept.game_keys.get(key.id()).cloned().unwrap_or_default();
            GameKeyRow { id: key.id().into(), title: key.title().into(), names: keys::names(&keys), keys }
        };
        let ai = &session.ai;
        // In steps: a list that changes each tick is sent each tick.
        let age = |time: std::time::Duration| time.as_secs() / 10 * 10;
        OptionsView {
            lua: match session.consent.rule {
                scry_session::LuaRule::Always => LuaRule::Always,
                scry_session::LuaRule::New => LuaRule::New,
                scry_session::LuaRule::Ask => LuaRule::Ask,
                scry_session::LuaRule::Never => LuaRule::Never,
            },
            inside: session.debugger == Method::Veh,
            hides: session.process.as_ref().is_some_and(|p| scry_session::hides_threads(p)),
            hotkeys: !self.kept.hotkeys_off,
            sounds: !self.kept.sounds_off,
            game_keys: GameKey::ALL.iter().map(game_key).collect(),
            keys: key_names(),
            ai: AiView {
                on: self.kept.ai_on,
                open: ai.is_open(),
                level: match ai.level {
                    scry_session::AiLevel::Look => AiLevel::Look,
                    scry_session::AiLevel::Table => AiLevel::Table,
                    scry_session::AiLevel::Game => AiLevel::Game,
                },
                command: ai.is_open().then(|| scry_mcp::command(&self.kept.ai_token)),
                seen: ai.seen().map(age),
                deeds: ai
                    .deeds
                    .iter()
                    .rev()
                    .take(MOST_DEEDS)
                    .map(|deed| DeedRow {
                        text: deed.text.clone(),
                        problem: deed.problem.clone(),
                        count: deed.count,
                        age: age(deed.at.elapsed()),
                    })
                    .collect(),
            },
        }
    }
}

fn key_names() -> Vec<KeyName> {
    keys::choices().map(|key| KeyName { key, name: keys::name(key) }).collect()
}

/// The keys of an entry as they are to be. Those that were there keep what else the file says of them.
pub fn hotkeys(old: &[Hotkey], new: Vec<HotkeyRow>) -> Result<Vec<Hotkey>, String> {
    let one = |row: HotkeyRow| {
        if row.keys.is_empty() {
            return Err("choose the keys".to_string());
        }
        let was = row.from.and_then(|at| old.get(at).cloned());
        let was = was.unwrap_or(Hotkey {
            node: None,
            action: String::new(),
            keys: Vec::new(),
            value: String::new(),
            on_sound: None,
            off_sound: None,
        });
        Ok(Hotkey { action: row.action, keys: row.keys, value: row.value, ..was })
    };
    new.into_iter().map(one).collect()
}

pub fn speed(session: &Session) -> SpeedView {
    SpeedView { speed: session.speed(), noticed: session.speed_is_noticed() }
}

pub fn recovery(session: &Session) -> Option<RecoveryRow> {
    let found = session.recovery_found()?;
    Some(RecoveryRow {
        name: found.name.clone(),
        path: found.path.as_ref().map(|p| p.display().to_string()),
        age: found.written.elapsed().map_or(0, |age| age.as_secs() / 60 * 60),
        more: session.recovery_more(),
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

impl Engine {
    pub(crate) fn option_request(&self, request: Request) -> Result<Reply, String> {
        let mut own = self.own();
        let mut session = self.session();
        let session = &mut *session;
        Ok(match request {
            Request::Options => Reply::Options(own.options.view(session)),
            Request::Option(what) => {
                own.options.set(what)?;
                let done = own.options.apply(&self.session, session);
                own.options.save()?;
                done?;
                Reply::Done
            }
            Request::SetSpeed { speed } => {
                session.apply(Action::SetSpeed(speed))?;
                Reply::Done
            }
            Request::SetPlace { id, software } => {
                let kind = if software { Kind::Software } else { Kind::Hardware };
                session.apply(Action::SetKind { id, kind })?;
                Reply::Done
            }
            Request::Choices { id } => {
                let of = entry(&session.table, id)?;
                let all = session.table.drop_down(of, &session.table.drop_down_sources());
                let all = all.map(|all| all.choices).unwrap_or_default();
                Reply::Choices(all.into_iter().map(|c| NamedValue { value: c.value, label: c.label }).collect())
            }
            Request::Hotkeys { id } => {
                let of = entry(&session.table, id)?;
                let row = |(at, key): (usize, Hotkey)| HotkeyRow {
                    from: Some(at),
                    action: key.action,
                    names: keys::names(&key.keys),
                    keys: key.keys,
                    value: key.value,
                };
                let action = |action: scry_session::HotkeyAction| HotkeyAction {
                    id: action.id().into(),
                    title: action.title().into(),
                    value: action.has_value(),
                };
                Reply::Hotkeys(EntryKeys {
                    hotkeys: session.table.hotkeys(of).into_iter().enumerate().map(row).collect(),
                    actions: scry_session::HotkeyAction::ALL.into_iter().map(action).collect(),
                    keys: key_names(),
                })
            }
            Request::CompareCode { module } => {
                session.apply(Action::FindChangedCode(module.0))?;
                Reply::Done
            }
            Request::ChangedCode => {
                let changed = &session.changed_code;
                Reply::ChangedCode(ChangedView {
                    module: changed.module.as_ref().map(|m| m.name.clone()),
                    running: changed.is_running(),
                    problem: changed.error.clone().map(sentence),
                    rows: changed
                        .found
                        .iter()
                        .map(|change| ChangedRow {
                            address: Address(change.patch.address),
                            place: module_offset(session, change.patch.address),
                            original: hex(&change.patch.original),
                            now: hex(&change.patch.now),
                            by: change.by.clone(),
                        })
                        .collect(),
                })
            }
            Request::Recover { name, restore } => {
                session.apply(if restore { Action::RestoreRecovery(name) } else { Action::DiscardRecovery(name) })?;
                Reply::Done
            }
            Request::RecoverLater => {
                session.put_off_recovery();
                Reply::Done
            }
            _ => return Err("nobody knows this request".into()),
        })
    }
}

//! Scripts of the table, its Lua, and what they ask the user.

use crate::rows::entry;
use crate::table::{added, place};
use crate::{Engine, process, sentence};
use scry_core::address::module_at;
use scry_core::change::{By, suggested_name};
use scry_protocol::{
    BoxButton, BoxView, CheckView, CodePart, ConsoleKind, ConsoleLine, ConsoleView, QuestionView, Reply, Request,
    ScriptDo, StudyView, TextOf, WrittenScript,
};
use scry_session::{Action, EntryKind, LineKind, Part, PartKind, Session};
use scry_table::TableText;

fn script(session: &Session, id: u64) -> Result<scry_table::NodeId, String> {
    let entry = entry(&session.table, id)?;
    if session.kind(entry) != EntryKind::Script {
        return Err("this is not a script".into());
    }
    Ok(entry)
}

fn text(session: &Session, of: TextOf) -> Result<String, String> {
    Ok(match of {
        TextOf::Script { id } => session.table.value(script(session, id)?, "AssemblerScript").unwrap_or_default(),
        TextOf::TableLua => session.table.text_of(TableText::LuaScript),
        TextOf::Comments => session.table.text_of(TableText::Comments),
    })
}

fn title(part: &Part) -> String {
    match part.kind {
        PartKind::On => "When it is turned on".into(),
        PartKind::Off => "When it is turned off".into(),
        PartKind::Table => "The table's own script".into(),
        PartKind::Other => format!("From another script, \"{}\"", part.name),
    }
}

/// What a script waits for the user to answer.
pub fn question(session: &Session) -> Option<QuestionView> {
    let asked = session.question()?;
    Some(QuestionView {
        id: asked.id,
        name: asked.name.clone(),
        timer: asked.is_timer,
        writes: asked.writes.iter().map(|w| w.to_string()).collect(),
        parts: asked.parts.iter().map(|p| CodePart { title: title(p), code: p.code.to_string() }).collect(),
    })
}

pub fn lua_box(session: &Session) -> Option<BoxView> {
    let shown = session.lua_box()?;
    Some(BoxView {
        id: shown.id,
        from: shown.from.clone(),
        caption: shown.caption.clone(),
        text: shown.text.clone(),
        warning: shown.is_warning,
        input: shown.input.clone(),
        buttons: shown
            .buttons
            .iter()
            .map(|(label, result)| BoxButton { label: label.to_string(), result: *result })
            .collect(),
    })
}

fn study(session: &mut Session) -> Option<StudyView> {
    let study = session.study.as_ref()?;
    let (address, modules) = (study.address, session.modules.clone());
    let mut view = StudyView { address: scry_protocol::Address(address), script: None, problem: None };
    match &study.result {
        None => {}
        Some(Err(why)) => view.problem = Some(sentence(why.clone())),
        Some(Ok(_)) => {
            let name = session.free_name(&suggested_name(address, module_at(address, &modules)), None);
            let site = session.study.as_ref()?.result.as_ref()?.as_ref().ok()?;
            let halves = site.script(&name);
            view.script = Some(WrittenScript {
                place: site.place.replace('"', ""),
                text: format!("[ENABLE]\n{}\n[DISABLE]\n{}", halves.enable, halves.disable),
                warnings: site.warnings.iter().cloned().map(sentence).collect(),
                name,
            });
        }
    }
    Some(view)
}

impl Engine {
    pub(crate) fn script_request(&self, request: Request) -> Result<Reply, String> {
        let mut session = self.session();
        let session = &mut *session;
        Ok(match request {
            Request::AddScript { description, text, parent, before } => {
                let place = place(session, parent, before)?;
                let action = match text {
                    Some(text) => Action::AddWrittenScript { description, text, place },
                    None => Action::AddScript { description, place },
                };
                let new = added(session, action)?;
                Reply::AddScript(u64::from(new.number()))
            }
            Request::Text { of } => Reply::Text(text(session, of)?),
            Request::ScriptCheck => Reply::ScriptCheck(session.check.as_ref().map(|check| {
                let mut view = CheckView { text: check.text.clone(), ..CheckView::default() };
                match &check.result {
                    None => view.progress = Some(check.progress()),
                    Some(Ok(good)) => view.good = Some(sentence(good.clone())),
                    Some(Err(mistake)) => {
                        view.line = mistake.line;
                        view.problem = Some(sentence(mistake.text.clone()));
                    }
                }
                view
            })),
            Request::Console => {
                let line = |line: &scry_session::Line| ConsoleLine {
                    kind: match line.kind {
                        LineKind::Input => ConsoleKind::Typed,
                        LineKind::Said => ConsoleKind::Printed,
                        LineKind::Returned => ConsoleKind::Returned,
                        LineKind::Error => ConsoleKind::Error,
                    },
                    text: line.text.clone(),
                };
                let console = &session.console;
                Reply::Console(ConsoleView {
                    lines: console.lines.iter().map(line).collect(),
                    running: console.is_running(),
                })
            }
            Request::Study => Reply::Study(study(session)),
            Request::Script(what) => {
                session.apply(match what {
                    ScriptDo::SetText { of: TextOf::Script { id }, to } => {
                        Action::SetScript { entry: script(session, id)?, text: to }
                    }
                    ScriptDo::SetText { of: TextOf::TableLua, to } => {
                        Action::SetTableText { part: TableText::LuaScript, text: to }
                    }
                    ScriptDo::SetText { of: TextOf::Comments, to } => {
                        Action::SetTableText { part: TableText::Comments, text: to }
                    }
                    ScriptDo::Check { text, of: Some(TextOf::TableLua) } => Action::CheckLua(text),
                    ScriptDo::Check { of: Some(TextOf::Comments), .. } => return Err("notes are no script".into()),
                    ScriptDo::Check { text, of } => {
                        process(session)?;
                        let entry = match of {
                            Some(TextOf::Script { id }) => Some(script(session, id)?),
                            _ => None,
                        };
                        Action::CheckScript { text, entry }
                    }
                    ScriptDo::CancelCheck => Action::CancelCheck,
                    ScriptDo::CancelTurning { id } => Action::CancelTurning(entry(&session.table, id)?),
                    ScriptDo::StopTimers { id } => Action::StopTimers(entry(&session.table, id)?),
                    ScriptDo::AnswerQuestion { question, yes } => Action::AnswerLua { id: question, yes },
                    ScriptDo::AnswerBox { question, button, text } => Action::AnswerBox { id: question, button, text },
                    ScriptDo::RunLua { code } => Action::RunConsole(code),
                    ScriptDo::StopLua => Action::CancelConsole,
                    ScriptDo::ClearConsole => Action::ClearConsole,
                    ScriptDo::Study { address, by_bytes } => {
                        Action::StudyCode { address: address.0, by: if by_bytes { By::Bytes } else { By::Address } }
                    }
                    ScriptDo::CancelStudy => Action::CancelStudy,
                })?;
                Reply::Done
            }
            _ => return Err("that is not about scripts".into()),
        })
    }
}

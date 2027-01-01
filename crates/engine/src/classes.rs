//! The classes that a program was built with, as clients see them.

use crate::table::step;
use crate::{Engine, convert, process, scans};
use scry_core::Memory;
use scry_core::metadata::{Class, Framework, How, Metadata, Place, Shape, Type, Use, User};
use scry_core::process::Process;
use scry_core::value::{Style, ValueType};
use scry_protocol::{
    Address, ClassDo, ClassField, ClassHit, ClassMethod, ClassName, ClassProperty, ClassRef, ClassUse, ClassView,
    ClassesView, Reply, Request,
};
use scry_session::{Action, ClassKey, Session};
use scry_table::Place as Position;
use std::sync::Arc;

/// Rows of a search.
const MOST: usize = 500;
/// Shorter texts are in nearly all code.
const SHORTEST: usize = 3;
/// What uses a member, at most.
const MOST_USERS: usize = 1000;

fn name_of(all: &Metadata, class: usize) -> ClassName {
    let class = &all.classes[class];
    ClassName { file: all.assemblies[class.assembly].clone(), name: class.full_name(), generics: class.generics }
}

fn key(name: ClassName) -> ClassKey {
    ClassKey { assembly: name.file, name: name.name, generics: name.generics }
}

fn names(session: &Session) -> Result<Arc<Metadata>, String> {
    let why =
        || session.metadata.error.clone().unwrap_or_else(|| "this program has no classes that can be read".into());
    session.metadata.found.clone().ok_or_else(why)
}

fn find(all: &Metadata, name: &ClassName) -> Result<usize, String> {
    all.class(&name.file, &name.name, name.generics).ok_or_else(|| format!("there is no class {} any more", name.name))
}

fn class_of(kind: &Type) -> Option<usize> {
    match &kind.shape {
        Shape::Object { class, .. } | Shape::Struct { class, .. } => *class,
        Shape::Array(of) => class_of(of),
        _ => None,
    }
}

fn reference(all: &Metadata, kind: &Type) -> ClassRef {
    ClassRef { text: kind.text.clone(), class: class_of(kind).map(|c| name_of(all, c)) }
}

fn how(how: How) -> &'static str {
    match how {
        How::Call => "calls",
        How::New => "makes",
        How::Read => "reads",
        How::Write => "writes",
        How::Lend => "takes the place of",
        How::Text => "text",
    }
}

fn user_name(class: &Class, user: User) -> &str {
    match user {
        User::Method(at) => &class.methods[at].name,
        User::Property(at) => &class.properties[at].name,
    }
}

fn uses(all: &Metadata, used: &[Use]) -> Vec<ClassUse> {
    let one = |used: &Use| ClassUse {
        how: how(used.how).into(),
        text: match used.class {
            Some(class) => format!("{}.{}", all.classes[class].name, used.name),
            None => used.name.clone(),
        },
        class: used.class.map(|class| name_of(all, class)),
    };
    used.iter().map(one).collect()
}

fn hits(all: &Metadata, text: &str, members: bool) -> (usize, Vec<ClassHit>) {
    let hit = |class: usize, member: Option<String>, text: Option<String>| ClassHit {
        class: name_of(all, class),
        kind: all.classes[class].kind.name().into(),
        member,
        text,
    };
    let classes = all.search(text, false);
    let mut count = classes.len();
    let mut rows: Vec<ClassHit> = classes.into_iter().take(MOST).map(|(class, _)| hit(class, None, None)).collect();
    if !members || text.trim().is_empty() {
        return (count, rows);
    }
    let fields = all.search(text, true);
    let methods = all.search_methods(text);
    let texts = if text.trim().chars().count() < SHORTEST { Vec::new() } else { all.search_texts(text) };
    count += fields.len() + methods.len() + texts.len();
    let field = |(class, field): (usize, Option<usize>)| {
        hit(class, field.map(|f| all.classes[class].fields[f].name.clone()), None)
    };
    rows.extend(fields.into_iter().take(MOST).map(field));
    rows.extend(
        methods
            .into_iter()
            .take(MOST)
            .map(|(c, m)| hit(c, Some(format!("{}()", all.classes[c].methods[m].name)), None)),
    );
    rows.extend(texts.into_iter().take(MOST).map(|(class, user, at)| {
        let of = &all.classes[class];
        let used = match user {
            User::Method(m) => &of.methods[m].uses,
            User::Property(p) => &of.properties[p].uses,
        };
        hit(class, Some(user_name(of, user).into()), used.get(at).map(|u| u.name.clone()))
    }));
    rows.truncate(MOST);
    (count, rows)
}

/// How a field of this type is read.
fn read_as(process: &Process, kind: &Type) -> Option<ValueType> {
    match kind.shape {
        Shape::Number(number) => Some(ValueType::number(number)),
        Shape::Object { .. } | Shape::Array(_) | Shape::Pointer | Shape::Text => {
            Some(ValueType::Pointer { size: process.pointer_size() })
        }
        _ => None,
    }
}

fn value(process: &Process, kind: &Type, at: u64) -> Option<String> {
    let read = read_as(process, kind)?;
    let bytes = process.read_vec(at, read.size())?;
    Some(read.format(&bytes, Style::default()))
}

fn add_entry(session: &mut Session, class: &ClassName, field: &str) -> Result<(), String> {
    let (process, all) = (process(session)?, names(session)?);
    let index = find(&all, class)?;
    let levels = all.look(&*process, index);
    let member = levels.iter().flat_map(|level| &level.fields).find(|m| m.field.name == field);
    let member = member.ok_or_else(|| format!("{} has no field {field}", class.name))?;
    let Place::Address(at) = member.place else {
        return Err(format!("{field} has no address of its own"));
    };
    let read = read_as(&process, &member.kind).ok_or_else(|| format!("an entry cannot show a {}", member.kind.text))?;
    let way = all.address_text(&*process, index, field, at).unwrap_or_else(|| format!("{at:X}"));
    step(session, |session| {
        let entry = scans::add(session, &way, &[], Position::Inside(None))?;
        let mut change = session.entry_change(entry);
        change.description = field.into();
        convert::set_format(&mut change, convert::from_core(read, Style::default()), 0);
        session.apply(Action::EditEntry { entry, change: Box::new(change) })
    })
}

fn details(session: &Session, class: &ClassName) -> Result<ClassView, String> {
    let (process, all) = (process(session)?, names(session)?);
    let index = find(&all, class)?;
    let of = &all.classes[index];
    let parents =
        all.parents(index).into_iter().map(|(text, class)| ClassRef { text, class: class.map(|c| name_of(&all, c)) });
    let children = all.classes.iter().enumerate().filter(|(_, c)| c.parent.as_ref().and_then(class_of) == Some(index));
    let children = children.take(MOST).map(|(at, c)| ClassRef { text: c.name.clone(), class: Some(name_of(&all, at)) });
    let mut fields = Vec::new();
    // As `look` goes through them: this one, then what it is made from.
    let mut owners = vec![index];
    owners.extend(all.parents(index).into_iter().filter_map(|(_, class)| class));
    for (depth, level) in all.look(&*process, index).into_iter().enumerate() {
        for member in &level.fields {
            let mut row = ClassField {
                name: member.field.name.clone(),
                kind: reference(&all, &member.kind),
                of: level.class.name.clone(),
                owner: name_of(&all, owners[depth]),
                offset: None,
                address: None,
                way: None,
                value: None,
                note: None,
            };
            match member.place {
                Place::Offset(at) => row.offset = Some(format!("{at:X}")),
                Place::Address(at) => {
                    row.address = Some(Address(at));
                    row.way = all.address_text(&*process, index, &member.field.name, at);
                    row.value = value(&process, &member.kind, at);
                }
                Place::Constant => {
                    row.note = Some("constant".into());
                    row.value = member.field.value.clone();
                }
                Place::PerThread => row.note = Some("one for each thread".into()),
                Place::Unknown => row.note = Some("the program has not used it yet".into()),
            }
            fields.push(row);
        }
    }
    let property = |p: &scry_core::metadata::Property| ClassProperty {
        name: p.name.clone(),
        kind: p.kind.text.clone(),
        access: match (p.gets, p.sets) {
            (true, true) => "get, set",
            (true, false) => "get",
            _ => "set",
        }
        .into(),
        uses: uses(&all, &p.uses),
    };
    let method = |(at, m): (usize, &scry_core::metadata::Method)| {
        let args: Vec<String> = m.args.iter().map(|(kind, name)| format!("{} {name}", kind.text)).collect();
        let is_static = if m.is_static { "static " } else { "" };
        ClassMethod {
            id: m.token,
            name: m.name.clone(),
            signature: format!("{is_static}{} {}({})", m.returns.text, m.name, args.join(", ")),
            address: session.metadata.compiled.start(index, m.token).map(Address),
            no_code: all.why_no_code(index, at).map(String::from),
            uses: uses(&all, &m.uses),
        }
    };
    Ok(ClassView {
        class: name_of(&all, index),
        type_name: of.name.clone(),
        kind: of.kind.name().into(),
        parents: parents.collect(),
        interfaces: of.interfaces.iter().map(|i| reference(&all, i)).collect(),
        children: children.collect(),
        fields,
        properties: of.properties.iter().map(property).collect(),
        methods: of.methods.iter().enumerate().map(method).collect(),
    })
}

impl Engine {
    pub(crate) fn class_request(&self, request: Request) -> Result<Reply, String> {
        let mut session = self.session();
        let session = &mut *session;
        match request {
            Request::Classes { text, members } => {
                let names = &session.metadata;
                let mut view = ClassesView {
                    title: if names.is_there() { names.title() } else { String::new() },
                    reading: names.is_reading(),
                    problem: names.error.clone().map(crate::sentence),
                    compiles: names.framework.is_some_and(Framework::compiles),
                    collector: names.has_collector(),
                    accepted: session.knows_collector_risks(),
                    ..ClassesView::default()
                };
                if let Some(all) = names.found.clone() {
                    view.total = all.classes.len();
                    (view.count, view.rows) = hits(&all, &text, members);
                }
                Ok(Reply::Classes(view))
            }
            Request::ClassDetails { class } => details(session, &class).map(Reply::ClassDetails),
            Request::ClassUsers { class, member } => {
                let all = names(session)?;
                let users = all.users(find(&all, &class)?, member.trim_end_matches("()"));
                let row = |(at, user, used): &(usize, User, How)| ClassUse {
                    how: how(*used).into(),
                    text: format!("{}.{}", all.classes[*at].name, user_name(&all.classes[*at], *user)),
                    class: Some(name_of(&all, *at)),
                };
                Ok(Reply::ClassUsers(users.iter().take(MOST_USERS).map(row).collect()))
            }
            Request::Class(what) => {
                let may = |session: &Session, accepted: bool| {
                    if accepted || session.knows_collector_risks() {
                        Ok(())
                    } else {
                        Err("say first that an anti-cheat may notice code in the program".to_string())
                    }
                };
                match what {
                    ClassDo::Read => session.apply(Action::ReadMetadata)?,
                    ClassDo::AddEntry { class, field } => add_entry(session, &class, &field)?,
                    ClassDo::AddType { class } => session.apply(Action::AddClass(key(class)))?,
                    ClassDo::AttachCollector { accepted } => {
                        may(session, accepted)?;
                        if accepted {
                            session.apply(Action::AcceptCollector)?;
                        }
                        session.apply(Action::AttachCollector)?;
                    }
                    ClassDo::DetachCollector => session.apply(Action::DetachCollector)?,
                    ClassDo::Compile { class, method } => {
                        may(session, false)?;
                        session.apply(Action::Compile { class: key(class), token: method })?;
                    }
                }
                Ok(Reply::Done)
            }
            _ => Err("that is not about classes".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scry_core::metadata::mono;

    #[path = "../../../../core/tests/made_up/mono.rs"]
    #[allow(dead_code)]
    mod made_up;

    #[test]
    fn a_static_field_becomes_an_entry() {
        let engine = Engine::start_in(None);
        let game = made_up::Game::new(None, true);
        {
            let mut session = engine.session();
            session.apply(Action::Attach(std::process::id())).unwrap();
            let process = process(&session).unwrap();
            let found = mono::read(&*process, &game.modules, game.word, &Default::default()).unwrap();
            session.metadata.found = Some(Arc::new(found));
        }
        let class = ClassName { file: "Assembly-CSharp".into(), name: "Game.Player".into(), generics: 0 };
        let ask = |what| engine.handle(Request::Class(what));
        let add = |field: &str| ask(ClassDo::AddEntry { class: class.clone(), field: field.into() });
        add("gold").unwrap();
        // One of a parent, and one that each object has for itself.
        add("alive").unwrap();
        assert!(add("hp").unwrap_err().contains("no address of its own"));
        let mut session = engine.session();
        let entries = session.table.all_entries();
        let of = |n: usize| session.table.description(entries[n]);
        assert_eq!((entries.len(), of(0), of(1)), (2, "gold".into(), "alive".into()));
        assert_eq!(session.address(entries[0]), Ok(session.eval("Player.gold").unwrap()));
    }
}

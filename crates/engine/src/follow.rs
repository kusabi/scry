//! An object and those that its fields lead to, for the views that show several.

use crate::Own;
use crate::objects::{Column, all_spots, line_of, size_of_type};
use scry_protocol::{Address, Follow, ObjectNode, WayLine};
use scry_session::Session;
use scry_table::Field;
use std::collections::HashMap;

/// So many objects are read at most, and so much of each.
const MOST_OBJECTS: usize = 150;
const MOST_BYTES: usize = 0x4000;
const MOST_LEVELS: usize = 8;

/// The same as `placeWay` of the UI.
fn place_way(way: &str, offset: i64) -> String {
    match offset {
        0 => way.to_string(),
        1.. => format!("{way}+{offset:X}"),
        _ => format!("{way}-{:X}", offset.unsigned_abs()),
    }
}

fn fields_of(session: &Session, name: &str) -> Option<Vec<Field>> {
    session.find_structure(name).map(|structure| session.table.fields(structure))
}

/// Nearest first.
pub fn follow(own: &mut Own, session: &mut Session, wish: &Follow) -> Result<Vec<ObjectNode>, String> {
    let way = wish.way.trim();
    fields_of(session, &wish.type_name).ok_or("the table has no such type")?;
    let (address, problem) = match (way, &session.process) {
        ("", _) | (_, None) => (None, None),
        _ => match session.eval(way) {
            Ok(at) => (Some(at), None),
            Err(why) => (None, Some(crate::sentence(why))),
        },
    };
    let process = session.process.clone();
    if let Some(process) = &process {
        own.places.refresh(session, process);
    }
    let pointer_size = process.as_ref().map_or(8, |p| p.pointer_size());
    let node = |way: String, type_name: String, address: Option<u64>, level| ObjectNode {
        way,
        type_name,
        address: address.map(Address),
        problem: None,
        level,
        lines: Vec::new(),
    };
    let mut nodes = vec![ObjectNode { problem, ..node(way.into(), wish.type_name.clone(), address, 0) }];
    let mut known = HashMap::from([((address, wish.type_name.clone()), 0)]);
    let mut from = 0;
    while let Some(ObjectNode { way, type_name, address, level, .. }) = nodes.get(from).cloned() {
        let fields = fields_of(session, &type_name).unwrap_or_default();
        let size = size_of_type(session, &type_name, 0).unwrap_or(0).clamp(8, MOST_BYTES);
        let column = process.as_ref().zip(address).and_then(|(process, at)| Column::read(process, at.0, size));
        if let (None, Some(at)) = (&column, address) {
            nodes[from].problem = Some(crate::sentence(format!("{:X} cannot be read", at.0)));
        }
        let columns = [column];
        let mut lines = Vec::new();
        for spot in all_spots(session, &fields, pointer_size) {
            let line = line_of(session, &own.places, spot, &columns);
            let way = place_way(&way, line.offset);
            let to = match line.kind.as_str() {
                "Pointer" => line.leads.map(|to| to.0),
                _ => address.map(|at| at.0.wrapping_add_signed(line.offset)),
            };
            let child = line.type_name.clone().zip(to).filter(|_| columns[0].is_some());
            let child = child.filter(|(name, _)| fields_of(session, name).is_some_and(|fields| !fields.is_empty()));
            let leads = child.is_some();
            let is_on = wish.turned.get(&way).copied().unwrap_or(level < wish.levels.min(MOST_LEVELS));
            let to = child.filter(|_| is_on).and_then(|(name, to)| {
                let key = (Some(to), name.clone());
                if let Some(there) = known.get(&key).filter(|_| wish.once) {
                    return Some(*there);
                }
                if nodes.len() >= MOST_OBJECTS {
                    return None;
                }
                let inside = if line.kind == "Pointer" { format!("[{way}]") } else { way.clone() };
                nodes.push(node(inside, name, Some(to), level + 1));
                known.insert(key, nodes.len() - 1);
                Some(nodes.len() - 1)
            });
            lines.push(WayLine { line, way, leads, to });
        }
        nodes[from].lines = lines;
        from += 1;
    }
    Ok(nodes)
}

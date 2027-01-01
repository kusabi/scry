use scry_table::{Place, Table, TableText, copy_entries};
use std::path::{Path, PathBuf};

fn tables(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            tables(&path, out);
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ct")) {
            out.push(path);
        }
    }
}

/// Our own sample, and all tables in the folder `SCRY_TABLES` when that is set. They are only ever read here.
fn real_tables() -> Vec<PathBuf> {
    let mut found = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/sample.CT")];
    if let Some(dir) = std::env::var_os("SCRY_TABLES") {
        tables(Path::new(&dir), &mut found);
        assert!(found.len() > 1, "no tables in SCRY_TABLES");
    }
    found
}

#[test]
fn real_tables_come_back_byte_for_byte() {
    let found = real_tables();
    for path in &found {
        let source = std::fs::read_to_string(path).unwrap();
        let table = Table::load(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(table.to_xml() == source, "{} changed", path.display());
    }
    println!("{} tables", found.len());
}

#[test]
fn an_edit_changes_only_its_own_lines() {
    for path in real_tables() {
        let source = std::fs::read_to_string(&path).unwrap();
        let mut table = Table::load(&path).unwrap();
        // Adding and then removing leaves no trace.
        let had_holder = table.doc().child(table.doc().root(), "CheatEntries").is_some();
        let added = table.edit(|e| e.add_entry(Place::Inside(None), "new"));
        table.edit(|e| e.remove_entry(added));
        if had_holder {
            assert!(table.to_xml() == source, "{}: add and remove left a trace", path.display());
        }
        let Some(&first) = table.entries(None).first() else { continue };
        table.edit(|e| e.set_description(first, "renamed <&> \"it\""));
        assert_eq!(table.description(first), "renamed <&> \"it\"");
        let new = table.to_xml();
        let changed = source.lines().zip(new.lines()).filter(|(a, b)| a != b).count();
        assert_eq!(source.lines().count(), new.lines().count(), "{}", path.display());
        assert_eq!(changed, 1, "{}", path.display());
        table.undo();
        assert!(table.to_xml() == source);
    }
}

#[test]
fn moving_there_and_back_leaves_no_trace() {
    for path in real_tables() {
        let mut table = Table::load(&path).unwrap();
        let source = table.to_xml();
        let top = table.entries(None);
        if top.len() < 3 {
            continue;
        }
        table.edit(|e| assert!(e.move_entry(top[0], Place::Inside(Some(top[1])))));
        assert_eq!(table.parent_entry(top[0]), Some(top[1]));
        assert!(Table::parse(&table.to_xml()).is_ok());
        table.edit(|e| assert!(!e.move_entry(top[1], Place::Inside(Some(top[0])))));
        table.edit(|e| assert!(e.move_entry(top[0], Place::Before(top[1]))));
        assert!(table.to_xml() == source, "{}", path.display());
    }
}

const SMALL: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<CheatTable CheatEngineTableVersion=\"52\">\r\n  <CheatEntries>\r\n    <CheatEntry>\r\n      <ID>4</ID>\r\n      <Description>\"HP\"</Description>\r\n      <Color>0000FF</Color>\r\n      <VariableType>4 Bytes</VariableType>\r\n      <Address>\"a.exe\"+10</Address>\r\n    </CheatEntry>\r\n  </CheatEntries>\r\n  <Unknown a='x\"y' b=\"1\">kept</Unknown>\r\n</CheatTable>\r\n";

#[test]
fn values_go_where_cheat_engine_puts_them() {
    let mut t = Table::parse(SMALL).unwrap();
    let hp = t.entries(None)[0];
    assert_eq!(t.color(hp), Some([255, 0, 0]));
    t.edit(|e| {
        e.set_flag(hp, "ShowAsHex", true);
        e.set_offsets(hp, &["18".into(), "0".into()]);
    });
    let xml = t.to_xml();
    assert!(xml.contains("\"HP\"</Description>\r\n      <ShowAsHex>1</ShowAsHex>\r\n      <Color>"), "{xml}");
    assert!(
        xml.contains("+10</Address>\r\n      <Offsets>\r\n        <Offset>18</Offset>\r\n        <Offset>0</Offset>\r\n      </Offsets>\r\n    </CheatEntry>"),
        "{xml}"
    );
    t.edit(|e| {
        e.set_flag(hp, "ShowAsHex", false);
        e.set_offsets(hp, &[]);
    });
    assert_eq!(t.to_xml(), SMALL);
}

#[test]
fn copy_and_paste_gives_free_ids() {
    let mut t = Table::parse(SMALL).unwrap();
    let hp = t.entries(None)[0];
    let clip = Table::parse(&copy_entries(&t, &[hp])).unwrap();
    let new = t.edit(|e| e.paste(&clip, Place::Inside(Some(hp))));
    assert_eq!(t.id(new[0]), Some(5));
    assert_eq!(t.parent_entry(new[0]), Some(hp));
    assert!(t.to_xml().contains("\r\n          <ID>5</ID>"));
}

#[test]
fn structures_and_comments() {
    let mut t = Table::default();
    let (a, _) = t.edit(|e| {
        let a = e.add_structure("A");
        let b = e.add_structure("B");
        let f = e.add_field(b, 8, "Pointer", 8, "link");
        e.set_attr(f, "ChildStruct", Some("A"));
        e.add_field(b, 0, "4 Bytes", 4, "x < \"y\"");
        (a, b)
    });
    t.edit(|e| e.rename_structure(a, "C"));
    let t2 = Table::parse(&t.to_xml()).unwrap();
    let fields = t2.fields(t2.structures()[1].0);
    assert_eq!((fields[0].offset, fields[0].description.as_str()), (0, "x < \"y\""));
    assert_eq!(fields[1].child.as_deref(), Some("C"));
    let before = t.to_xml();
    t.edit(|e| e.set_comment(None, "a.exe+10", "", "int F()\nnotes"));
    let c = t.comments().remove(0);
    assert_eq!((c.header.as_str(), c.comment.as_str()), ("int F()\nnotes", ""));
    t.edit(|e| e.set_comment(Some(c.node), &c.address, "", ""));
    assert_eq!(t.to_xml(), before);
}

#[test]
fn the_tables_lua_script_and_comments_round_trip() {
    for path in real_tables() {
        let source = std::fs::read_to_string(&path).unwrap();
        let mut t = Table::load(&path).unwrap();
        for part in [TableText::Comments, TableText::LuaScript] {
            let old = t.text_of(part);
            assert!(!t.changes_text(part, &old), "{}", path.display());
            let new = format!("{old}a <b> & \"c\"\n\n\td\n");
            t.edit(|e| e.set_text_of(part, &new));
            assert_eq!(Table::parse(&t.to_xml()).unwrap().text_of(part), new, "{}", path.display());
            // Back by hand, where the text ended as the original ends it, and by undo in any case.
            if old.ends_with('\n') && !old.trim().is_empty() {
                t.edit(|e| e.set_text_of(part, &old));
                assert!(t.to_xml() == source, "{}: setting it back left a trace", path.display());
                t.undo();
            }
            t.undo();
            assert!(t.to_xml() == source, "{}", path.display());
        }
    }
}

#[test]
fn a_text_of_the_table_is_written_as_cheat_engine_writes_it() {
    let mut t = Table::parse(SMALL).unwrap();
    assert!(!t.changes_text(TableText::LuaScript, "  \n"), "no text is no element");
    t.edit(|e| e.set_text_of(TableText::LuaScript, "x = 1\nprint(x < 2)"));
    t.edit(|e| e.set_text_of(TableText::Comments, "read me"));
    let xml = t.to_xml();
    let both = "  <Comments>read me\r\n</Comments>\r\n  \
                <LuaScript>x = 1\r\nprint(x &lt; 2)\r\n</LuaScript>\r\n";
    assert!(xml.contains(both), "{xml}");
    t.edit(|e| {
        e.set_text_of(TableText::LuaScript, "");
        e.set_text_of(TableText::Comments, "");
    });
    assert_eq!(t.to_xml(), SMALL);
}

#[test]
fn undo_knows_what_is_saved() {
    let mut t = Table::parse(SMALL).unwrap();
    assert!(!t.is_changed());
    let hp = t.entries(None)[0];
    t.edit(|e| e.set_description(hp, "a"));
    assert!(t.is_changed());
    t.undo();
    assert!(!t.is_changed());
    t.edit(|e| e.set_description(hp, "b"));
    assert!(t.is_changed());
}

#[test]
fn broken_files_are_refused() {
    for bad in ["", "hello", "<CheatTable>", "<CheatTable></X>", "<a/>", "<CheatTable/><CheatTable/>", "<CheatTable"] {
        assert!(Table::parse(bad).is_err(), "{bad:?}");
    }
}

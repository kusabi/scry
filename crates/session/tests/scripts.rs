use scry_core::Memory;
use scry_core::address::Context;
use scry_core::asm::{assemble, literal};
use scry_core::script::{Section, instructions};
use scry_table::Table;
use std::collections::BTreeMap;

/// Every instruction in the scripts of our sample, and of the tables in the folder `SCRY_TABLES` when that is set
/// (one folder for each game). Names count as some place nearby.
#[test]
fn instructions_in_our_tables_are_known() {
    let mut files = vec![concat!(env!("CARGO_MANIFEST_DIR"), "/../table/tests/sample.CT").into()];
    if let Some(tables) = std::env::var_os("SCRY_TABLES") {
        let games = std::fs::read_dir(tables).expect("SCRY_TABLES is a folder").flatten();
        files.extend(games.filter_map(|g| std::fs::read_dir(g.path()).ok()).flatten().flatten().map(|f| f.path()));
    }
    let (mut known, mut scripts, mut other) = (0, 0, 0);
    let mut unknown = BTreeMap::<String, String>::new();
    for path in files {
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ct")) {
            continue;
        }
        let Ok(table) = Table::load(&path) else { continue };
        for entry in table.all_entries() {
            let Some(text) = table.value(entry, "AssemblerScript") else { continue };
            for section in [Section::Enable, Section::Disable] {
                let Ok(lines) = instructions(&text, section) else {
                    other += 1;
                    continue;
                };
                scripts += 1;
                for line in lines {
                    let both = [(true, 0x140001000), (false, 0x401000)]
                        .map(|(is_64, base)| assemble(&line, base, is_64, 0, &|t| value(t, base)));
                    match both {
                        [Err(e), Err(_)] => _ = unknown.insert(e, path.file_name().unwrap().display().to_string()),
                        _ => known += 1,
                    }
                }
            }
        }
    }
    println!("{known} known in {scripts} sections, {other} sections need Lua or C");
    for (error, file) in &unknown {
        println!("{file}: {error}");
    }
    assert!(known >= 8, "the sample was not read");
    // What is left mixes registers of different sizes, or puts a number where it does not fit.
    assert!(unknown.len() <= 6, "{} are unknown", unknown.len());
}

/// What an expression could be worth, with every name near the code.
fn value(text: &str, base: u64) -> Result<u64, String> {
    struct Zeros;
    impl Memory for Zeros {
        fn read(&self, _: u64, buffer: &mut [u8]) -> bool {
            buffer.fill(0);
            true
        }
    }
    let context = Context { memory: &Zeros, modules: &[], pointer_size: 8, symbol: &|_| Some(base + 0x1000) };
    literal(text).unwrap_or_else(|| context.eval(text))
}

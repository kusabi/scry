//! Writes the types for TypeScript: `just types`. With `check` it only says if they are old.
//!
//! Four files, as one would be too long to read: `protocol.ts` has what is asked and the values,
//! `protocolStatus.ts` what comes back to look at, and `protocolCode.ts` what comes back about
//! code, registers and the stack. `protocolTools.ts` has the rest: scripts, pointers, objects. The first exports the others.

use scry_protocol::*;
use ts_rs::{Config, TS};

const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/desktop/src/");

fn of<T: TS>(config: &Config) -> String {
    let docs = T::docs().unwrap_or_default();
    format!("\n{docs}export {}\n", T::decl(config))
}

/// Writes a file, or says if it is old.
fn put(name: &str, text: &str, check: bool) -> std::io::Result<bool> {
    let file = format!("{FOLDER}{name}");
    if !check {
        std::fs::write(file, text)?;
        return Ok(true);
    }
    let old = std::fs::read_to_string(file).unwrap_or_default();
    let same = old.replace("\r\n", "\n") == text;
    if !same {
        eprintln!("apps/desktop/src/{name} is out of date: run `just types`");
    }
    Ok(same)
}

fn main() -> std::io::Result<()> {
    // Ids and counts stay far below what a JavaScript number holds. Addresses are text.
    let config = &Config::new().with_large_int("number");
    // A new type goes in one of these lists.
    let asked = [
        of::<Request>(config),
        of::<Reply>(config),
        of::<Rows>(config),
        of::<PathView>(config),
        of::<Test>(config),
        of::<Scope>(config),
        of::<Choice>(config),
        of::<Compare>(config),
        of::<Access>(config),
        of::<BreakKind>(config),
        of::<StepKind>(config),
        of::<CodeFind>(config),
        of::<Edit>(config),
        of::<GroupEdit>(config),
        of::<Address>(config),
        of::<ValueType>(config),
        of::<Notation>(config),
        of::<Style>(config),
        of::<ProcessInfo>(config),
    ];
    let shown = [
        of::<Status>(config),
        of::<ProcessState>(config),
        of::<DebuggerState>(config),
        of::<ScanState>(config),
        of::<TableState>(config),
        of::<HitRow>(config),
        of::<ModuleRow>(config),
        of::<RegionRow>(config),
        of::<EntryRow>(config),
        of::<GroupRow>(config),
        of::<GroupState>(config),
        of::<Failure>(config),
        of::<WatchRow>(config),
        of::<BreakpointRow>(config),
        of::<PausedRow>(config),
        of::<TouchRow>(config),
        of::<MessageRow>(config),
    ];
    let code = [
        of::<CodeLine>(config),
        of::<CodeToken>(config),
        of::<TokenKind>(config),
        of::<PatchRow>(config),
        of::<FunctionRef>(config),
        of::<TargetRef>(config),
        of::<Replacement>(config),
        of::<RegistersView>(config),
        of::<RegisterRow>(config),
        of::<FlagRow>(config),
        of::<FrameRow>(config),
        of::<ValueHint>(config),
        of::<HintKind>(config),
        of::<StackWord>(config),
        of::<TouchView>(config),
        of::<OperandRow>(config),
        of::<ReachedRow>(config),
        of::<Collected>(config),
        of::<CodeSearchState>(config),
        of::<CodeHit>(config),
        of::<FoundText>(config),
    ];
    let tools = [
        of::<TextOf>(config),
        of::<ScriptDo>(config),
        of::<CheckView>(config),
        of::<ConsoleView>(config),
        of::<ConsoleLine>(config),
        of::<ConsoleKind>(config),
        of::<StudyView>(config),
        of::<WrittenScript>(config),
        of::<QuestionView>(config),
        of::<CodePart>(config),
        of::<BoxView>(config),
        of::<BoxButton>(config),
        of::<PointerDo>(config),
        of::<PointerSettings>(config),
        of::<PointerStarts>(config),
        of::<PointerAim>(config),
        of::<PointerWish>(config),
        of::<PointerSort>(config),
        of::<PointersView>(config),
        of::<PointerRow>(config),
        of::<ObjectDo>(config),
        of::<FieldEdit>(config),
        of::<GlobalEdit>(config),
        of::<KnownView>(config),
        of::<FieldKind>(config),
        of::<TypeRow>(config),
        of::<GlobalRow>(config),
        of::<SuggestedRow>(config),
        of::<SuggestedView>(config),
        of::<ObjectView>(config),
        of::<ObjectColumn>(config),
        of::<ObjectLine>(config),
        of::<Follow>(config),
        of::<ObjectNode>(config),
        of::<WayLine>(config),
        of::<FindValue>(config),
        of::<ValuePath>(config),
        of::<FunctionRow>(config),
        of::<ConnectionsView>(config),
        of::<ConnectionRow>(config),
        of::<ClassName>(config),
        of::<ClassDo>(config),
        of::<ClassesView>(config),
        of::<ClassHit>(config),
        of::<ClassView>(config),
        of::<ClassRef>(config),
        of::<ClassField>(config),
        of::<ClassProperty>(config),
        of::<ClassMethod>(config),
        of::<ClassUse>(config),
        of::<TraceDo>(config),
        of::<TraceWish>(config),
        of::<TraceView>(config),
        of::<TraceRow>(config),
        of::<OptionDo>(config),
        of::<LuaRule>(config),
        of::<AiLevel>(config),
        of::<OptionsView>(config),
        of::<GameKeyRow>(config),
        of::<KeyName>(config),
        of::<AiView>(config),
        of::<DeedRow>(config),
        of::<HotkeyRow>(config),
        of::<EntryKeys>(config),
        of::<HotkeyAction>(config),
        of::<NamedValue>(config),
        of::<RecoveryRow>(config),
        of::<SpeedView>(config),
        of::<ChangedView>(config),
        of::<ChangedRow>(config),
    ];
    let head = "// Made from crates/protocol by `just types`. Do not edit.\n";
    let uses_shown = "import type { ChangedView, CheckView, ClassDo, ClassName, ClassUse, ClassView, ClassesView, ConnectionsView, ConsoleView, EntryKeys, FindValue, Follow, FunctionRow, HotkeyRow, KnownView, NamedValue, ObjectDo, ObjectNode, ObjectView, OptionDo, OptionsView, PointerDo, PointersView, ScriptDo, StudyView, SuggestedView, TextOf, TraceDo, TraceView, ValuePath } from \"./protocolTools\";\nimport type { Failure, HitRow, MessageRow, ModuleRow, RegionRow, Status } from \"./protocolStatus\";\nimport type { CodeHit, CodeLine, FrameRow, ReachedRow, RegistersView, Replacement, StackWord, TouchView } from \"./protocolCode\";\nexport * from \"./protocolStatus\";\nexport * from \"./protocolCode\";\nexport * from \"./protocolTools\";\n";
    let uses_tools =
        "import type { Address, ValueType } from \"./protocol\";\nimport type { CodeToken } from \"./protocolCode\";\n";
    let uses_asked = "import type { BoxView, QuestionView, RecoveryRow, SpeedView } from \"./protocolTools\";\nimport type { Access, Address, BreakKind, Notation, Style, ValueType } from \"./protocol\";\nimport type { CodeLine, CodeSearchState, Collected, PatchRow } from \"./protocolCode\";\n";
    let uses_code = "import type { Address } from \"./protocol\";\n";
    let check = std::env::args().any(|a| a == "check");
    let first = put("protocol.ts", &(head.to_string() + uses_shown + &asked.concat()), check)?;
    let second = put("protocolStatus.ts", &(head.to_string() + uses_asked + &shown.concat()), check)?;
    let third = put("protocolCode.ts", &(head.to_string() + uses_code + &code.concat()), check)?;
    let fourth = put("protocolTools.ts", &(head.to_string() + uses_tools + &tools.concat()), check)?;
    if !(first && second && third && fourth) {
        std::process::exit(1);
    }
    Ok(())
}

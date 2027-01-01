//! Lua functions that only tell: about the program, its modules and code, and about keys and controllers.
//!
//! Nothing here opens a file or a program. A module of the program says its version, and decided by the human: any
//! program's process id can be asked for by its name.

use crate::lua::table_script::World;
use crate::lua::write::change;
use mlua::{Lua, MultiValue, Table, Value};
use scry_core::Memory;
use scry_core::address::{module_at, module_named};
use scry_core::code::Disassembler;
use scry_core::keys;
use scry_core::process::{self, Module, file_version};

/// The version of the original that tables are told, so that they do not turn away. A choice of the AI.
const CE_VERSION: f64 = 7.5;

fn world(lua: &Lua) -> mlua::Result<mlua::AppDataRef<'_, World>> {
    lua.app_data_ref::<World>().ok_or_else(|| mlua::Error::runtime("not ready"))
}

fn module(lua: &Lua, name: &str) -> mlua::Result<Option<Module>> {
    let w = world(lua)?;
    let Some(process) = &w.process else { return Ok(None) };
    Ok(module_named(&w.modules, &process.name, name).cloned())
}

pub(crate) fn setup(lua: &Lua) -> mlua::Result<()> {
    let globals = lua.globals();

    // A stand-in: it opens nothing and attaches to nothing, and only says whether Scry has this one.
    let open = |lua: &Lua, which: Value| {
        let w = world(lua)?;
        Ok(w.process.as_ref().is_some_and(|process| match &which {
            Value::Integer(pid) => *pid == i64::from(process.pid),
            Value::String(name) => name.to_string_lossy().eq_ignore_ascii_case(&process.name),
            _ => false,
        }))
    };
    globals.set("openProcess", lua.create_function(open)?)?;

    // Tables ask this to stay away while an anti-cheat runs, so the answer is the true one.
    let pid_of = |lua: &Lua, name: String| {
        let own = change(lua, |w| {
            w.on_time()?;
            Ok(w.process.as_ref().filter(|p| p.name.eq_ignore_ascii_case(&name)).map(|p| p.pid))
        })?;
        if own.is_some() {
            return Ok(own);
        }
        let all = process::list().map_err(|e| mlua::Error::runtime(format!("cannot list the programs: {e}")))?;
        Ok(all.into_iter().find(|p| p.name.eq_ignore_ascii_case(&name)).map(|p| p.pid))
    };
    globals.set("getProcessIDFromProcessName", lua.create_function(pid_of)?)?;

    // Of the program that Scry has only: others stay closed.
    let modules = |lua: &Lua, pid: Option<i64>| {
        let (modules, is_64) = {
            let w = world(lua)?;
            let Some(process) = &w.process else { return lua.create_table() };
            if pid.is_some_and(|pid| pid != i64::from(process.pid)) {
                return lua.create_table();
            }
            (w.modules.clone(), process.is_64)
        };
        let all = lua.create_table()?;
        for m in modules.iter() {
            let one = lua.create_table()?;
            one.set("Name", m.name.as_str())?;
            one.set("Address", m.base as i64)?;
            one.set("Size", m.size as i64)?;
            one.set("Is64Bit", is_64)?;
            one.set("PathToFile", m.path.as_str())?;
            all.push(one)?;
        }
        Ok(all)
    };
    globals.set("enumModules", lua.create_function(modules)?)?;

    let size = |lua: &Lua, name: String| Ok(module(lua, &name)?.map(|m| m.size as i64));
    globals.set("getModuleSize", lua.create_function(size)?)?;

    // Only of a file that the program has loaded: no other is looked at.
    let version = |lua: &Lua, path: String| {
        let is_loaded = world(lua)?.modules.iter().any(|m| m.path.eq_ignore_ascii_case(&path));
        let found = is_loaded.then(|| file_version(&path)).flatten();
        let Some(raw) = found else { return Ok(MultiValue::from_vec(vec![Value::Nil])) };
        let parts = lua.create_table()?;
        for (name, shift) in [("major", 48), ("minor", 32), ("release", 16), ("build", 0)] {
            parts.set(name, (raw >> shift & 0xffff) as i64)?;
        }
        Ok(MultiValue::from_vec(vec![Value::Integer(raw as i64), Value::Table(parts)]))
    };
    globals.set("getFileVersion", lua.create_function(version)?)?;

    let inside = |lua: &Lua, at: Value| {
        let w = world(lua)?;
        Ok(w.place(&at).is_some_and(|at| module_at(at, &w.modules).is_some()))
    };
    globals.set("inModule", lua.create_function(inside)?)?;
    let in_system = |lua: &Lua, at: Value| {
        let w = world(lua)?;
        Ok(w.place(&at).and_then(|at| module_at(at, &w.modules)).is_some_and(Module::is_system))
    };
    globals.set("inSystemModule", lua.create_function(in_system)?)?;

    // A name that a script gave, else the module and how far into it, else the number.
    let name_of = |lua: &Lua, at: Value| {
        let w = world(lua)?;
        let Some(at) = w.place(&at) else { return Ok(None) };
        let own = w.block.iter().flat_map(|b| &b.names).find(|n| *n.1 == Some(at)).map(|n| n.0);
        let named = own.or_else(|| w.registered.iter().find(|n| *n.1 == at).map(|n| n.0));
        Ok(Some(match (named, module_at(at, &w.modules)) {
            (Some(name), _) => name.clone(),
            (None, Some(m)) => format!("{}+{:X}", m.name, at - m.base),
            (None, None) => format!("{at:08X}"),
        }))
    };
    globals.set("getNameFromAddress", lua.create_function(name_of)?)?;

    let instruction = |lua: &Lua, at: Value| {
        let w = world(lua)?;
        let (Some(process), Some(at)) = (&w.process, w.place(&at)) else { return Ok(None) };
        let memory: &dyn Memory = &**process;
        let lines = Disassembler::new(process.is_64, w.modules.clone()).lines(memory, at, 1);
        Ok(lines.first().map(|line| line.bytes.len()))
    };
    globals.set("getInstructionSize", lua.create_function(instruction)?)?;

    // As a number, or as the character on it.
    let pressed = |lua: &Lua, key: Value| {
        let code = match &key {
            Value::String(text) => text.as_bytes().first().map(|c| u16::from(c.to_ascii_uppercase())),
            _ => lua.coerce_integer(key.clone())?.and_then(|k| u16::try_from(k).ok()),
        };
        Ok(code.is_some_and(|code| (1..=254).contains(&code) && keys::is_down(code)))
    };
    globals.set("isKeyPressed", lua.create_function(pressed)?)?;

    let pad = |lua: &Lua, number: Option<usize>| -> mlua::Result<Option<Table>> {
        let found = match number {
            Some(n) => keys::pad(n).map(|p| (n, p)),
            None => (0..4).find_map(|n| keys::pad(n).map(|p| (n, p))),
        };
        let Some((number, pad)) = found else { return Ok(None) };
        let state = lua.create_table()?;
        state.set("ControllerID", number)?;
        state.set("PacketNumber", pad.packet)?;
        let buttons = [
            ("DPAD_UP", 0x0001),
            ("DPAD_DOWN", 0x0002),
            ("DPAD_LEFT", 0x0004),
            ("DPAD_RIGHT", 0x0008),
            ("START", 0x0010),
            ("BACK", 0x0020),
            ("LEFT_THUMB", 0x0040),
            ("RIGHT_THUMB", 0x0080),
            ("LEFT_SHOULDER", 0x0100),
            ("RIGHT_SHOULDER", 0x0200),
            ("A", 0x1000),
            ("B", 0x2000),
            ("X", 0x4000),
            ("Y", 0x8000),
        ];
        for (name, bit) in buttons {
            state.set(format!("GAMEPAD_{name}"), pad.buttons & bit != 0)?;
        }
        state.set("LeftTrigger", pad.triggers[0])?;
        state.set("RightTrigger", pad.triggers[1])?;
        for (name, value) in ["ThumbLeftX", "ThumbLeftY", "ThumbRightX", "ThumbRightY"].into_iter().zip(pad.sticks) {
            state.set(name, value)?;
        }
        Ok(Some(state))
    };
    globals.set("getXBox360ControllerState", lua.create_function(pad)?)?;

    // A check is silent.
    let beep = |lua: &Lua, ()| {
        let is_real = change(lua, |w| {
            w.on_time()?;
            Ok(!w.block.as_ref().is_some_and(|b| b.is_check))
        })?;
        if is_real {
            keys::play(&[(800, 120)]);
        }
        Ok(())
    };
    globals.set("beep", lua.create_function(beep)?)?;

    let pointer = |lua: &Lua, ()| Ok(world(lua)?.process.as_ref().map_or(8, |p| p.pointer_size()));
    globals.set("getPointerSize", lua.create_function(pointer)?)?;
    globals.set("getCEVersion", lua.create_function(|_, ()| Ok(CE_VERSION))?)?;
    globals.set("getOperatingSystem", lua.create_function(|_, ()| Ok(0))?)?;
    globals.set("getSystemArchitecture", lua.create_function(|_, ()| Ok(1))?)?;
    let processors = |_: &Lua, ()| Ok(std::thread::available_parallelism().map_or(1, usize::from));
    globals.set("getCPUCount", lua.create_function(processors)?)?;
    for (name, is_so) in [
        ("cheatEngineIs64Bit", true),
        ("targetIsX86", true),
        ("targetIsArm", false),
        ("targetIsAndroid", false),
        ("targetIsRosetta", false),
    ] {
        globals.set(name, lua.create_function(move |_, ()| Ok(is_so))?)?;
    }

    // Two bytes a letter, as Windows has it.
    let wide = |_: &Lua, text: mlua::LuaString| {
        Ok(text.to_string_lossy().encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>())
    };
    globals.set("wideStringToByteTable", lua.create_function(wide)?)?;
    let narrow = |_: &Lua, (bytes, from): (Vec<i64>, Option<usize>)| {
        let bytes = bytes.get(from.unwrap_or(1).saturating_sub(1)..).unwrap_or_default();
        let units = bytes.as_chunks().0.iter().map(|[low, high]| u16::from_le_bytes([*low as u8, *high as u8]));
        Ok(char::decode_utf16(units).map(|c| c.unwrap_or('?')).collect::<String>())
    };
    globals.set("byteTableToWideString", lua.create_function(narrow)?)?;
    Ok(())
}

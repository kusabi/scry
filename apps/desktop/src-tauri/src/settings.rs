//! The settings file, `settings.json` in the data folder. What is in it is up to the UI: the shell
//! only checks that it is JSON, keeps it safe and sets a damaged one aside.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::State;

/// The same folder the engine keeps its files in. `SCRY_DATA` names another, for tests.
fn data_folder() -> Option<PathBuf> {
    match std::env::var_os("SCRY_DATA") {
        Some(folder) => Some(folder.into()),
        None => std::env::var_os("LOCALAPPDATA").map(|local| PathBuf::from(local).join("Scry")),
    }
}

#[derive(Clone, Default, serde::Serialize)]
pub struct Loaded {
    /// The JSON in the file. Empty if there is none, or it was set aside.
    text: String,
    /// What was wrong with the file when it was read, if anything.
    problem: Option<String>,
}

/// Read once: every window asks, and only the first may set a damaged file aside.
#[derive(Default)]
pub struct Settings {
    loaded: Mutex<Option<Loaded>>,
}

fn read(folder: &Path) -> Loaded {
    let file = folder.join("settings.json");
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Loaded::default(),
        Err(error) => return damaged(&file, error.to_string()),
    };
    match serde_json::from_str::<serde_json::Value>(&text) {
        Ok(serde_json::Value::Object(_)) => Loaded { text, problem: None },
        Ok(_) => damaged(&file, "it is not an object".into()),
        Err(error) => damaged(&file, error.to_string()),
    }
}

/// Renames the file, under a name that is free, and says so.
fn damaged(file: &Path, why: String) -> Loaded {
    let aside = (0..)
        .map(|n| match n {
            0 => file.with_extension("damaged"),
            n => file.with_extension(format!("damaged{n}")),
        })
        .find(|path| !path.exists());
    let moved = aside.as_ref().map(|to| fs::rename(file, to));
    let problem = match (aside, moved) {
        (Some(to), Some(Ok(()))) => {
            format!("The settings file was damaged ({why}). It is kept as {}, and the defaults are used.", to.display())
        }
        _ => format!(
            "The settings file could not be read ({why}), and could not be set aside. \
             It is left as it is, and saving settings is off."
        ),
    };
    Loaded { text: String::new(), problem: Some(problem) }
}

#[tauri::command]
pub fn get_settings(state: State<Settings>) -> Loaded {
    let mut loaded = state.loaded.lock().unwrap_or_else(|e| e.into_inner());
    loaded.get_or_insert_with(|| data_folder().map(|f| read(&f)).unwrap_or_default()).clone()
}

/// Replaces the file, all at once: a crash in between leaves the old one.
#[tauri::command]
pub fn set_settings(state: State<Settings>, text: String) -> Result<(), String> {
    serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&text)
        .map_err(|e| format!("Settings are not valid: {e}"))?;
    let folder = data_folder().ok_or("There is no data folder")?;
    let mut loaded = state.loaded.lock().unwrap_or_else(|e| e.into_inner());
    // Never over a file that could not be set aside.
    if loaded.as_ref().is_some_and(|l| l.problem.as_ref().is_some_and(|p| p.contains("saving settings is off"))) {
        return Err("The damaged settings file could not be set aside".into());
    }
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let temporary = folder.join("settings.json.tmp");
    fs::write(&temporary, &text).map_err(|e| e.to_string())?;
    fs::rename(&temporary, folder.join("settings.json")).map_err(|e| e.to_string())?;
    let problem = loaded.take().and_then(|l| l.problem);
    *loaded = Some(Loaded { text, problem });
    Ok(())
}

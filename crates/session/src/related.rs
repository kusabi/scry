//! Finds the tables that are about a game, to offer them after attaching to it.

use scry_core::process::list;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::SystemTime;

/// Larger files are only looked at by name.
const LARGEST: u64 = 64 << 20;

/// A search that goes on in the background.
pub struct RelatedSearch {
    pub pid: u32,
    result: Receiver<Vec<PathBuf>>,
}

impl RelatedSearch {
    /// `recent` are tables that were used before, the latest first. Theirs are the folders that are searched, and
    /// those beside them, as many people have a folder for each game.
    pub fn start(pid: u32, game: &str, recent: Vec<PathBuf>) -> Self {
        let (sender, result) = channel();
        let game = game.to_string();
        std::thread::spawn(move || {
            let window = list().unwrap_or_default().into_iter().find(|p| p.pid == pid).and_then(|p| p.window);
            let _ = sender.send(related_tables(&game, window.as_deref().unwrap_or(""), &recent));
        });
        RelatedSearch { pid, result }
    }

    /// What it found, once it is done.
    pub fn poll(&self) -> Option<Vec<PathBuf>> {
        match self.result.try_recv() {
            Ok(found) => Some(found),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Vec::new()),
        }
    }
}

/// Tables about the game with this file name and window title, the likeliest first.
pub fn related_tables(game: &str, window: &str, recent: &[PathBuf]) -> Vec<PathBuf> {
    let names = [plain(stem(Path::new(game))), plain(window)];
    let is_game = |name: &str| !name.is_empty() && names.iter().any(|n| n == name);
    let mut found = Vec::new();
    for path in tables(recent) {
        let folder = path.parent().and_then(Path::file_name).map(|n| plain(&n.to_string_lossy()));
        let about = about(&path, game);
        let how = match about {
            _ if is_game(&plain(stem(&path))) => 1,
            _ if folder.is_some_and(|f| is_game(&f)) => 2,
            Some(About::Names) => 3,
            None => continue,
        };
        // What the original saved by itself when it crashed is rarely the one to go on with.
        let is_backup = stem(&path).starts_with("ExceptionAutoSave");
        let used = recent.iter().position(|r| is_same(r, &path)).unwrap_or(usize::MAX);
        let changed = path.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        found.push(((is_backup, used, how, std::cmp::Reverse(changed)), path));
    }
    found.sort();
    found.into_iter().map(|(_, path)| path).collect()
}

/// Windows does not tell capitals apart in paths.
pub fn is_same(a: &Path, b: &Path) -> bool {
    lower(a) == lower(b)
}

fn lower(path: &Path) -> PathBuf {
    path.to_string_lossy().to_lowercase().into()
}

/// All tables in the folders of these, and in the folders beside those.
fn tables(recent: &[PathBuf]) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    for folder in recent.iter().filter_map(|p| p.parent()) {
        folders.push(folder.to_path_buf());
        folders.extend(folder.parent().into_iter().flat_map(entries).filter(|p| p.is_dir()));
    }
    let mut seen = HashSet::new();
    folders.retain(|f| seen.insert(lower(f)));
    let is_table = |p: &PathBuf| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ct")) && p.is_file();
    folders.iter().flat_map(|f| entries(f)).filter(is_table).collect()
}

fn entries(folder: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).collect()
}

fn stem(path: &Path) -> &str {
    path.file_stem().and_then(OsStr::to_str).unwrap_or("")
}

/// Only letters and digits: "Trees Inc" and "trees-inc" are the same game.
fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

#[derive(PartialEq, Debug)]
enum About {
    /// An address, a script or a remark has the game's file name.
    Names,
}

fn about(path: &Path, game: &str) -> Option<About> {
    if game.is_empty() || path.metadata().ok()?.len() > LARGEST {
        return None;
    }
    let mut text = String::from_utf8_lossy(&std::fs::read(path).ok()?).into_owned();
    text.make_ascii_lowercase();
    let game = game.to_ascii_lowercase().replace('&', "&amp;");
    // Not the end of a longer name.
    let is_whole = |at: usize| !text[..at].ends_with(|c: char| c.is_alphanumeric() || "_-.".contains(c));
    text.match_indices(&game).any(|(at, _)| is_whole(at)).then_some(About::Names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_tables_of_a_game() {
        let root = std::env::temp_dir().join(format!("scry-related-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let write = |name: &str, text: &str| {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, format!("<CheatTable>{text}</CheatTable>")).unwrap();
            path
        };
        let names_it = "<Address>\"My&amp;Game.exe\"+10</Address>";
        let other = write("Other/Other.CT", "<Address>\"other.exe\"+10</Address>");
        let by_name = write("Elsewhere/my game.ct", "");
        let by_title = write("Else/The Great Game.CT", "");
        let by_folder = write("The Great Game/v2.CT", "");
        let by_address = write("Some/y.CT", "<Address>\"MY&amp;GAME.exe\"+10</Address>");
        write("Some/longer.CT", "<Address>\"notmy&amp;game.exe\"+10</Address>");
        write("Some/notes.txt", names_it);
        write("Some/deeper/z.CT", names_it);
        let backup = write("Some/ExceptionAutoSave_x.CT", names_it);

        let find = |recent: &[&PathBuf]| {
            let recent: Vec<PathBuf> = recent.iter().map(|p| p.to_path_buf()).collect();
            related_tables("My&Game.exe", "The Great Game", &recent)
        };
        let found = find(&[&other]);
        let mut names = found[..2].to_vec();
        names.sort();
        assert_eq!(names, [by_title.clone(), by_name]);
        assert_eq!(found[2..], [by_folder, by_address.clone(), backup]);
        // The one that was used last goes first, and each is there once.
        let found = find(&[&by_address, &other, &by_title]);
        assert_eq!((found.len(), &found[0], &found[1]), (5, &by_address, &by_title));
        assert!(find(&[]).is_empty());
        assert!(related_tables("???.exe", "", &[other]).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }
}

//! The dialogs of Windows to choose a file. What is in the file is up to the engine.

use tauri::WebviewWindow;
use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{FileOpenDialog, FileSaveDialog, IFileDialog, SIGDN_FILESYSPATH};
use windows::core::{Result, w};

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum What {
    Table,
    /// What a pointer scan found.
    Pointers,
}

/// Shows the dialog on the thread that calls, which COM was started on. None if cancelled.
fn show(owner: HWND, save: bool, what: What) -> Result<Option<String>> {
    let class = if save { &FileSaveDialog } else { &FileOpenDialog };
    let (name, spec, extension) = match what {
        What::Table => (w!("Tables (*.CT)"), w!("*.ct"), w!("CT")),
        What::Pointers => (w!("Pointers (*.pointers)"), w!("*.pointers"), w!("pointers")),
    };
    let filters = [
        COMDLG_FILTERSPEC { pszName: name, pszSpec: spec },
        COMDLG_FILTERSPEC { pszName: w!("All files"), pszSpec: w!("*.*") },
    ];
    // SAFETY: plain calls of COM, with texts that are there for good. The name is freed once.
    unsafe {
        let dialog: IFileDialog = CoCreateInstance(class, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetFileTypes(&filters)?;
        dialog.SetDefaultExtension(extension)?;
        if let Err(error) = dialog.Show(Some(owner)) {
            let cancelled = error.code() == ERROR_CANCELLED.to_hresult();
            return if cancelled { Ok(None) } else { Err(error) };
        }
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = name.to_string();
        CoTaskMemFree(Some(name.0.cast()));
        Ok(path.ok())
    }
}

/// The full path the user chose, to open or to save to. The dialog to save asks before it
/// lets a file be chosen that is there already.
#[tauri::command]
pub async fn choose_file(window: WebviewWindow, save: bool, what: What) -> std::result::Result<Option<String>, String> {
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    // A thread of its own: the dialog needs COM in a mode that no other thread promises.
    let chosen = std::thread::spawn(move || {
        // SAFETY: once on this new thread, and undone before it ends.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let chosen = show(HWND(owner as *mut _), save, what);
            CoUninitialize();
            chosen
        }
    });
    let chosen = tauri::async_runtime::spawn_blocking(move || chosen.join()).await;
    let chosen = chosen.map_err(|e| e.to_string())?;
    let chosen = chosen.map_err(|_| "The file dialog failed".to_string())?;
    chosen.map_err(|e| e.message())
}

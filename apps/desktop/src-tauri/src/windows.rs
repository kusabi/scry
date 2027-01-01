//! Popups. Each is a window of its own, with minimise, maximise and close buttons.
//!
//! All windows load the same page. The label tells it what to show, see src/main.tsx of the UI.

use crate::engine::Engine;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Wry};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{SW_MAXIMIZE, SW_RESTORE, ShowWindow};
use windows::core::BOOL;

/// Why the program is left.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Then {
    Detach,
    Restart,
    Exit,
}

#[derive(Clone, Debug, serde::Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Popup {
    Processes,
    Address,
    Commands,
    About,
    Settings,
    /// The Lua of a script wants to change the program.
    Question,
    /// A script shows or asks something.
    Box,
    /// Warns before code of Scry goes into the program.
    Collector,
    /// Unsaved changes of a Scry that ended without warning.
    Recovery,
    /// Asks before changes to the table are lost, or a file is overwritten.
    Unsaved {
        quitting: bool,
    },
    /// Asks what to do with changed code, before the program is left and `then` is done.
    Detach {
        then: Then,
    },
    /// Hexadecimal. Each address has a window of its own.
    Code {
        address: String,
    },
    /// What the function at an address is called, and notes. Hexadecimal.
    Function {
        address: String,
    },
    /// The base and offsets of one entry of the table.
    Path {
        id: u64,
    },
    /// A global of the table, or a new one.
    Global {
        id: Option<u64>,
    },
    /// One value for these entries of the table.
    Values {
        ids: Vec<u64>,
    },
}

/// The test of the app asks for this, or it would cover what the user does, and take the keyboard.
fn is_unseen() -> bool {
    std::env::var_os("SCRY_UNSEEN").is_some()
}

/// Makes a window. Unseen, it is as any other to itself, but Windows does not draw it on the screen.
pub fn build(window: WebviewWindowBuilder<'_, Wry, AppHandle>) -> tauri::Result<WebviewWindow> {
    if !is_unseen() {
        return window.build();
    }
    let window = window.visible(false).focused(false).focusable(false).skip_taskbar(true).build()?;
    let (yes, size) = (BOOL::from(true), size_of::<BOOL>() as u32);
    // SAFETY: the window is there, and the value is as long as it says.
    unsafe { DwmSetWindowAttribute(HWND(window.hwnd()?.0), DWMWA_CLOAK, (&raw const yes).cast(), size) }
        .map_err(std::io::Error::from)?;
    window.show()?;
    Ok(window)
}

fn to_front(window: &WebviewWindow) -> tauri::Result<()> {
    if is_unseen() { Ok(()) } else { window.set_focus() }
}

/// Opens a popup, or brings it to the front if it is open.
// Async: on Windows, building a window inside a synchronous command deadlocks.
#[tauri::command]
pub async fn open_window(app: AppHandle, popup: Popup) -> Result<(), String> {
    let (label, title, width, height) = match popup {
        Popup::Processes => ("processes".into(), "Select process".into(), 640.0, 560.0),
        Popup::Address => ("address".into(), "Add address".into(), 380.0, 240.0),
        Popup::Commands => ("commands".into(), "Commands".into(), 520.0, 460.0),
        Popup::About => ("about".into(), "About Scry".into(), 400.0, 200.0),
        Popup::Settings => ("settings".into(), "Settings".into(), 660.0, 600.0),
        Popup::Question => ("question".into(), "Allow this Lua?".into(), 640.0, 520.0),
        Popup::Box => ("box".into(), "A script asks".into(), 440.0, 240.0),
        Popup::Collector => ("collector".into(), "Collector".into(), 460.0, 250.0),
        Popup::Recovery => ("recovery".into(), "Unsaved changes".into(), 460.0, 210.0),
        Popup::Unsaved { quitting } => {
            let label = if quitting { "unsaved-exit" } else { "unsaved" };
            (label.into(), "Unsaved changes".into(), 440.0, 200.0)
        }
        Popup::Detach { then } => {
            let label = match then {
                Then::Detach => "detach",
                Then::Restart => "detach-restart",
                Then::Exit => "detach-exit",
            };
            (label.into(), "Your changes".into(), 520.0, 340.0)
        }
        Popup::Path { id } => (format!("path-{id}"), "Edit entry".into(), 540.0, 560.0),
        Popup::Global { id } => match id {
            Some(id) => (format!("global-{id}"), "Edit global".into(), 420.0, 480.0),
            None => ("global-new".into(), "New global".into(), 420.0, 480.0),
        },
        Popup::Values { ids } => {
            let ids: Vec<String> = ids.iter().map(u64::to_string).collect();
            let label = format!("values-{}", ids.join("-"));
            (label, "Change values".into(), 440.0, 360.0)
        }
        Popup::Function { address } => (format!("function-{address}"), format!("Function at {address}"), 480.0, 360.0),
        Popup::Code { address } => (format!("code-{address}"), format!("Code at {address}"), 760.0, 640.0),
    };
    let shown = match app.get_webview_window(&label) {
        Some(window) => window.unminimize().and_then(|()| to_front(&window)),
        None => build(
            WebviewWindowBuilder::new(&app, label, WebviewUrl::default())
                .title(title)
                .inner_size(width, height)
                .min_inner_size(320.0, 200.0)
                .minimizable(true)
                .maximizable(true)
                .closable(true)
                .center(),
        )
        .map(|_| ()),
    };
    shown.map_err(|e| e.to_string())
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TitleBar {
    Drag,
    Minimise,
    /// Or back, if it is.
    Maximise,
    Look,
}

/// The main window was asked to close. It stays if there is something to ask the user first.
pub fn keep_open(window: &tauri::Window) -> bool {
    let engine = window.state::<Engine>();
    let popup = if engine.has_unsaved() {
        // That about changed code follows, see `exit_app`.
        Popup::Unsaved { quitting: true }
    } else if engine.leaves_patches() {
        Popup::Detach { then: Then::Exit }
    } else {
        return false;
    };
    // Not from within the event: building a window there deadlocks.
    tauri::async_runtime::spawn(open_window(window.app_handle().clone(), popup));
    true
}

/// Closes the main window. The user was asked about the table, but maybe not about changed code.
#[tauri::command]
pub async fn exit_app(window: WebviewWindow) -> Result<(), String> {
    let app = window.app_handle();
    if app.state::<Engine>().leaves_patches() {
        open_window(app.clone(), Popup::Detach { then: Then::Exit }).await?;
        return window.close().map_err(|e| e.to_string());
    }
    match app.get_webview_window("main") {
        Some(main) => main.destroy().map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

/// For the main window, whose title bar the UI draws. Tells whether it is maximised.
#[tauri::command]
pub fn title_bar(window: WebviewWindow, action: TitleBar) -> Result<bool, String> {
    let done = match action {
        TitleBar::Drag => window.start_dragging(),
        TitleBar::Minimise => window.minimize(),
        // Not with Tauri's own: it undoes this at once in a window that cannot have the focus, as in a test.
        TitleBar::Maximise => window.is_maximized().and_then(|is_maximised| {
            let how = if is_maximised { SW_RESTORE } else { SW_MAXIMIZE };
            // SAFETY: the window is there as long as its command runs, which is in its own thread.
            unsafe { ShowWindow(HWND(window.hwnd()?.0), how) }.ok().ok();
            Ok(())
        }),
        TitleBar::Look => Ok(()),
    };
    done.and_then(|()| window.is_maximized()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn close_window(window: WebviewWindow) -> Result<(), String> {
    // What the popup did shows there, and the user goes on with it.
    if let Some(main) = window.get_webview_window("main") {
        to_front(&main).ok();
    }
    window.close().map_err(|e| e.to_string())
}

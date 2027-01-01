// No console window behind the app in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine;
mod events;
mod files;
mod settings;
mod windows;

use engine::Engine;
use events::Events;
use tauri::{Manager, WebviewWindowBuilder, WindowEvent};

fn main() -> tauri::Result<()> {
    tauri::Builder::default()
        .manage(Engine::default())
        .manage(Events::default())
        .manage(settings::Settings::default())
        .setup(|app| {
            // `just dev` opens it anew after a change, and then it stays out of the way.
            let behind = std::env::var_os("SCRY_BEHIND").is_some();
            for window in app.config().app.windows.clone() {
                windows::build(WebviewWindowBuilder::from_config(app.handle(), &window)?.focused(!behind))?;
            }
            let handle = app.handle().clone();
            std::thread::spawn(move || handle.state::<Events>().run(&handle));
            let handle = app.handle().clone();
            std::thread::spawn(move || handle.state::<Events>().run_outdated(&handle));
            Ok(())
        })
        .on_window_event(|window, event| {
            let (engine, events) = (window.state::<Engine>(), window.state::<Events>());
            match event {
                // A window that cannot be seen is sent nothing.
                WindowEvent::Resized(_) => {
                    let seen = !window.is_minimized().unwrap_or(false);
                    events.visible(&engine, window.label(), seen);
                }
                WindowEvent::Destroyed => events.forget(&engine, window.label()),
                _ => {}
            }
            // Popups do not outlive the main window.
            if window.label() == "main" && matches!(event, WindowEvent::Destroyed) {
                events.close();
                engine.leave();
                window.app_handle().exit(0);
            }
            if let WindowEvent::CloseRequested { api, .. } = event
                && window.label() == "main"
                && windows::keep_open(window)
            {
                api.prevent_close();
            }
        })
        .invoke_handler(tauri::generate_handler![
            windows::open_window,
            windows::close_window,
            windows::title_bar,
            windows::exit_app,
            files::choose_file,
            settings::get_settings,
            settings::set_settings,
            engine::request,
            engine::memory,
            engine::stop_engine,
            events::engine_is_outdated,
            events::watch_status,
            events::unwatch_status,
            events::watch_bytes,
            events::unwatch_bytes,
            events::watch_look,
            events::unwatch_look,
        ])
        .run(tauri::generate_context!())
}

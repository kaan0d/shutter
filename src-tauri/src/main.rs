#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod capture;
mod ui;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, RunEvent};
use std::sync::Mutex;

use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

use ui::{Mode, Opts};

const TRAY_ID: &str = "tray";

/// Registers the shortcuts from the settings (replacing the old ones). Returns the ones that
/// failed: a bad key text, or a key another program already owns.
pub fn apply_hotkeys(app: &AppHandle) -> Vec<String> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let s = app.state::<Mutex<capture::Settings>>().lock().unwrap().clone();
    let mut failed = Vec::new();
    for key in [s.shot_key, s.video_key].into_iter().filter(|k| !k.is_empty()) {
        match key.parse::<Shortcut>() {
            Err(_) => failed.push(format!("{key}: geçersiz kısayol")),
            Ok(sc) => {
                if let Err(e) = gs.register(sc) {
                    failed.push(format!("{key}: {e}"));
                }
            }
        }
    }
    failed
}

pub fn pause_hotkeys(app: &AppHandle) {
    let _ = app.global_shortcut().unregister_all();
}

/// The tray's record item, kept so its text can flip between "Başlat" and "Durdur".
struct RecItem(MenuItem<tauri::Wry>);

pub fn refresh_tray(app: &AppHandle) {
    let on = app.state::<ui::CaptureState>().is_recording();
    let _ = app.state::<RecItem>().0.set_text(if on { "Kaydı durdur" } else { "Video kaydı" });
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(if on { "shutter - kayıt var" } else { "shutter" }));
    }
}

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| ui::show_main(app)))
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, sc, ev| {
                    if ev.state() != ShortcutState::Pressed {
                        return;
                    }
                    // Escape is only registered while the area picker is open
                    if sc.matches(Modifiers::empty(), Code::Escape) {
                        ui::abort_select(app);
                        return;
                    }
                    let s = app.state::<Mutex<capture::Settings>>().lock().unwrap().clone();
                    let is = |k: &str| k.parse::<Shortcut>().is_ok_and(|p| p == *sc);
                    if is(&s.shot_key) {
                        ui::begin(app, Mode::Shot, Opts::default());
                    } else if is(&s.video_key) {
                        ui::toggle_video(app);
                    }
                })
                .build(),
        )
        .manage(ui::CaptureState::default())
        .manage(Mutex::new(capture::Settings::load()))
        .invoke_handler(tauri::generate_handler![
            ui::capture_abort_select,
            ui::capture_pick,
            ui::capture_stop,
            ui::capture_cancel,
            ui::capture_status,
            ui::recent,
            ui::open_path,
            ui::reveal,
            ui::toast_data,
            ui::toast_close,
            ui::report_error,
            ui::new_capture,
            ui::open_dir,
            ui::get_settings,
            ui::save_settings,
            ui::set_hotkeys,
            ui::preview_name,
            ui::pick_dir,
            ui::delete_path,
        ])
        .on_window_event(|w, ev| {
            // the main window hides to the tray instead of ending the app
            if w.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { api, .. } = ev {
                    api.prevent_close();
                    let _ = w.hide();
                }
            }
        })
        .setup(|app| {
            let show = MenuItem::with_id(app, "show", "shutter'ı aç", true, None::<&str>)?;
            let shot = MenuItem::with_id(app, "shot", "Ekran görüntüsü", true, None::<&str>)?;
            let rec = MenuItem::with_id(app, "rec", "Video kaydı", true, None::<&str>)?;
            let open = MenuItem::with_id(app, "open", "Kayıt klasörünü aç", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Çık", true, None::<&str>)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let menu = Menu::with_items(app, &[&show, &shot, &rec, &open, &sep, &quit])?;
            app.manage(RecItem(rec));
            TrayIconBuilder::with_id(TRAY_ID)
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("shutter")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_tray_icon_event(|tray, ev| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                        ui::show_main(tray.app_handle());
                    }
                })
                .on_menu_event(|app, e| match e.id.as_ref() {
                    "shot" => ui::begin(app, Mode::Shot, Opts::default()),
                    "show" => ui::show_main(app),
                    "rec" => ui::toggle_video(app),
                    "open" => ui::open_video_dir(app),
                    "quit" => {
                        ui::shutdown(app);
                        app.exit(0);
                    }
                    _ => {}
                })
                .build(app)?;
            let handle = app.handle().clone();
            ui::allow_dirs(&handle);
            let h = handle.clone();
            std::thread::spawn(move || {
                if let Err(e) = ui::ensure_pickers(&h) {
                    eprintln!("shutter: pickers: {e}");
                }
            });
            for f in apply_hotkeys(&handle) {
                ui::warn(&handle, "Kısayol alınamadı", &f);
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("shutter failed to start");
    app.run(|_, ev| {
        // the app lives in the tray: closing the last picker must not end it
        if let RunEvent::ExitRequested { api, code, .. } = ev {
            if code.is_none() {
                api.prevent_exit();
            }
        }
    });
}

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod capture;
mod grab;
mod i18n;
mod library;
mod ocr;
mod ppocr;
mod scroll;
mod setup;
mod ui;
mod update;
mod upload;
mod win;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, RunEvent};
use std::sync::Mutex;

use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

use i18n::{t, tx};
use ui::{Mode, Opts};

const TRAY_ID: &str = "tray";

/// Registers the shortcuts from the settings (replacing the old ones). Returns the ones that
/// failed: a bad key text, or a key another program already owns.
pub fn apply_hotkeys(app: &AppHandle) -> Vec<String> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let s = app.state::<Mutex<capture::Settings>>().lock().unwrap().clone();
    let mut failed = Vec::new();
    for key in s.keys().into_iter().filter(|k| !k.is_empty()) {
        match key.parse::<Shortcut>() {
            Err(_) => failed.push(tx("err.key_bad", key)),
            Ok(sc) => {
                if let Err(e) = gs.register(sc) {
                    eprintln!("shutter: {key}: {e}");
                    failed.push(tx("err.key_taken", key));
                }
            }
        }
    }
    // one message for all of them; Windows keeps some with the Win key for itself, that is no news
    let taken: Vec<String> = s
        .print_keys()
        .into_iter()
        .filter(|k| k.parse::<Shortcut>().is_ok_and(|sc| gs.register(sc).is_err()))
        .filter(|k| !k.contains("Super"))
        .collect();
    if !taken.is_empty() {
        failed.push(tx("err.key_taken", taken.join(", ")));
    }
    failed
}

pub fn pause_hotkeys(app: &AppHandle) {
    let _ = app.global_shortcut().unregister_all();
}

/// Whether a new shortcut can be used: valid, and not owned by another program. The page has
/// switched our own shortcuts off before it asks.
#[tauri::command]
fn check_key(app: AppHandle, key: String) -> Result<(), String> {
    let sc = key.parse::<Shortcut>().map_err(|_| tx("err.key_bad", &key))?;
    let gs = app.global_shortcut();
    if gs.is_registered(sc) {
        return Ok(());
    }
    gs.register(sc).map_err(|_| tx("err.key_taken", &key))?;
    gs.unregister(sc).map_err(|e| e.to_string())
}

fn tray_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let item = |id: &str, key: &str| MenuItem::with_id(app, id, t(key), true, None::<&str>);
    let rec = app.state::<ui::CaptureState>().is_recording();
    let sep = || PredefinedMenuItem::separator(app);
    let menu = Menu::with_items(app, &[&item("show", "tray.show")?, &sep()?])?;
    if rec {
        menu.append_items(&[&item("rec", "tray.stop")?, &item("pause", "tray.pause")?])?;
    } else {
        menu.append_items(&[
            &item("region", "tray.region")?,
            &item("window", "tray.window")?,
            &item("full", "tray.full")?,
            &item("again", "tray.again")?,
            &item("text", "tray.text")?,
            &item("rec", "tray.record")?,
        ])?;
    }
    if let Some(v) = update::waiting() {
        let label = tx("tray.update", v);
        menu.append_items(&[&sep()?, &MenuItem::with_id(app, "update", label, true, None::<&str>)?])?;
    }
    menu.append_items(&[&sep()?, &item("shots", "tray.shots")?, &item("videos", "tray.videos")?, &sep()?, &item("quit", "tray.quit")?])?;
    Ok(menu)
}

/// Brings the tray in line with the language and the recording state.
pub fn refresh_tray(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else { return };
    let on = app.state::<ui::CaptureState>().is_recording();
    let _ = tray.set_tooltip(Some(if on { t("tray.recording") } else { "Shutter".into() }));
    match tray_menu(app) {
        Ok(m) => drop(tray.set_menu(Some(m))),
        Err(e) => eprintln!("shutter: tray: {e}"),
    }
}

/// Ends the app; a running recording is saved first.
fn quit(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        ui::shutdown(&app);
        app.exit(0);
    });
}

fn main() {
    let ctx = tauri::generate_context!();
    if setup::wanted() {
        return setup::run(ctx);
    }
    let quits = |args: &[String]| args.iter().any(|a| a == "--quit");
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(move |app, args, _| if quits(&args) { quit(app) } else { ui::show_main(app) }))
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
                    let shot = |kind| ui::begin(app, Mode::Shot, Opts { kind, ..Opts::default() });
                    if is(&s.shot_key) {
                        shot(None);
                    } else if is(&s.full_key) {
                        shot(Some("full"));
                    } else if is(&s.window_key) {
                        shot(Some("window"));
                    } else if is(&s.scroll_key) {
                        shot(Some("scroll"));
                    } else if is(&s.text_key) {
                        shot(Some("text"));
                    } else if is(&s.again_key) {
                        shot(Some(ui::AGAIN));
                    } else if is(&s.video_key) {
                        ui::toggle_video(app);
                    } else if is(&s.pause_key) {
                        ui::toggle_pause(app);
                    } else if sc.key == Code::PrintScreen {
                        shot(None); // `print_any`: only the wanted ones are registered
                    }
                })
                .build(),
        )
        .manage(ui::CaptureState::default())
        .manage(Mutex::new(capture::Settings::load()))
        .invoke_handler(tauri::generate_handler![
            check_key,
            ui::capture_abort_select,
            ui::picker_data,
            ui::picker_frozen,
            ui::capture_pick,
            ui::capture_stop,
            ui::capture_pause,
            ui::capture_mute,
            ui::capture_snap,
            ui::capture_cancel,
            ui::capture_status,
            ui::cam_state,
            ui::toast_data,
            ui::toast_close,
            ui::report_error,
            ui::new_capture,
            library::library,
            library::probe,
            library::open_path,
            library::reveal,
            library::open_dir,
            library::delete_path,
            library::rename_path,
            library::copy_path,
            library::save_as,
            library::share_path,
            library::open_editor,
            library::save_image,
            library::trim_video,
            library::copy_image_data,
            library::get_settings,
            library::save_settings,
            library::set_hotkeys,
            library::preview_name,
            library::pick_dir,
            library::copy_text,
            library::copy_text_data,
            library::open_repo,
            library::open_server_help,
            upload::upload_path,
            upload::upload_remove,
            upload::upload_test,
            upload::upload_key,
            update::update_state,
            update::update_check,
            update::update_install,
        ])
        .on_window_event(|w, ev| {
            // the main window hides to the tray instead of ending the app
            if w.label() == "main"
                && let tauri::WindowEvent::CloseRequested { api, .. } = ev
            {
                api.prevent_close();
                if ui::settings(w.app_handle()).close_to_tray {
                    let _ = w.hide();
                } else {
                    quit(w.app_handle());
                }
            }
        })
        .setup(move |app| {
            if quits(&std::env::args().collect::<Vec<_>>()) {
                std::process::exit(0); // the setup asked, and nothing was running
            }
            let arg = |name: &str| std::env::args().any(|a| a == name);
            if update::at_start(arg("--hidden")) {
                std::process::exit(0);
            }
            let handle = app.handle().clone();
            i18n::set(&ui::settings(&handle).lang);
            TrayIconBuilder::with_id(TRAY_ID)
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("Shutter")
                .menu(&tray_menu(&handle)?)
                .show_menu_on_left_click(false)
                .on_tray_icon_event(|tray, ev| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                        ui::show_main(tray.app_handle());
                    }
                })
                .on_menu_event(|app, e| match e.id.as_ref() {
                    "show" => ui::show_main(app),
                    "region" => ui::begin(app, Mode::Shot, Opts { kind: Some("region"), ..Opts::default() }),
                    "window" => ui::begin(app, Mode::Shot, Opts { kind: Some("window"), ..Opts::default() }),
                    "full" => ui::begin(app, Mode::Shot, Opts { kind: Some("full"), ..Opts::default() }),
                    "again" => ui::begin(app, Mode::Shot, Opts { kind: Some(ui::AGAIN), ..Opts::default() }),
                    "text" => ui::begin(app, Mode::Shot, Opts { kind: Some("text"), ..Opts::default() }),
                    "rec" => ui::toggle_video(app),
                    "pause" => ui::toggle_pause(app),
                    "shots" | "videos" => {
                        if let Err(e) = library::open_dir(app.clone(), e.id == "videos") {
                            ui::warn(app, &t("toast.error"), &e);
                        }
                    }
                    "update" => {
                        if let Err(e) = update::update_install() {
                            ui::warn(app, &t("toast.error"), &e);
                        }
                    }
                    "quit" => quit(app),
                    _ => {}
                })
                .build(app)?;
            library::allow_dirs(&handle);
            // started with Windows: only the tray
            if !arg("--hidden") {
                ui::show_main(&handle);
            }
            let h = handle.clone();
            std::thread::spawn(move || {
                if let Err(e) = ui::ensure_pickers(&h).and_then(|()| ui::ensure_toast(&h)) {
                    eprintln!("shutter: pickers: {e}");
                }
            });
            for f in apply_hotkeys(&handle) {
                ui::warn(&handle, &t("toast.key"), &f);
            }
            if arg("--updated") {
                ui::notify(&handle, &t("update.done"), &tx("about.version", env!("CARGO_PKG_VERSION")));
            } else if arg("--update-failed") {
                ui::warn(&handle, &t("toast.error"), &t("update.failed"));
            }
            update::watch(&handle);
            Ok(())
        })
        .build(ctx)
        .expect("shutter failed to start");
    app.run(|_, ev| {
        // the app lives in the tray: closing the last picker must not end it
        if let RunEvent::ExitRequested { api, code: None, .. } = ev {
            api.prevent_exit();
        }
    });
}

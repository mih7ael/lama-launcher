//! LAMA LAUNCHER backend entry point.

#[macro_use]
pub mod i18n;
mod artwork;
mod commands;
mod disk;
mod covers;
mod detection;
mod error;
mod hotkey;
mod icons;
mod launch;
mod models;
mod net;
mod playtime;
mod power;
mod presets;
mod settings;
mod state;
mod storage;
mod system;
mod transfer;
mod webview;

use state::AppState;
use std::sync::{Mutex, RwLock};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

const MAIN: &str = "main";

/// How long a hidden window is kept (paused) before it is closed to free its
/// memory. Opening it again within this time is instant; after it, the window
/// is rebuilt (well under a second) and WebView2's processes are gone while
/// LAMA sits in the tray.
const UNLOAD_AFTER: std::time::Duration = std::time::Duration::from_secs(60);

/// Bumped whenever a window is shown, so a pending unload of it is cancelled.
static SHOWN_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// When the quick menu was last opened. A focus loss reported right after it
/// opens is stale (the menu is paused while hidden, so the event from the last
/// time it was hidden can arrive late) and must not close it again.
static QUICK_OPENED: Mutex<Option<std::time::Instant>> = Mutex::new(None);
const QUICK_BLUR_GRACE: std::time::Duration = std::time::Duration::from_millis(700);

/// Size and place of the main window when it was unloaded.
#[derive(Clone, Copy)]
struct Geometry {
    pos: tauri::PhysicalPosition<i32>,
    size: tauri::PhysicalSize<u32>,
    maximized: bool,
}
static MAIN_GEOMETRY: Mutex<Option<Geometry>> = Mutex::new(None);

/// Page the main window should open once its UI has loaded (see bootstrap).
pub static PENDING_PAGE: Mutex<Option<String>> = Mutex::new(None);

/// Bring the main window to the front (from tray, second instance, ...).
/// Rebuilds it when it was unloaded while LAMA sat in the tray.
pub fn show_main(app: &AppHandle) {
    SHOWN_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if let Some(w) = app.get_webview_window(MAIN) {
        webview::set_active(&w, true);
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
        return;
    }
    let Some(cfg) = app.config().app.windows.iter().find(|c| c.label == MAIN).cloned() else { return };
    let Ok(w) = tauri::WebviewWindowBuilder::from_config(app, &cfg).and_then(|b| b.build()) else { return };
    if let Some(g) = *MAIN_GEOMETRY.lock().unwrap_or_else(|e| e.into_inner()) {
        let _ = w.set_size(g.size);
        let _ = w.set_position(g.pos);
        if g.maximized {
            let _ = w.maximize();
        }
    }
    let _ = w.show();
    let _ = w.set_focus();
}

/// Close a hidden window after UNLOAD_AFTER unless it was shown again.
fn unload_later(app: &AppHandle, label: &'static str) {
    let gen = SHOWN_GEN.load(std::sync::atomic::Ordering::SeqCst);
    let app = app.clone();
    let _ = std::thread::Builder::new().name("unload".into()).spawn(move || {
        std::thread::sleep(UNLOAD_AFTER);
        let a = app.clone();
        let _ = app.run_on_main_thread(move || {
            if SHOWN_GEN.load(std::sync::atomic::Ordering::SeqCst) != gen {
                return;
            }
            let Some(w) = a.get_webview_window(label) else { return };
            if w.is_visible().unwrap_or(true) {
                return;
            }
            if label == MAIN {
                if let (Ok(pos), Ok(size)) = (w.outer_position(), w.inner_size()) {
                    let maximized = w.is_maximized().unwrap_or(false);
                    *MAIN_GEOMETRY.lock().unwrap_or_else(|e| e.into_inner()) = Some(Geometry { pos, size, maximized });
                }
            }
            let _ = w.destroy();
        });
    });
}

pub static HOTKEY: std::sync::OnceLock<hotkey::Hotkey> = std::sync::OnceLock::new();
/// Sent to the main window: open a page ("library", "settings", ...).
pub const EVENT_OPEN_PAGE: &str = "open-page";
const QUICK: &str = "quick";
const QUICK_W: f64 = 560.0;
const QUICK_H: f64 = 460.0;

/// Show the quick menu, or hide it when it is already in front. The window is
/// made on first use and paused (not destroyed) while hidden, so it opens fast
/// again; it never shows the main window.
/// Show the quick menu (shortcut, tray). Never hides it.
pub fn open_quick(app: &AppHandle) {
    SHOWN_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    *QUICK_OPENED.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
    if let Some(w) = app.get_webview_window(QUICK) {
        // The shortcut only opens the menu (Esc, the X or clicking elsewhere
        // closes it), so pressing it repeatedly can't make it flicker. If it
        // is already open, just bring it to the front.
        if w.is_visible().unwrap_or(false) {
            let _ = w.unminimize();
            let _ = w.set_focus();
            return;
        }
        place_quick(&w);
        webview::set_active(&w, true);
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
        return;
    }
    let built = tauri::WebviewWindowBuilder::new(app, QUICK, tauri::WebviewUrl::App("index.html#quick".into()))
        .title("LAMA quick menu")
        .inner_size(QUICK_W, QUICK_H)
        .decorations(false)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .shadow(true)
        .background_color(tauri::window::Color(19, 18, 26, 255))
        .visible(false)
        .build();
    if let Ok(w) = built {
        place_quick(&w);
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// The quick menu lost focus (the user clicked elsewhere): hide it, unless the
/// report is stale (it was just opened, or it has focus again).
pub fn hide_quick_on_blur(app: &AppHandle) {
    let Some(w) = app.get_webview_window(QUICK) else { return };
    if w.is_focused().unwrap_or(false) || !w.is_visible().unwrap_or(false) {
        return;
    }
    let opened = *QUICK_OPENED.lock().unwrap_or_else(|e| e.into_inner());
    match opened.map(|t| t.elapsed()) {
        // Just opened: look again once the grace time is over, so a real
        // click elsewhere still closes it.
        Some(age) if age < QUICK_BLUR_GRACE => {
            let app = app.clone();
            let wait = QUICK_BLUR_GRACE - age;
            let _ = std::thread::Builder::new().name("quick-blur".into()).spawn(move || {
                std::thread::sleep(wait);
                let a = app.clone();
                let _ = app.run_on_main_thread(move || {
                    // Opened again meanwhile: that open decides.
                    if *QUICK_OPENED.lock().unwrap_or_else(|e| e.into_inner()) == opened {
                        hide_quick_on_blur(&a);
                    }
                });
            });
        }
        _ => hide_quick(app),
    }
}

pub fn hide_quick(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(QUICK) {
        let _ = w.hide();
        webview::set_active(&w, false);
        unload_later(app, QUICK);
    }
}

/// Centre horizontally on the monitor under the mouse, a little above the middle.
fn place_quick(w: &tauri::WebviewWindow) {
    let mut pt = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt) };
    let monitor = w.monitor_from_point(pt.x as f64, pt.y as f64).ok().flatten().or_else(|| w.primary_monitor().ok().flatten());
    if let Some(m) = monitor {
        let scale = m.scale_factor();
        let (mw, mh) = (m.size().width as f64, m.size().height as f64);
        let (ww, wh) = (QUICK_W * scale, QUICK_H * scale);
        let x = m.position().x as f64 + (mw - ww) / 2.0;
        let y = m.position().y as f64 + ((mh - wh) * 0.38).max(0.0);
        let _ = w.set_position(tauri::PhysicalPosition::new(x.round() as i32, y.round() as i32));
    }
}

/// Register (or remove) the quick menu shortcut from the settings.
pub fn apply_hotkey(s: &settings::Settings) -> hotkey::HotkeyStatus {
    let hk = HOTKEY.get_or_init(hotkey::Hotkey::default);
    hk.apply(s.quick_launcher.then_some(s.quick_launcher_shortcut.as_str()))
}

/// Hide the main window to the tray (used when a game starts).
pub fn hide_to_tray(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.hide();
        webview::set_active(&w, false);
        unload_later(app, MAIN);
    }
}

fn tray_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let open = MenuItem::with_id(app, "open", tr!("Open LAMA LAUNCHER"), true, None::<&str>)?;
    let quick = MenuItem::with_id(app, "quick", tr!("Quick menu"), true, None::<&str>)?;
    let exit = MenuItem::with_id(app, "exit", tr!("Exit"), true, None::<&str>)?;
    Menu::with_items(app, &[&open, &quick, &exit])
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    // Left-click opens LAMA.
    let menu = tray_menu(app)?;
    let mut tray = TrayIconBuilder::with_id("main");
    // The tray draws small icons (16 px at 100 %, 24 px at 150 %). Load that
    // exact size from the icon file instead of letting Windows shrink the
    // larger window icon, which looks pixelated.
    let small = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics(windows_sys::Win32::UI::WindowsAndMessaging::SM_CXSMICON) };
    let size = if small > 0 { small as u32 } else { 16 };
    match tauri::image::Image::from_app_icon_resource(size) {
        Ok(icon) => tray = tray.icon(icon),
        Err(_) => {
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
        }
    }
    tray
        .tooltip("LAMA LAUNCHER")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_main(app),
            "quick" => open_quick(app),
            "exit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

/// Command-line flags written into desktop shortcuts made by LAMA.
pub const ARG_PLAY: &str = "--play";
pub const ARG_PROFILE: &str = "--profile";

enum ShortcutAction {
    Play(i64),
    Profile(i64),
}

fn shortcut_action(args: &[String]) -> Option<ShortcutAction> {
    let pos = args.iter().position(|a| a == ARG_PLAY || a == ARG_PROFILE)?;
    let id: i64 = args.get(pos + 1)?.parse().ok().filter(|i| *i > 0)?;
    Some(if args[pos] == ARG_PLAY { ShortcutAction::Play(id) } else { ShortcutAction::Profile(id) })
}

/// Run a shortcut's action (from this start or a second launch). Returns
/// false when the arguments hold none. Problems open LAMA with a message.
fn handle_args(app: &AppHandle, args: &[String]) -> bool {
    let Some(action) = shortcut_action(args) else { return false };
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let res = match action {
            ShortcutAction::Play(id) => commands::start_launch(&app, id, None, true, Vec::new()),
            // Show the profile's apps starting on the Profiles page.
            ShortcutAction::Profile(id) => commands::start_profile_run(&app, id).map(|_| {
                let a = app.clone();
                let _ = app.run_on_main_thread(move || {
                    if let Some(w) = a.get_webview_window(MAIN) {
                        show_main(&a);
                        let _ = tauri::Emitter::emit_to(&w, MAIN, EVENT_OPEN_PAGE, "profiles");
                    } else {
                        *PENDING_PAGE.lock().unwrap_or_else(|e| e.into_inner()) = Some("profiles".into());
                        show_main(&a);
                    }
                });
            }),
        };
        if let Err(e) = res {
            let state = app.state::<AppState>();
            state.notices.lock().unwrap_or_else(|e| e.into_inner()).push(e.to_string());
            let a = app.clone();
            let _ = app.run_on_main_thread(move || show_main(&a));
        }
    });
    true
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Interface language: the Windows display language, before any text is made.
    i18n::init();
    // Taskbar identity (the installer's Start menu shortcut uses the same ID).
    // Without it, LAMA started from a game shortcut LAMA made would show that
    // game's icon on the taskbar. Must run before any window exists.
    system::set_app_id("com.lamalauncher.app");
    tauri::Builder::default()
        // Must be first: a second launch focuses the running instance instead.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if !handle_args(app, &args) {
                show_main(app)
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol("lama", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || responder.respond(artwork::serve(&app, &request)));
        })
        .setup(|app| {
            let handle = app.handle().clone();
            let data_dir = app.path().app_data_dir()?;
            let (db, mut notices) = match storage::Db::open(&data_dir) {
                Ok(v) => v,
                Err(e) => {
                    handle
                        .dialog()
                        .message(format!("LAMA LAUNCHER could not open its data folder:\n{e}\n\n{}", data_dir.display()))
                        .title("LAMA LAUNCHER")
                        .kind(MessageDialogKind::Error)
                        .blocking_show();
                    std::process::exit(1);
                }
            };
            let (settings, repaired) = db.load_settings()?;
            if repaired {
                notices.push(tr!("Some settings could not be read and were reset to their defaults."));
                let _ = db.save_settings(&settings);
            }
            system::sync_autostart(settings.start_with_windows);
            let args: Vec<String> = std::env::args().collect();
            // A desktop shortcut that starts a game or profile: no window.
            let from_shortcut = shortcut_action(&args).is_some();
            let start_hidden =
                from_shortcut || (settings.start_minimized && args.iter().any(|a| a == system::AUTOSTART_ARG));
            power::recover(&data_dir);

            app.manage(AppState {
                db,
                settings: RwLock::new(settings),
                launches: launch::LaunchManager::default(),
                data_dir,
                notices: Mutex::new(notices),
                scan_lock: Mutex::new(()),
            });

            build_tray(&handle)?;
            {
                let hk = HOTKEY.get_or_init(hotkey::Hotkey::default);
                let h = handle.clone();
                // The shortcut opens the small quick menu, not the main window.
                hk.start(move || {
                    let a = h.clone();
                    let _ = h.run_on_main_thread(move || open_quick(&a));
                });
                let s = handle.state::<AppState>().settings();
                apply_hotkey(&s);
            }
            {
                // Undo shortcut icons set by the removed icon-style option.
                let data_dir = handle.state::<AppState>().data_dir.clone();
                std::thread::spawn(move || {
                    let _ = icons::restore_shortcuts(&data_dir);
                });
            }
            if let Some(w) = handle.get_webview_window(MAIN) {
                // Images and pages are local: WebView2's disk cache only
                // holds copies. Empty it once per start.
                webview::clear_disk_cache(&w);
            }
            if from_shortcut {
                handle_args(&handle, &args);
            }
            if !start_hidden {
                show_main(&handle);
            } else if let Some(w) = handle.get_webview_window(MAIN) {
                // Started with Windows into the tray: no UI until it is opened.
                let _ = w.destroy();
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == QUICK {
                    // Alt+F4 on the quick menu only hides it.
                    api.prevent_close();
                    hide_quick(window.app_handle());
                    return;
                }
                // The close button hides LAMA to the tray (default), so the
                // quick menu, play tracking and profile rules keep working.
                // The window's page is paused while hidden. Exit is in the
                // tray menu. Games and apps LAMA started keep running either way.
                let app = window.app_handle();
                if app.state::<state::AppState>().settings().close_to_tray {
                    api.prevent_close();
                    hide_to_tray(app);
                } else {
                    app.exit(0);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::ui_language,
            commands::bootstrap,
            commands::scan_games,
            commands::add_game,
            commands::update_game,
            commands::remove_game,
            commands::set_favorite,
            commands::set_game_profile,
            commands::set_game_artwork,
            commands::clear_game_artwork,
            commands::find_game_artwork,
            commands::open_game_folder,
            commands::launch_game,
            commands::stop_game,
            commands::prepare_launch,
            commands::get_launch_report,
            commands::list_tracked_apps,
            commands::set_game_hidden,
            commands::set_game_notes,
            commands::create_collection,
            commands::update_collection,
            commands::delete_collection,
            commands::change_collection_games,
            commands::set_game_collections,
            commands::game_size,
            commands::drive_space,
            commands::hotkey_status,
            commands::list_app_presets,
            commands::export_items,
            commands::preview_import,
            commands::apply_import,
            commands::start_profile_apps,
            commands::list_power_plans,
            commands::create_desktop_shortcut,
            commands::set_game_order,
            commands::stop_profile_apps,
            commands::list_sessions,
            commands::clear_sessions,
            commands::quick_data,
            commands::close_quick,
            commands::open_main,
            commands::get_launch_statuses,
            commands::create_profile,
            commands::save_profile,
            commands::duplicate_profile,
            commands::delete_profile,
            commands::inspect_executable,
            commands::list_running_apps,
            commands::save_settings,
            commands::reset_settings,
            commands::open_data_folder,
            commands::open_link,
            commands::exit_app,
        ])
        .build(tauri::generate_context!())
        .expect("error while starting LAMA LAUNCHER")
        .run(|_app, event| {
            // Windows are closed while LAMA sits in the tray; that is not a
            // reason to quit. Exit (tray menu, or close with tray mode off)
            // passes an exit code and goes through.
            if let tauri::RunEvent::ExitRequested { code: None, api, .. } = event {
                api.prevent_exit();
            }
        });
}

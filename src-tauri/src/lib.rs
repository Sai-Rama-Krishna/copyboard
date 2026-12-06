mod assets;
mod capture;
mod db;
mod mac;

use db::{Clip, Db, ExcludedApp, Kind};
use serde::Serialize;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{ActivationPolicy, AppHandle, Emitter, Manager, RunEvent, State, WindowEvent, Wry};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

const SHORTCUT: &str = "CmdOrCtrl+Shift+V";
/// Passed by the login item, so starting up doesn't pop the window open.
const AUTOSTART_ARG: &str = "--autostart";
const DEFAULT_MAX_ITEMS: i64 = 1000;
const LIST_LIMIT: i64 = 300;
const PASTE_DELAY: Duration = Duration::from_millis(180);
/// A tray click that closes the window also fires blur, so ignore the toggle
/// when the window was hidden this recently.
const TOGGLE_GUARD_MS: i64 = 250;
/// macOS can move focus around for a moment after an app is reopened from
/// Applications or Spotlight. That must not count as the user clicking away.
const REOPEN_BLUR_GRACE_MS: i64 = 2200;

pub struct AppState {
    pub db: Mutex<Db>,
    pub assets_dir: PathBuf,
    pub paused: AtomicBool,
    max_items: AtomicI64,
    previous_app: AtomicI32,
    last_hidden_at: AtomicI64,
    ignore_blur_until: AtomicI64,
    pause_item: Mutex<Option<CheckMenuItem<Wry>>>,
}

impl AppState {
    pub fn max_items(&self) -> i64 {
        self.max_items.load(Ordering::Relaxed)
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

type CommandResult<T> = Result<T, String>;
type Shared<'a> = State<'a, Arc<AppState>>;

fn text_error(error: impl ToString) -> String {
    error.to_string()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    paused: bool,
    max_items: i64,
    device_name: String,
    excluded: Vec<ExcludedApp>,
    accessibility: bool,
    launch_at_login: bool,
}

#[tauri::command]
fn list_clips(state: Shared, query: String, filter: String) -> CommandResult<Vec<Clip>> {
    let db = state.db.lock().map_err(text_error)?;
    db.list(query.trim(), &filter, LIST_LIMIT).map_err(text_error)
}

#[tauri::command]
fn get_thumbnail(state: Shared, hash: String) -> CommandResult<String> {
    assets::thumbnail_data_url(&state.assets_dir, &hash)
}

fn write_to_pasteboard(state: &AppState, id: &str) -> CommandResult<()> {
    let clip = {
        let db = state.db.lock().map_err(text_error)?;
        let clip = db.get(id).map_err(text_error)?;
        db.touch(id, now_ms()).map_err(text_error)?;
        clip
    }
    .ok_or("This item no longer exists")?;
    match clip.kind {
        Kind::Text | Kind::Url => mac::write_text(clip.text.as_deref().unwrap_or_default()),
        Kind::Files => mac::write_files(clip.files.as_deref().unwrap_or_default()),
        Kind::Image => {
            let hash = clip.asset_hash.as_deref().unwrap_or_default();
            mac::write_png(&assets::read_image(&state.assets_dir, hash)?)
        }
    }
}

/// Puts the item on the clipboard and pastes it into the previous app.
/// Returns false if only the copy happened, because Accessibility is off.
#[tauri::command]
fn paste_clip(app: AppHandle, state: Shared, id: String) -> CommandResult<bool> {
    write_to_pasteboard(&state, &id)?;
    let _ = app.emit("history-changed", ());
    if !mac::accessibility_granted() {
        return Ok(false);
    }
    hide_window(&app, &state);
    mac::activate(state.previous_app.load(Ordering::Relaxed));
    std::thread::spawn(|| {
        std::thread::sleep(PASTE_DELAY);
        mac::send_paste_keystroke();
    });
    Ok(true)
}

#[tauri::command]
fn copy_clip(app: AppHandle, state: Shared, id: String) -> CommandResult<()> {
    write_to_pasteboard(&state, &id)?;
    let _ = app.emit("history-changed", ());
    Ok(())
}

#[tauri::command]
fn set_pinned(state: Shared, id: String, pinned: bool) -> CommandResult<()> {
    let db = state.db.lock().map_err(text_error)?;
    db.set_pinned(&id, pinned).map_err(text_error)
}

#[tauri::command]
fn delete_clip(state: Shared, id: String) -> CommandResult<()> {
    let orphans = {
        let mut db = state.db.lock().map_err(text_error)?;
        db.delete(&id, now_ms()).map_err(text_error)?
    };
    assets::remove(&state.assets_dir, &orphans);
    Ok(())
}

#[tauri::command]
fn clear_history(state: Shared) -> CommandResult<()> {
    let orphans = {
        let mut db = state.db.lock().map_err(text_error)?;
        db.clear_unpinned(now_ms()).map_err(text_error)?
    };
    assets::remove(&state.assets_dir, &orphans);
    Ok(())
}

#[tauri::command]
fn get_settings(app: AppHandle, state: Shared) -> CommandResult<Settings> {
    let db = state.db.lock().map_err(text_error)?;
    Ok(Settings {
        paused: state.paused.load(Ordering::Relaxed),
        max_items: state.max_items(),
        device_name: db.device().name.clone(),
        excluded: db.excluded_apps().map_err(text_error)?,
        accessibility: mac::accessibility_granted(),
        launch_at_login: app.autolaunch().is_enabled().unwrap_or(false),
    })
}

/// A login item stores this exact path, so it would break if it pointed at
/// the mounted DMG or at the temporary copy macOS runs quarantined apps from.
fn is_stable_install_path(exe: &Path) -> bool {
    !exe.starts_with("/Volumes") && !exe.to_string_lossy().contains("/AppTranslocation/")
}

#[tauri::command]
fn set_launch_at_login(app: AppHandle, enabled: bool) -> CommandResult<()> {
    let autostart = app.autolaunch();
    if !enabled {
        return autostart.disable().map_err(text_error);
    }
    let exe = std::env::current_exe().map_err(text_error)?;
    if !is_stable_install_path(&exe) {
        return Err("Move CopyBoard to Applications, reopen it, then turn this on.".into());
    }
    autostart.enable().map_err(text_error)
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    app.exit(0);
}

fn apply_paused(state: &AppState, paused: bool) -> CommandResult<()> {
    state.paused.store(paused, Ordering::Relaxed);
    state
        .db
        .lock()
        .map_err(text_error)?
        .set_setting("paused", if paused { "1" } else { "0" })
        .map_err(text_error)?;
    if let Some(item) = state.pause_item.lock().map_err(text_error)?.as_ref() {
        let _ = item.set_checked(paused);
    }
    Ok(())
}

#[tauri::command]
fn set_paused(state: Shared, paused: bool) -> CommandResult<()> {
    apply_paused(&state, paused)
}

#[tauri::command]
fn set_max_items(state: Shared, max_items: i64) -> CommandResult<()> {
    let max_items = max_items.clamp(50, 20_000);
    state.max_items.store(max_items, Ordering::Relaxed);
    let orphans = {
        let mut db = state.db.lock().map_err(text_error)?;
        db.set_setting("max_items", &max_items.to_string())
            .map_err(text_error)?;
        db.prune(max_items).map_err(text_error)?
    };
    assets::remove(&state.assets_dir, &orphans);
    Ok(())
}

#[tauri::command]
fn list_running_apps() -> Vec<mac::AppInfo> {
    mac::running_apps()
}

#[tauri::command]
fn add_excluded_app(state: Shared, bundle_id: String, name: String) -> CommandResult<()> {
    let db = state.db.lock().map_err(text_error)?;
    db.add_excluded(&bundle_id, &name).map_err(text_error)
}

#[tauri::command]
fn remove_excluded_app(state: Shared, bundle_id: String) -> CommandResult<()> {
    let db = state.db.lock().map_err(text_error)?;
    db.remove_excluded(&bundle_id).map_err(text_error)
}

#[tauri::command]
fn open_accessibility_settings() -> CommandResult<()> {
    if mac::request_accessibility() {
        return Ok(());
    }
    std::process::Command::new("open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        .spawn()
        .map(|_| ())
        .map_err(text_error)
}

#[tauri::command]
fn close_window(app: AppHandle, state: Shared) {
    hide_window(&app, &state);
}

fn hide_window(app: &AppHandle, state: &AppState) {
    if let Some(window) = app.get_webview_window("main") {
        if window.is_visible().unwrap_or(false) {
            state.last_hidden_at.store(now_ms(), Ordering::Relaxed);
        }
        let _ = window.hide();
    }
    // Closed: back to a menu-bar-only app, so the Dock icon goes away.
    let _ = app.set_activation_policy(ActivationPolicy::Accessory);
}

fn show_window(app: &AppHandle, state: &AppState) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let front = mac::frontmost();
    if front.pid != std::process::id() as i32 {
        state.previous_app.store(front.pid, Ordering::Relaxed);
    }
    // Open: a regular app with a Dock icon (and ⌘-Tab entry) while the window is up.
    let _ = app.set_activation_policy(ActivationPolicy::Regular);
    let _ = window.unminimize();
    let _ = window.center();
    let _ = window.show();
    let _ = window.set_focus();
    let _ = app.emit("window-shown", ());
}

fn toggle_window(app: &AppHandle) {
    let state = app.state::<Arc<AppState>>();
    let visible = app
        .get_webview_window("main")
        .and_then(|window| window.is_visible().ok())
        .unwrap_or(false);
    if visible {
        hide_window(app, &state);
    } else if now_ms() - state.last_hidden_at.load(Ordering::Relaxed) > TOGGLE_GUARD_MS {
        show_window(app, &state);
    }
}

fn device_name() -> String {
    std::process::Command::new("scutil")
        .args(["--get", "ComputerName"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "This Mac".to_string())
}

/// `COPYBOARD_DATA_DIR` lets two instances run side by side during testing.
fn data_dir(app: &AppHandle) -> Result<PathBuf, Box<dyn std::error::Error>> {
    match std::env::var_os("COPYBOARD_DATA_DIR") {
        Some(dir) => Ok(PathBuf::from(dir)),
        None => Ok(app.path().app_data_dir()?),
    }
}

fn create_private_dir(path: &PathBuf) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
}

fn build_state(app: &AppHandle) -> Result<Arc<AppState>, Box<dyn std::error::Error>> {
    let dir = data_dir(app)?;
    let assets_dir = dir.join("assets");
    create_private_dir(&dir)?;
    create_private_dir(&assets_dir)?;
    let db = Db::open(&dir.join("copyboard.sqlite"), &device_name())?;
    let paused = db.setting("paused")?.as_deref() == Some("1");
    let max_items = db
        .setting("max_items")?
        .and_then(|value| value.parse().ok())
        .unwrap_or(DEFAULT_MAX_ITEMS);
    Ok(Arc::new(AppState {
        db: Mutex::new(db),
        assets_dir,
        paused: AtomicBool::new(paused),
        max_items: AtomicI64::new(max_items),
        previous_app: AtomicI32::new(0),
        last_hidden_at: AtomicI64::new(0),
        ignore_blur_until: AtomicI64::new(0),
        pause_item: Mutex::new(None),
    }))
}

fn build_tray(app: &AppHandle, state: &Arc<AppState>) -> tauri::Result<()> {
    // The accelerator is only shown beside the item; the global shortcut does the work.
    let open = MenuItem::with_id(app, "open", "Open CopyBoard", true, Some(SHORTCUT))?;
    let paused = state.paused.load(Ordering::Relaxed);
    let pause = CheckMenuItem::with_id(app, "pause", "Pause Capture", true, paused, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "Quit CopyBoard", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &pause, &separator, &quit])?;
    if let Ok(mut slot) = state.pause_item.lock() {
        *slot = Some(pause);
    }

    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("CopyBoard")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => toggle_window(app),
            "pause" => {
                let state = app.state::<Arc<AppState>>();
                let paused = !state.paused.load(Ordering::Relaxed);
                let _ = apply_paused(&state, paused);
                let _ = app.emit("settings-changed", ());
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_window(tray.app_handle());
            }
        });
    // Black-on-transparent glyph; as a template image macOS tints it for light/dark menu bars.
    let tray_icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?;
    tray = tray.icon(tray_icon).icon_as_template(true);
    tray.build(app)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec![AUTOSTART_ARG]),
        ))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        toggle_window(app);
                    }
                })
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            list_clips,
            get_thumbnail,
            paste_clip,
            copy_clip,
            set_pinned,
            delete_clip,
            clear_history,
            get_settings,
            set_paused,
            set_max_items,
            list_running_apps,
            add_excluded_app,
            remove_excluded_app,
            open_accessibility_settings,
            close_window,
            set_launch_at_login,
            quit_app
        ])
        .setup(|app| {
            app.set_activation_policy(ActivationPolicy::Accessory);
            let handle = app.handle().clone();
            let state = build_state(&handle)?;
            app.manage(state.clone());
            build_tray(&handle, &state)?;
            if let Err(error) = app.global_shortcut().register(SHORTCUT) {
                eprintln!("could not register {SHORTCUT}: {error}");
            }
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_visible_on_all_workspaces(true);
            }
            capture::start(handle.clone(), state.clone());
            if !std::env::args().any(|arg| arg == AUTOSTART_ARG) {
                show_window(&handle, &state);
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                let state = window.state::<Arc<AppState>>();
                hide_window(window.app_handle(), &state);
            }
            // Minimizing also loses focus; the window should stay in the Dock.
            WindowEvent::Focused(false) if !window.is_minimized().unwrap_or(false) => {
                let state = window.state::<Arc<AppState>>();
                if now_ms() >= state.ignore_blur_until.load(Ordering::Relaxed) {
                    hide_window(window.app_handle(), &state);
                }
            }
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("error while building CopyBoard")
        .run(|app, event| {
            // Opening the app again from Applications or Spotlight.
            if let RunEvent::Reopen { .. } = event {
                let state = app.state::<Arc<AppState>>();
                state
                    .ignore_blur_until
                    .store(now_ms() + REOPEN_BLUR_GRACE_MS, Ordering::Relaxed);
                show_window(app, &state);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_item_needs_a_stable_path() {
        let installed = Path::new("/Applications/CopyBoard.app/Contents/MacOS/copyboard");
        let mounted = Path::new("/Volumes/CopyBoard/CopyBoard.app/Contents/MacOS/copyboard");
        let translocated = Path::new(
            "/private/var/folders/x/AppTranslocation/ABC/d/CopyBoard.app/Contents/MacOS/copyboard",
        );
        assert!(is_stable_install_path(installed));
        assert!(!is_stable_install_path(mounted));
        assert!(!is_stable_install_path(translocated));
    }
}

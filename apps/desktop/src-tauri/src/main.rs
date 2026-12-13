//! Desktop UI for Claude Profile Manager. Tauri commands delegate to
//! [`backend::Backend`], which wraps `cpm-core`, the same core as the `cpm` CLI.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backend;
#[cfg(target_os = "macos")]
mod frames;
mod shortcuts;
mod tray;

use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use backend::{Backend, ProfileRow, Settings, SignInResult, StatusView, R};
use cpm_core::doctor::Check;
use cpm_core::manager::LaunchOutcome;
use cpm_core::{ExistingFolder, Profile, SystemPlatform};
use tauri::{AppHandle, Manager as _, RunEvent, State, WindowEvent};

type B = Arc<Backend<SystemPlatform>>;

/// Runs a core call off the UI thread (some calls wait for Claude to quit).
async fn blocking<T: Send + 'static>(
    b: &State<'_, B>,
    f: impl FnOnce(&Backend<SystemPlatform>) -> R<T> + Send + 'static,
) -> R<T> {
    let b = Arc::clone(b);
    tauri::async_runtime::spawn_blocking(move || f(&b))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn list_profiles(b: State<'_, B>) -> R<Vec<ProfileRow>> {
    blocking(&b, |b| b.list()).await
}

#[tauri::command]
async fn create_profile(
    b: State<'_, B>,
    name: String,
    slug: Option<String>,
    color: Option<String>,
    copy_mcp_from: Option<String>,
    adopt: bool,
) -> R<Profile> {
    blocking(&b, move |b| {
        b.create(name, slug, color, copy_mcp_from, adopt)
    })
    .await
}

#[tauri::command]
async fn existing_folder(
    b: State<'_, B>,
    name: String,
    slug: Option<String>,
) -> R<Option<ExistingFolder>> {
    blocking(&b, move |b| b.existing_folder(&name, slug.as_deref())).await
}

#[tauri::command]
async fn get_settings(b: State<'_, B>) -> R<Settings> {
    blocking(&b, |b| b.settings()).await
}

/// Turns an on/off setting (`window-frames`, `tray`, `shortcuts`, `dock-icons`, `launchers`)
/// on or off and applies it now.
#[tauri::command]
async fn set_setting(app: AppHandle, b: State<'_, B>, key: String, on: bool) -> R<Settings> {
    let k = key.clone();
    let s = blocking(&b, move |b| b.set_switch(&k, on)).await?;
    match key.as_str() {
        #[cfg(target_os = "macos")]
        "window-frames" => frames::REFRESH.store(true, Ordering::Relaxed),
        "tray" => tray::REFRESH.store(true, Ordering::Relaxed),
        "shortcuts" => {
            if let Err(err) = shortcuts::sync(&app, on) {
                // Keep the stored setting in line with what actually works.
                blocking(&b, move |b| b.set_switch("shortcuts", false)).await?;
                return Err(err);
            }
            // The menu shows the shortcuts next to each profile.
            tray::REFRESH.store(true, Ordering::Relaxed);
        }
        _ => {}
    }
    Ok(s)
}

#[tauri::command]
async fn suggest_slug(b: State<'_, B>, name: String) -> R<String> {
    blocking(&b, move |b| b.suggest_slug(&name)).await
}

#[tauri::command]
async fn rename_profile(b: State<'_, B>, ident: String, new_name: String) -> R<Profile> {
    blocking(&b, move |b| b.rename(&ident, &new_name)).await
}

#[tauri::command]
async fn set_color(b: State<'_, B>, ident: String, color: Option<String>) -> R<Profile> {
    blocking(&b, move |b| b.set_color(&ident, color.as_deref())).await
}

#[tauri::command]
async fn set_note(b: State<'_, B>, ident: String, note: Option<String>) -> R<Profile> {
    blocking(&b, move |b| b.set_note(&ident, note.as_deref())).await
}

#[tauri::command]
async fn terminal_setup(b: State<'_, B>, ident: String) -> R<String> {
    blocking(&b, move |b| b.terminal_setup(&ident)).await
}

#[tauri::command]
async fn delete_profile(b: State<'_, B>, ident: String, purge: bool) -> R<Profile> {
    blocking(&b, move |b| b.delete(&ident, purge)).await
}

#[tauri::command]
async fn launch_profile(b: State<'_, B>, ident: String) -> R<LaunchOutcome> {
    blocking(&b, move |b| b.launch(&ident)).await
}

#[tauri::command]
async fn get_status(b: State<'_, B>) -> R<StatusView> {
    blocking(&b, |b| b.status()).await
}

#[tauri::command]
async fn run_doctor(b: State<'_, B>) -> R<Vec<Check>> {
    blocking(&b, |b| b.doctor()).await
}

#[tauri::command]
async fn fix_relaunches(b: State<'_, B>, include_possible: bool) -> R<Vec<String>> {
    blocking(&b, move |b| b.fix(include_possible)).await
}

#[tauri::command]
async fn open_folder(b: State<'_, B>, ident: String) -> R<()> {
    blocking(&b, move |b| reveal(&b.data_dir(&ident)?)).await
}

#[tauri::command]
async fn sign_in_blockers(b: State<'_, B>, ident: String) -> R<Vec<backend::InstanceRow>> {
    blocking(&b, move |b| b.sign_in_blockers(&ident)).await
}

#[tauri::command]
async fn sign_in_begin(b: State<'_, B>, ident: String) -> R<String> {
    blocking(&b, move |b| b.sign_in_begin(&ident)).await
}

#[tauri::command]
async fn sign_in_poll(b: State<'_, B>, slug: String) -> R<Option<String>> {
    blocking(&b, move |b| b.sign_in_poll(&slug)).await
}

#[tauri::command]
async fn sign_in_finish(b: State<'_, B>, slug: String, confirmed: bool) -> R<SignInResult> {
    blocking(&b, move |b| b.sign_in_finish(&slug, confirmed)).await
}

#[tauri::command]
async fn sign_in_cancel(b: State<'_, B>, slug: String) -> R<SignInResult> {
    blocking(&b, move |b| b.sign_in_cancel(&slug)).await
}

/// Opens a folder in the OS file manager.
fn reveal(dir: &Path) -> R<()> {
    if !dir.exists() {
        return Err(format!(
            "{} does not exist yet, launch the profile once",
            dir.display()
        ));
    }
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("{program}: {e}"))
}

fn main() {
    let manager = match cpm_core::system() {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    };
    // Launchers run `<this app> launch <slug>`: open the profile and exit, with no window.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [cmd, ident] = args.as_slice() {
        if cmd == cpm_core::launchers::LAUNCH_ARG {
            match manager.launch(ident) {
                Ok(_) => std::process::exit(0),
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            }
        }
    }
    let backend: B = Arc::new(Backend::new(manager));
    let for_setup = Arc::clone(&backend);
    let app = tauri::Builder::default()
        .plugin(shortcuts::plugin())
        .manage::<B>(backend)
        .setup(move |app| {
            let handle = app.handle().clone();
            #[cfg(target_os = "macos")]
            frames::start(handle.clone(), Arc::clone(&for_setup));
            tray::start(handle.clone(), Arc::clone(&for_setup));
            let b = Arc::clone(&for_setup);
            std::thread::spawn(move || b.refresh_launchers());
            if for_setup.settings().map(|s| s.shortcuts).unwrap_or(false) {
                if let Err(e) = shortcuts::sync(&handle, true) {
                    eprintln!("shortcuts: {e}");
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // With the tray on, closing the window keeps the app (tray, shortcuts, frames) running.
            if let WindowEvent::CloseRequested { api, .. } = event {
                let tray_on = window
                    .state::<B>()
                    .settings()
                    .map(|s| s.tray)
                    .unwrap_or(false);
                if tray_on {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            list_profiles,
            create_profile,
            suggest_slug,
            existing_folder,
            get_settings,
            set_setting,
            rename_profile,
            set_color,
            set_note,
            terminal_setup,
            delete_profile,
            launch_profile,
            get_status,
            run_doctor,
            fix_relaunches,
            open_folder,
            sign_in_blockers,
            sign_in_begin,
            sign_in_poll,
            sign_in_finish,
            sign_in_cancel,
        ])
        .build(tauri::generate_context!())
        .expect("failed to start the app");
    app.run(|handle, event| match event {
        RunEvent::Exit => handle.state::<B>().cancel_all(),
        // Clicking the Dock icon while the window is hidden brings it back.
        #[cfg(target_os = "macos")]
        RunEvent::Reopen {
            has_visible_windows: false,
            ..
        } => tray::show_main(handle),
        _ => {}
    });
}

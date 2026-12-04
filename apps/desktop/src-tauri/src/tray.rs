//! Menu bar (macOS) / system tray menu: every profile with its colour and running state,
//! one click to open it. A background thread rebuilds the menu only when the list, the
//! running state or the settings change. On Windows the same loop gives profile windows
//! their coloured taskbar icon.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use cpm_core::QuickItem;
use tauri::image::Image;
use tauri::menu::{IconMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager};

use crate::shortcuts;
use crate::B;

const ID: &str = "cpm";
const POLL: Duration = Duration::from_secs(2);
const TICK: Duration = Duration::from_millis(200);

/// Set to rebuild the menu right away (after a setting changed).
pub static REFRESH: AtomicBool = AtomicBool::new(false);

/// What the menu shows. Rebuilt only when this changes.
#[derive(Clone, PartialEq)]
pub struct TrayState {
    pub on: bool,
    pub shortcuts: bool,
    pub items: Vec<QuickItem>,
}

pub fn start(app: AppHandle, backend: B) {
    std::thread::spawn(move || {
        let mut shown: Option<TrayState> = None;
        loop {
            let forced = REFRESH.swap(false, Ordering::Relaxed);
            // New Claude windows appear at any time, so they're tagged on every poll.
            #[cfg(windows)]
            backend.tag_windows();
            if let Ok(state) = backend.tray_state() {
                if forced || shown.as_ref() != Some(&state) {
                    if let Err(e) = apply(&app, &state) {
                        eprintln!("tray: {e}");
                    }
                    shown = Some(state);
                }
            }
            let mut waited = Duration::ZERO;
            while waited < POLL && !REFRESH.load(Ordering::Relaxed) {
                std::thread::sleep(TICK);
                waited += TICK;
            }
        }
    });
}

fn apply(app: &AppHandle, state: &TrayState) -> tauri::Result<()> {
    if !state.on {
        app.remove_tray_by_id(ID);
        return Ok(());
    }
    let menu = build_menu(app, state)?;
    if let Some(tray) = app.tray_by_id(ID) {
        return tray.set_menu(Some(menu));
    }
    let builder = TrayIconBuilder::with_id(ID)
        .tooltip("Claude Profiles")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(on_menu_event);
    // macOS menu bar icons are monochrome templates that follow the bar's colour.
    #[cfg(target_os = "macos")]
    let builder = builder.icon_templated(menu_bar_icon());
    #[cfg(not(target_os = "macos"))]
    let builder = match app.default_window_icon() {
        Some(icon) => builder.icon(icon.clone()),
        None => builder,
    };
    builder.build(app)?;
    Ok(())
}

fn build_menu(app: &AppHandle, state: &TrayState) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::new(app)?;
    for item in &state.items {
        let text = match &item.note {
            Some(n) => format!("{} — {n}", item.name),
            None => item.name.clone(),
        };
        let accel = item
            .shortcut
            .filter(|_| state.shortcuts)
            .map(shortcuts::accelerator);
        let entry = IconMenuItem::with_id(
            app,
            format!("p:{}", item.slug),
            text,
            true,
            Some(dot(item.color.as_deref(), item.running)),
            accel,
        )?;
        menu.append(&entry)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(
        app,
        "new",
        "New profile…",
        true,
        None::<&str>,
    )?)?;
    menu.append(&MenuItem::with_id(
        app,
        "show",
        "Open Claude Profiles",
        true,
        None::<&str>,
    )?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?)?;
    Ok(menu)
}

fn on_menu_event(app: &AppHandle, event: MenuEvent) {
    match event.id().as_ref() {
        "show" => show_main(app),
        "new" => {
            show_main(app);
            let _ = app.emit("new-profile", ());
        }
        "quit" => app.exit(0),
        id => {
            if let Some(slug) = id.strip_prefix("p:") {
                launch(app, slug.to_string());
            }
        }
    }
}

/// Opens or brings a profile forward off the UI thread. Errors show in the main window.
pub fn launch(app: &AppHandle, slug: String) {
    let app = app.clone();
    let backend = Arc::clone(app.state::<B>().inner());
    std::thread::spawn(move || {
        if let Err(e) = backend.launch(&slug) {
            show_main(&app);
            let _ = app.emit("app-error", e);
        }
        REFRESH.store(true, Ordering::Relaxed);
    });
}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// A round menu icon in the profile's colour: filled while running, a ring when stopped.
fn dot(hex: Option<&str>, running: bool) -> Image<'static> {
    let (r, g, b) = hex.and_then(parse_hex).unwrap_or((0x8b, 0x8f, 0x96));
    let size = 32u32;
    let c = size as f32 / 2.0;
    let outer = 11.5f32;
    let inner = if running { 0.0 } else { 7.5 };
    let mut px = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let d = ((x as f32 + 0.5 - c).powi(2) + (y as f32 + 0.5 - c).powi(2)).sqrt();
            // One pixel of anti-aliasing on each edge.
            let cover = (outer + 0.5 - d).clamp(0.0, 1.0) * (d - inner + 0.5).clamp(0.0, 1.0);
            px.extend_from_slice(&[r, g, b, (cover * 255.0) as u8]);
        }
    }
    Image::new_owned(px, size, size)
}

fn parse_hex(hex: &str) -> Option<(u8, u8, u8)> {
    let v = u32::from_str_radix(hex, 16).ok()?;
    (hex.len() == 6).then_some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// Three small circles, black on transparent (a template image: macOS recolours it).
#[cfg(target_os = "macos")]
fn menu_bar_icon() -> Image<'static> {
    let size = 44u32;
    let centres = [(13.0f32, 15.0f32), (31.0, 15.0), (22.0, 31.0)];
    let radius = 7.0f32;
    let mut px = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let cover = centres
                .iter()
                .map(|&(cx, cy)| {
                    let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
                    (radius + 0.5 - d).clamp(0.0, 1.0)
                })
                .fold(0.0f32, f32::max);
            px.extend_from_slice(&[0, 0, 0, (cover * 255.0) as u8]);
        }
    }
    Image::new_owned(px, size, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dots_are_filled_or_rings() {
        let filled = dot(Some("4a7bd0"), true);
        let ring = dot(Some("4a7bd0"), false);
        let centre = |img: &Image| img.rgba()[((16 * 32 + 16) * 4 + 3) as usize];
        assert_eq!(centre(&filled), 255);
        assert_eq!(centre(&ring), 0);
        assert_eq!(
            &filled.rgba()[(16 * 32 + 16) * 4..][..3],
            &[0x4a, 0x7b, 0xd0]
        );
        assert_eq!(parse_hex("zz"), None);
    }
}

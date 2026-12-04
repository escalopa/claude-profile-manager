//! Global keyboard shortcuts: ⌥⌘1…⌥⌘9 on macOS, Ctrl+Alt+1…9 elsewhere, open profile 1 to 9
//! in list order (the default profile is 1). Off by default, turned on in Settings.

use std::sync::Arc;

use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_global_shortcut::{
    Builder, Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState,
};

use crate::{tray, B};

const DIGITS: [Code; 9] = [
    Code::Digit1,
    Code::Digit2,
    Code::Digit3,
    Code::Digit4,
    Code::Digit5,
    Code::Digit6,
    Code::Digit7,
    Code::Digit8,
    Code::Digit9,
];

#[cfg(target_os = "macos")]
const MODS: Modifiers = Modifiers::ALT.union(Modifiers::SUPER);
#[cfg(not(target_os = "macos"))]
const MODS: Modifiers = Modifiers::CONTROL.union(Modifiers::ALT);

/// How the modifiers are written in the UI, before the digit.
#[cfg(target_os = "macos")]
pub const LABEL: &str = "⌥⌘";
#[cfg(not(target_os = "macos"))]
pub const LABEL: &str = "Ctrl+Alt+";

fn shortcut(n: u8) -> Shortcut {
    Shortcut::new(Some(MODS), DIGITS[usize::from(n - 1)])
}

/// The same shortcut written for a menu item, e.g. `Alt+Super+3`.
pub fn accelerator(n: u8) -> String {
    #[cfg(target_os = "macos")]
    return format!("Alt+Super+{n}");
    #[cfg(not(target_os = "macos"))]
    return format!("Ctrl+Alt+{n}");
}

pub fn plugin() -> TauriPlugin<Wry> {
    Builder::new()
        .with_handler(|app, pressed, event| {
            if event.state != ShortcutState::Pressed {
                return;
            }
            if let Some(n) = (1..=9u8).find(|&n| shortcut(n) == *pressed) {
                open_slot(app, n);
            }
        })
        .build()
}

fn open_slot(app: &AppHandle, n: u8) {
    let backend = Arc::clone(app.state::<B>().inner());
    let slug = backend
        .quick_list()
        .ok()
        .and_then(|l| l.into_iter().find(|i| i.shortcut == Some(n)))
        .map(|i| i.slug);
    if let Some(slug) = slug {
        tray::launch(app, slug);
    }
}

/// Registers or removes the shortcuts. Fails if another app already uses one of them.
pub fn sync(app: &AppHandle, on: bool) -> Result<(), String> {
    let gs = app.global_shortcut();
    gs.unregister_all().map_err(|e| e.to_string())?;
    if !on {
        return Ok(());
    }
    for n in 1..=9u8 {
        if let Err(e) = gs.register(shortcut(n)) {
            let _ = gs.unregister_all();
            return Err(format!(
                "{LABEL}{n} is already used by another app or the system ({e})"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_map_to_distinct_digits() {
        assert_eq!(shortcut(1), Shortcut::new(Some(MODS), Code::Digit1));
        assert_eq!(shortcut(9), Shortcut::new(Some(MODS), Code::Digit9));
        assert_ne!(shortcut(1), shortcut(2));
        assert!(accelerator(3).ends_with('3'));
    }
}

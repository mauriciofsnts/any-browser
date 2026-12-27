//! Menu items and the text of their shortcuts.

use crate::ui::theme;
use eframe::egui::{self, RichText, Ui};

pub fn menu_item(ui: &mut Ui, label: &str, shortcut: Option<String>) -> bool {
    let mut b = egui::Button::new(label).frame(false);
    if let Some(s) = shortcut {
        b = b.shortcut_text(RichText::new(s).color(theme::palette(ui.ctx()).tertiary));
    }
    let clicked = ui.add(b).clicked();
    if clicked {
        ui.close();
    }
    clicked
}

/// Shortcut text in the platform's style: ⌘⇧N on macOS, Ctrl+Shift+N elsewhere.
pub fn sc(cmd: bool, shift: bool, key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("{}{}{}", if shift { "⇧" } else { "" }, if cmd { "⌘" } else { "" }, key)
    } else {
        let mut s = String::new();
        if cmd {
            s.push_str("Ctrl+");
        }
        if shift {
            s.push_str("Shift+");
        }
        s.push_str(key);
        s
    }
}

pub fn enter_label() -> String {
    if cfg!(target_os = "macos") { "↩".into() } else { "Enter".into() }
}

pub fn delete_label() -> String {
    if cfg!(target_os = "macos") { "⌘⌫".into() } else { "Delete".into() }
}

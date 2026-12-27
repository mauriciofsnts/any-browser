//! What a view shows when it has nothing to list.

use super::big_icon;
use crate::ui::theme;
use eframe::egui::{Align, Layout, RichText, Ui};

pub fn empty_state(ui: &mut Ui, glyph: &str, title: &str, text: &str) {
    let p = theme::palette(ui.ctx());
    ui.allocate_ui_with_layout(ui.available_size(), Layout::top_down(Align::Center), |ui| {
        ui.add_space((ui.available_height() * 0.32).max(20.0));
        big_icon(ui, glyph, 46.0, p.tertiary);
        ui.add_space(6.0);
        ui.label(RichText::new(title).font(theme::semibold(15.0)).color(p.secondary));
        if !text.is_empty() {
            ui.label(RichText::new(text).color(p.tertiary));
        }
    });
}

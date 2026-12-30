//! What a view shows when it has nothing to list.

use super::{big_icon, secondary_button};
use crate::ui::theme::{self, icon};
use eframe::egui::{Align, Layout, RichText, Spinner, Ui};

const TEXT_WIDTH: f32 = 460.0;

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

/// Says why there is nothing to show, with a button to try again. Returns
/// whether it was clicked.
pub fn error_state(ui: &mut Ui, title: &str, text: &str, button: &str, enabled: bool) -> bool {
    let p = theme::palette(ui.ctx());
    ui.allocate_ui_with_layout(ui.available_size(), Layout::top_down(Align::Center), |ui| {
        ui.add_space((ui.available_height() * 0.32).max(20.0));
        big_icon(ui, icon::WARNING_CIRCLE, 46.0, p.tertiary);
        ui.add_space(6.0);
        ui.label(RichText::new(title).font(theme::semibold(15.0)).color(p.secondary));
        ui.scope(|ui| {
            ui.set_max_width(TEXT_WIDTH.min(ui.available_width()));
            ui.label(RichText::new(text).color(p.tertiary));
        });
        ui.add_space(12.0);
        ui.add_enabled_ui(enabled, |ui| secondary_button(ui, button)).inner.clicked()
    })
    .inner
}

pub fn loading_state(ui: &mut Ui, text: &str) {
    let p = theme::palette(ui.ctx());
    ui.allocate_ui_with_layout(ui.available_size(), Layout::top_down(Align::Center), |ui| {
        ui.add_space((ui.available_height() * 0.38).max(20.0));
        ui.add(Spinner::new().size(24.0).color(p.tertiary));
        ui.add_space(8.0);
        ui.label(RichText::new(text).color(p.secondary));
    });
}

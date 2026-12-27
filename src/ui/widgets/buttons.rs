//! Push buttons and toolbar buttons.

use crate::ui::theme::{blend, ic, palette, semibold};
use eframe::egui::{self, Color32, CornerRadius, Response, RichText, Sense, Stroke, Ui, vec2};

/// A borderless toolbar button: icon only, rounded highlight on hover.
pub fn tool_button(ui: &mut Ui, glyph: &str, tooltip: &str, enabled: bool) -> Response {
    tool_button_sized(ui, glyph, tooltip, enabled, false)
}

pub fn tool_button_sized(
    ui: &mut Ui,
    glyph: &str,
    tooltip: &str,
    enabled: bool,
    active: bool,
) -> Response {
    let p = palette(ui.ctx());
    let size = vec2(30.0, 26.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    if ui.is_rect_visible(rect) {
        let bg = if active {
            p.sidebar_selection
        } else if enabled && resp.is_pointer_button_down_on() {
            blend(p.hover, p.hover)
        } else if enabled && resp.hovered() {
            p.hover
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
        let color = if !enabled {
            p.tertiary
        } else if active {
            p.accent
        } else {
            p.secondary
        };
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            glyph,
            ic(17.0),
            color,
        );
    }
    if tooltip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tooltip)
    }
}

/// The blue default button of a sheet or alert.
pub fn primary_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let p = palette(ui.ctx());
    let fill = if enabled { p.accent } else { p.accent.gamma_multiply(0.45) };
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(text).color(Color32::WHITE).font(semibold(13.0)))
            .fill(fill)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(6))
            .min_size(vec2(76.0, 26.0)),
    )
}

pub fn destructive_button(ui: &mut Ui, text: &str) -> Response {
    let p = palette(ui.ctx());
    ui.add(
        egui::Button::new(RichText::new(text).color(Color32::WHITE).font(semibold(13.0)))
            .fill(p.danger)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(6))
            .min_size(vec2(76.0, 26.0)),
    )
}

pub fn secondary_button(ui: &mut Ui, text: &str) -> Response {
    ui.add(egui::Button::new(text).min_size(vec2(76.0, 26.0)))
}

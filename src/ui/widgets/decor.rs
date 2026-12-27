//! Symbols and lines that only decorate.

use crate::ui::theme::{ic, palette};
use eframe::egui::{Color32, RichText, Sense, Stroke, Ui, vec2};

/// Large symbol used in alerts and empty states.
pub fn big_icon(ui: &mut Ui, glyph: &str, size: f32, color: Color32) {
    ui.label(RichText::new(glyph).font(ic(size)).color(color));
}

pub fn separator(ui: &mut Ui) {
    let p = palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, p.separator));
}

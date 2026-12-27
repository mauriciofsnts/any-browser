//! Label and value rows, as in an info panel.

use crate::ui::theme::Palette;
use eframe::egui::{self, Align, Layout, RichText, Ui};

pub fn info_grid(ui: &mut Ui, p: &Palette, id: &str, f: impl FnOnce(&mut dyn FnMut(&str, String))) {
    let width = ui.available_width();
    egui::Grid::new(id).num_columns(2).spacing([10.0, 7.0]).min_col_width(70.0).show(ui, |ui| {
        let mut row = |k: &str, v: String| {
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                ui.label(RichText::new(k).small().color(p.secondary));
            });
            ui.add(egui::Label::new(RichText::new(v).small().color(p.text)).wrap().selectable(true));
            ui.end_row();
        };
        let _ = width;
        f(&mut row);
    });
}

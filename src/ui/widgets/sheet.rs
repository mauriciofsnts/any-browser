//! Sheets (modal dialogs that drop from the toolbar) and their parts.

use crate::ui::theme::palette;
use eframe::egui::{self, Align2, Color32, CornerRadius, Margin, RichText, Stroke, Ui, vec2};

pub fn sheet<R>(ctx: &egui::Context, id: &str, width: f32, add: impl FnOnce(&mut Ui) -> R) -> egui::ModalResponse<R> {
    let area = egui::Modal::default_area(egui::Id::unique(id)).anchor(Align2::CENTER_TOP, vec2(0.0, 70.0));
    egui::Modal::new(egui::Id::unique(id))
        .area(area)
        .frame(sheet_frame(ctx))
        .backdrop_color(Color32::from_black_alpha(if palette(ctx).dark { 110 } else { 60 }))
        .show(ctx, |ui| {
            ui.set_width(width);
            add(ui)
        })
}

/// Frame for sheets (modal dialogs that drop from the toolbar).
pub fn sheet_frame(ctx: &egui::Context) -> egui::Frame {
    let p = palette(ctx);
    egui::Frame::NONE
        .fill(p.sheet)
        .corner_radius(CornerRadius::same(12))
        .stroke(Stroke::new(1.0, p.separator))
        .inner_margin(Margin::same(20))
        .shadow(ctx.global_style().visuals.window_shadow)
}

/// The row of buttons at the bottom of a sheet, laid out from the right. Its
/// height is fixed: a plain `with_layout` fills whatever height the sheet had
/// in the last frame, which kept a sheet big after its content shrank.
pub fn sheet_footer<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let size = vec2(ui.available_width(), 26.0);
    ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), add).inner
}

/// Right-aligned form label of a fixed width, followed by the control.
pub fn form_row(ui: &mut Ui, label: &str, label_width: f32, add: impl FnOnce(&mut Ui)) {
    let p = palette(ui.ctx());
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            vec2(label_width, 26.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.label(RichText::new(label).color(p.text));
            },
        );
        add(ui);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme;
    use eframe::egui::{Rect, pos2};

    /// A sheet that grew for a long error goes back to its size without it.
    #[test]
    fn sheet_shrinks_back() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let height = |extra: f32| {
            let mut h = 0.0;
            for _ in 0..4 {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 900.0))),
                    ..Default::default()
                };
                let mut out = 0.0;
                let output = ctx.run_ui(input, |ui| {
                    let r = sheet(ui.ctx(), "test", 300.0, |ui| {
                        ui.add_space(100.0 + extra);
                        sheet_footer(ui, |ui| ui.button("Salvar"));
                    });
                    out = r.response.rect.height();
                });
                output.drop_without_applying_deltas();
                h = out;
            }
            h
        };
        let small = height(0.0);
        assert!(height(400.0) >= small + 399.0);
        assert!((height(0.0) - small).abs() < 1.0);
    }
}

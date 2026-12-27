//! Progress bar and ring.

use crate::ui::theme::palette;
use eframe::egui::{self, Color32, CornerRadius, Sense, Stroke, Ui, vec2};

/// Thin rounded progress bar.
pub fn progress(ui: &mut Ui, fraction: f32, width: f32, color: Color32) {
    let p = palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(width, 4.0), Sense::hover());
    let track = if p.dark {
        Color32::from_rgb(60, 60, 64)
    } else {
        Color32::from_rgb(226, 226, 230)
    };
    ui.painter().rect_filled(rect, CornerRadius::same(2), track);
    let mut fill = rect;
    fill.set_width(rect.width() * fraction.clamp(0.0, 1.0));
    if fill.width() > 0.5 {
        ui.painter().rect_filled(fill, CornerRadius::same(2), color);
    }
}

/// Circular progress ring (drawn around the transfers toolbar button).
pub fn ring(painter: &egui::Painter, center: egui::Pos2, radius: f32, fraction: f32, color: Color32, track: Color32) {
    painter.circle_stroke(center, radius, Stroke::new(2.0, track));
    let n = 48;
    let end = (fraction.clamp(0.0, 1.0) * n as f32).round() as usize;
    if end < 1 {
        return;
    }
    let pts: Vec<egui::Pos2> = (0..=end)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2 + i as f32 / n as f32 * std::f32::consts::TAU;
            center + radius * vec2(a.cos(), a.sin())
        })
        .collect();
    painter.add(egui::Shape::line(pts, Stroke::new(2.0, color)));
}

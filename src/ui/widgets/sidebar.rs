//! Titles and rows of the sidebar.

use crate::ui::theme::{ic, palette, semibold};
use eframe::egui::{self, Color32, CornerRadius, FontId, Rect, Response, RichText, Sense, Ui, pos2, vec2};

/// Small grey uppercase-free section title, as in the Finder sidebar.
pub fn section_header(ui: &mut Ui, text: &str) {
    let p = palette(ui.ctx());
    ui.add_space(6.0);
    ui.label(RichText::new(text).font(semibold(11.0)).color(p.tertiary));
    ui.add_space(1.0);
}

/// A row of the sidebar: icon + label, rounded highlight when selected.
pub fn sidebar_item(
    ui: &mut Ui,
    glyph: &str,
    glyph_color: Option<Color32>,
    label: &str,
    selected: bool,
) -> Response {
    let p = palette(ui.ctx());
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let bg = if selected {
            p.sidebar_selection
        } else if resp.hovered() {
            p.hover
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
        let icon_pos = pos2(rect.left() + 18.0, rect.center().y);
        ui.painter().text(
            icon_pos,
            egui::Align2::CENTER_CENTER,
            glyph,
            ic(16.0),
            glyph_color.unwrap_or(p.accent),
        );
        let text_rect = Rect::from_min_max(pos2(rect.left() + 34.0, rect.top()), rect.max);
        let galley = ui.painter().layout(
            label.to_string(),
            FontId::proportional(13.0),
            p.text,
            text_rect.width() - 6.0,
        );
        let galley = if galley.rows.len() > 1 {
            // Truncate long names with an ellipsis.
            let mut job = egui::text::LayoutJob::simple_singleline(
                label.to_string(),
                FontId::proportional(13.0),
                p.text,
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width(text_rect.width() - 6.0);
            ui.ctx().fonts_mut(|f| f.layout_job(job))
        } else {
            galley
        };
        ui.painter().galley(
            pos2(text_rect.left(), rect.center().y - galley.size().y / 2.0),
            galley,
            p.text,
        );
    }
    resp
}

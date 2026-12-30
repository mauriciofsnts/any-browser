//! The icon view.

use crate::app::App;
use crate::app::state::{DragItems, ItemAction};
use crate::app::views::{item_response, rename_editor};
use crate::ui::file_kind;
use crate::ui::theme::{self, Palette};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Rect, Sense, Stroke, Ui, pos2, vec2,
};

impl App {
    pub(super) fn icon_grid(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        let pad = 14.0;
        let cell_h = 118.0;
        let avail = ui.available_rect_before_wrap();
        let cols = (((avail.width() - pad * 2.0) / 104.0).floor() as usize).max(1);
        let cell_w = (avail.width() - pad * 2.0) / cols as f32;
        self.grid_cols = cols;
        let n = self.view.len();
        let rows = n.div_ceil(cols);

        // Empty space: clears the selection, offers the folder's actions.
        let bg = ui.interact(avail, ui.scope_id().with("grid_bg"), Sense::click());
        if bg.clicked() {
            self.selected.clear();
            self.cursor = None;
            if self.rename.is_some() {
                self.commit_rename();
            }
        }
        bg.context_menu(|ui| {
            ui.set_min_width(200.0);
            self.actions_menu(ui, &[]);
        });

        let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if let Some(offset) = self.scroll_start.take() {
            area = area.vertical_scroll_offset(offset);
        }
        if let Some(vi) = self.scroll_to.take() {
            // Keep the cursor's row in view.
            let (offset, height) = self.grid_scroll;
            let top = (vi / cols) as f32 * cell_h;
            if top < offset {
                area = area.vertical_scroll_offset(top);
            } else if top + cell_h > offset + height && height > 0.0 {
                area = area.vertical_scroll_offset(top + cell_h - height + pad);
            }
        }
        let mut actions = Vec::new();
        let mut rename_done = None;
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let mut last_visible = 0;
        let out = area.show_rows(ui, cell_h, rows, |ui, range| {
            last_visible = range.end * cols;
            for r in range {
                ui.horizontal(|ui| {
                    ui.add_space(pad);
                    for c in 0..cols {
                        let vi = r * cols + c;
                        if vi >= n {
                            break;
                        }
                        let (rect, resp) = ui.allocate_exact_size(vec2(cell_w, cell_h), Sense::click_and_drag());
                        if !ui.is_rect_visible(rect) {
                            continue;
                        }
                        self.icon_cell(ui, rect, vi, &p, &mut rename_done);
                        let e = &self.entries[self.view[vi]];
                        let selected = self.selected.contains(&e.key);
                        let renaming = self.rename.as_ref().is_some_and(|r| r.key == e.key);
                        item_response(&resp, vi, selected, self.selected.len(), renaming, &mut actions);
                    if e.is_dir {
                        if let Some(items) = resp.dnd_release_payload::<DragItems>() {
                            if !items.keys.contains(&e.key) {
                                actions.push(ItemAction::DropOn(vi, items));
                            }
                        }
                    }
                        resp.context_menu(|ui| {
                            ui.set_min_width(230.0);
                            let sel = self.selected_entries();
                            let sel = if sel.is_empty() { vec![self.entries[self.view[vi]].clone()] } else { sel };
                            self.actions_menu(ui, &sel);
                        });
                    }
                });
            }
        });
        self.grid_scroll = (out.state.clamped_offset().y, out.inner_rect.height());
        // Before the actions, which may open another folder.
        self.scrolled_to(last_visible);
        self.run_item_actions(ui, actions, rename_done);
    }

    /// One item of the icon view: a big icon or thumbnail with the name under it.
    fn icon_cell(&mut self, ui: &mut Ui, rect: Rect, vi: usize, p: &Palette, rename_done: &mut Option<bool>) {
        let e = self.entries[self.view[vi]].clone();
        let selected = self.selected.contains(&e.key);
        let cut = self.clip.as_ref().is_some_and(|c| c.cut && c.keys.contains(&e.key));
        let painter = ui.painter().clone();
        let icon_rect = Rect::from_center_size(pos2(rect.center().x, rect.top() + 44.0), vec2(64.0, 64.0));
        if selected {
            painter.rect_filled(icon_rect.expand(6.0), CornerRadius::same(7), p.sidebar_selection);
        }
        let dragging = egui::DragAndDrop::payload::<DragItems>(ui.ctx());
        if e.is_dir
            && dragging.is_some_and(|d| !d.keys.contains(&e.key))
            && ui.ctx().pointer_hover_pos().is_some_and(|pos| rect.contains(pos))
        {
            painter.rect(icon_rect.expand(6.0), CornerRadius::same(7), p.accent.gamma_multiply(0.18), Stroke::new(2.0, p.accent), egui::StrokeKind::Inside);
        }
        let dim = |c: Color32| if cut { c.gamma_multiply(0.45) } else { c };
        if e.is_dir {
            painter.text(icon_rect.center(), Align2::CENTER_CENTER, egui_phosphor::fill::FOLDER, theme::icon_fill(64.0), dim(p.folder));
        } else if let Some(tex) = self.thumbnail(&e) {
            let size = tex.resolution_vec2();
            let scale = (64.0 / size.x).min(64.0 / size.y);
            let r = Rect::from_center_size(icon_rect.center(), size * scale);
            painter.rect_filled(r.expand(1.0), CornerRadius::same(2), p.separator);
            painter.image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), dim(Color32::WHITE));
        } else {
            let (g, c) = file_kind::file_glyph(&e.name);
            painter.text(icon_rect.center(), Align2::CENTER_CENTER, g, theme::ic(54.0), dim(c.unwrap_or(p.secondary)));
        }

        let label_top = icon_rect.bottom() + 10.0;
        let width = rect.width() - 10.0;
        if self.rename.as_ref().is_some_and(|r| r.key == e.key) {
            let edit_rect = Rect::from_min_size(pos2(rect.center().x - width / 2.0, label_top - 2.0), vec2(width, 22.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(edit_rect), |ui| {
                if let Some(done) = rename_editor(ui, self.rename.as_mut().unwrap(), width) {
                    *rename_done = Some(done);
                }
            });
            return;
        }
        let color = if selected { Color32::WHITE } else { dim(p.text) };
        let mut job = egui::text::LayoutJob::simple(e.name.clone(), FontId::proportional(12.0), color, width);
        job.wrap.max_rows = 2;
        job.halign = Align::Center;
        let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
        let pos = pos2(rect.center().x, label_top);
        if selected {
            let r = galley.rect.translate(pos.to_vec2()).expand2(vec2(5.0, 1.5));
            painter.rect_filled(r, CornerRadius::same(4), p.selection);
        }
        painter.galley(pos, galley, color);
    }
}

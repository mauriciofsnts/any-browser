//! The gallery view.

use crate::app::App;
use crate::app::preview::{PREVIEW_TEXT_MAX, PreviewKind, preview_kind};
use crate::app::state::PreviewContent;
use crate::app::views::{item_response, rename_editor};
use crate::ui::file_kind;
use crate::ui::format::fmt_size;
use crate::ui::theme;
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Rect, RichText, Sense, Stroke, Ui, pos2,
    vec2,
};
use std::time::{Duration, Instant};

impl App {
    pub(super) fn gallery_view(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        if self.cursor.is_none() && !self.view.is_empty() {
            let first = self.selected_entries().first().and_then(|e| self.view.iter().position(|&i| self.entries[i].key == e.key));
            self.select_only(first.unwrap_or(0));
        }
        if let Some(c) = self.cursor {
            self.scrolled_to(c);
        }
        let Some(e) = self.cursor.and_then(|c| self.view.get(c)).map(|&i| self.entries[i].clone()) else {
            return;
        };
        let full = ui.available_rect_before_wrap();
        let strip_h = 96.0;
        let caption_h = 52.0;
        let preview_rect = Rect::from_min_max(full.min, pos2(full.max.x, full.max.y - strip_h - caption_h)).shrink2(vec2(28.0, 20.0));
        let caption_rect = Rect::from_min_max(pos2(full.min.x, preview_rect.max.y + 20.0), pos2(full.max.x, full.max.y - strip_h));
        let strip_rect = Rect::from_min_max(pos2(full.min.x, full.max.y - strip_h), full.max);

        // Load the big preview once the cursor settles.
        let wants_preview = !e.is_dir && !matches!(preview_kind(&e.name), PreviewKind::Unknown) || (!e.is_dir && e.size <= PREVIEW_TEXT_MAX);
        if wants_preview && self.gallery.as_ref().is_none_or(|g| g.key != e.key) {
            let due = match &self.gallery_pending {
                Some((k, at)) if *k == e.key => *at,
                _ => {
                    let at = Instant::now() + Duration::from_millis(140);
                    self.gallery_pending = Some((e.key.clone(), at));
                    at
                }
            };
            if Instant::now() >= due {
                self.gallery_pending = None;
                if let Some(q) = self.load_preview(&e) {
                    if let Some(old) = self.gallery.replace(q) {
                        self.forget_preview(&old);
                    }
                }
            } else {
                ui.ctx().request_repaint_after(due - Instant::now());
            }
        }

        let painter = ui.painter().clone();
        let big_icon = |ui: &mut Ui| {
            let (g, c, f) = if e.is_dir {
                (egui_phosphor::fill::FOLDER, p.folder, theme::icon_fill(150.0))
            } else {
                let (g, c) = file_kind::file_glyph(&e.name);
                (g, c.unwrap_or(p.secondary), theme::ic(140.0))
            };
            ui.painter().text(preview_rect.center(), Align2::CENTER_CENTER, g, f, c);
        };
        let content = self.gallery.as_ref().filter(|g| g.key == e.key).map(|g| g.content.clone());
        match content {
            Some(PreviewContent::Image(uri)) => {
                ui.put(
                    preview_rect,
                    egui::Image::new(uri)
                        .fit_to_exact_size(preview_rect.size())
                        .maintain_aspect_ratio(true)
                        .texture_options(egui::TextureOptions::LINEAR)
                        .corner_radius(4),
                );
            }
            Some(PreviewContent::Text(text, _)) => {
                let page = Rect::from_center_size(preview_rect.center(), vec2(preview_rect.width().min(620.0), preview_rect.height()));
                painter.rect(page, CornerRadius::same(6), p.field, Stroke::new(1.0, p.separator), egui::StrokeKind::Inside);
                ui.scope_builder(egui::UiBuilder::new().max_rect(page.shrink(16.0)), |ui| {
                    egui::ScrollArea::vertical().id_salt("gallery_text").auto_shrink([false, false]).show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(text).monospace().size(11.5).color(p.text)).wrap());
                    });
                });
            }
            _ => {
                // While the full image loads, show its thumbnail.
                if let Some(tex) = self.thumbnail(&e) {
                    let size = tex.resolution_vec2();
                    let scale = (preview_rect.width() / size.x).min(preview_rect.height() / size.y);
                    let r = Rect::from_center_size(preview_rect.center(), size * scale);
                    painter.image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                } else {
                    big_icon(ui);
                }
            }
        }

        // Caption: name (renamed in place) and kind and size.
        let mut rename_done = None;
        if self.rename.as_ref().is_some_and(|r| r.key == e.key) {
            let r = Rect::from_center_size(pos2(caption_rect.center().x, caption_rect.top() + 10.0), vec2(320.0, 22.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
                if let Some(done) = rename_editor(ui, self.rename.as_mut().unwrap(), 320.0) {
                    rename_done = Some(done);
                }
            });
        } else {
            painter.text(pos2(caption_rect.center().x, caption_rect.top() + 10.0), Align2::CENTER_CENTER, &e.name, theme::semibold(14.0), p.text);
        }
        let detail = if e.is_dir {
            tr!("Folder", "Pasta").to_string()
        } else {
            format!("{} — {}", file_kind::kind_label(&e.name, false), fmt_size(e.size))
        };
        painter.text(pos2(caption_rect.center().x, caption_rect.top() + 30.0), Align2::CENTER_CENTER, detail, FontId::proportional(12.0), p.secondary);

        // Strip of all items.
        painter.hline(strip_rect.x_range(), strip_rect.top(), Stroke::new(1.0, p.separator));
        let mut actions = Vec::new();
        let scroll_to = self.scroll_to.take();
        ui.scope_builder(egui::UiBuilder::new().max_rect(strip_rect.shrink2(vec2(12.0, 0.0))), |ui| {
            let mut strip = egui::ScrollArea::horizontal().id_salt("gallery_strip").auto_shrink([false, false]);
            if self.scroll_start.take().is_some() {
                strip = strip.horizontal_scroll_offset(0.0);
            }
            strip.show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for vi in 0..self.view.len() {
                        let it = self.entries[self.view[vi]].clone();
                        let selected = self.selected.contains(&it.key);
                        let (rect, resp) = ui.allocate_exact_size(vec2(68.0, 68.0), Sense::click());
                        if scroll_to == Some(vi) {
                            ui.scroll_to_rect(rect, Some(Align::Center));
                        }
                        if ui.is_rect_visible(rect) {
                            let inner = rect.shrink(4.0);
                            if it.is_dir {
                                ui.painter().text(inner.center(), Align2::CENTER_CENTER, egui_phosphor::fill::FOLDER, theme::icon_fill(48.0), p.folder);
                            } else if let Some(tex) = self.thumbnail(&it) {
                                let size = tex.resolution_vec2();
                                let scale = (inner.width() / size.x).min(inner.height() / size.y);
                                let r = Rect::from_center_size(inner.center(), size * scale);
                                ui.painter().image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                            } else {
                                let (g, c) = file_kind::file_glyph(&it.name);
                                ui.painter().text(inner.center(), Align2::CENTER_CENTER, g, theme::ic(40.0), c.unwrap_or(p.secondary));
                            }
                            if selected {
                                ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(3.0, p.accent), egui::StrokeKind::Inside);
                            }
                        }
                        let resp = resp.on_hover_text(&it.name);
                        item_response(&resp, vi, selected, self.selected.len(), true, &mut actions);
                        resp.context_menu(|ui| {
                            ui.set_min_width(230.0);
                            let sel = self.selected_entries();
                            let sel = if sel.is_empty() { vec![it.clone()] } else { sel };
                            self.actions_menu(ui, &sel);
                        });
                    }
                });
            });
        });
        ui.allocate_rect(full, Sense::hover());
        self.run_item_actions(ui, actions, rename_done);
    }
}

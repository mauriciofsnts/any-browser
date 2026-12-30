//! The path bar at the bottom.

use crate::app::App;
use crate::app::browse::parent_of;
use crate::app::state::DragItems;
use crate::core::trash;
use crate::ui::format::fmt_size;
use crate::ui::theme::{self, icon};
use eframe::egui::{self, Align, Color32, FontId, Layout, RichText, Ui};
use std::sync::Arc;

impl App {
    pub(in crate::app) fn path_bar(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        let mut go = None;
        let mut dropped: Option<(Arc<DragItems>, String)> = None;
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_space(8.0);
            if let Some(bucket) = self.bucket.clone() {
                // In search results the bar shows where the selected item lives.
                let shown = match self.selected_entries().as_slice() {
                    [one] if self.deep_search() => parent_of(&one.key),
                    _ => self.prefix.clone(),
                };
                let crumb = |ui: &mut Ui, glyph: &str, glyph_font: FontId, color: Color32, label: &str| {
                    ui.add(
                        egui::Button::new((
                            RichText::new(glyph).font(glyph_font).color(color),
                            RichText::new(label).size(11.5).color(p.secondary),
                        ))
                        .frame(false),
                    )
                };
                let r = crumb(ui, icon::HARD_DRIVES, theme::ic(12.0), p.accent, &bucket);
                if r.clicked() {
                    go = Some(String::new());
                }
                if let Some(items) = self.drop_target(ui, &r, r.rect) {
                    dropped = Some((items, String::new()));
                }
                let mut acc = String::new();
                for seg in shown.split('/').filter(|s| !s.is_empty()) {
                    acc.push_str(seg);
                    acc.push('/');
                    ui.label(RichText::new(icon::CARET_RIGHT).font(theme::ic(10.0)).color(p.tertiary));
                    let r = if acc == trash::PREFIX {
                        crumb(ui, icon::TRASH, theme::ic(12.0), p.secondary, tr!("Trash", "Lixeira"))
                    } else {
                        crumb(ui, egui_phosphor::fill::FOLDER, theme::icon_fill(12.0), p.folder, seg)
                    };
                    if r.clicked() {
                        go = Some(acc.clone());
                    }
                    if let Some(items) = self.drop_target(ui, &r, r.rect) {
                        dropped = Some((items, acc.clone()));
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(10.0);
                if self.bucket.is_some() {
                    let unknown = self.awaiting_list && self.entries.is_empty() && self.outgoing.is_none();
                    let text = if unknown { String::new() } else { self.with_shown_list(|app| app.count_label()) };
                    ui.label(RichText::new(text).size(11.5).color(p.secondary));
                }
            });
        });
        if let Some(prefix) = go {
            if prefix != self.prefix || !self.filter.is_empty() {
                self.navigate(prefix);
            }
        }
        if let (Some((items, prefix)), Some(bucket)) = (dropped, self.bucket.clone()) {
            self.drop_items(&items, bucket, prefix);
        }
    }

    /// How many items are listed or selected, and their size.
    fn count_label(&self) -> String {
        if self.list_error.is_some() {
            return String::new(); // not known, rather than zero
        }
        let n = self.view.len();
        let total: u64 = self.view.iter().map(|&i| self.entries[i].size).sum();
        let more = if self.next_page.is_some() { "+" } else { "" };
        let items = if n == 1 && more.is_empty() { "1 item".to_string() } else { trf!("{n}{more} items", "{n}{more} itens") };
        if self.in_trash() {
            // Sizes are not known in the trash listing.
            if self.selected.is_empty() { items } else { trf!("{} of {items} selected", "{} de {items} selecionado(s)", self.selected.len()) }
        } else if self.selected.is_empty() {
            format!("{items}, {}", fmt_size(total))
        } else {
            let sel = self.selected_entries();
            let s: u64 = sel.iter().map(|e| e.size).sum();
            if sel.iter().all(|e| e.is_dir) {
                trf!("{} of {items} selected", "{} de {items} selecionado(s)", sel.len())
            } else {
                trf!("{} of {items} selected, {}", "{} de {items} selecionado(s), {}", sel.len(), fmt_size(s))
            }
        }
    }
}

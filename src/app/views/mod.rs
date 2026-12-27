//! The ways to show a folder, and what they share.

mod gallery;
mod icons;
mod list;

use crate::app::App;
use crate::app::browse::SEARCH_PAGES;
use crate::app::state::{DragItems, ItemAction, Rename, SearchScope, SortColumn};
use crate::core::trash;
use crate::ui::format::group_digits;
use crate::ui::theme::{self, icon};
use crate::ui::widgets;
use eframe::egui::{self, Align, Key, Layout, Margin, RichText, Stroke, Ui};
use std::time::{Duration, Instant};

impl App {
    /// Shown while no account is connected but some are saved.
    fn disconnected_state(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        let last = self.last_account_index();
        let (mut reconnect, mut manage) = (false, false);
        ui.allocate_ui_with_layout(ui.available_size(), Layout::top_down(Align::Center), |ui| {
            ui.add_space((ui.available_height() * 0.30).max(20.0));
            widgets::big_icon(ui, icon::CLOUD_SLASH, 52.0, p.tertiary);
            ui.add_space(6.0);
            ui.label(RichText::new("Nenhuma conta conectada").font(theme::semibold(17.0)).color(p.text));
            ui.label(RichText::new("Escolha uma conta na barra lateral para ver os buckets.").color(p.secondary));
            ui.add_space(12.0);
            if let Some(i) = last {
                reconnect = widgets::primary_button(ui, &format!("Reconectar a \"{}\"", self.accounts[i].name), true).clicked();
                ui.add_space(4.0);
            }
            manage = widgets::secondary_button(ui, "Gerenciar contas…").clicked();
        });
        if reconnect {
            self.reconnect();
        }
        if manage {
            self.open_accounts_sheet();
        }
    }

    /// Says when the list does not have everything, and offers to load it.
    fn partial_bar(&mut self, ui: &mut Ui) {
        let searching = !self.searched.is_empty();
        if !self.stale && (self.next_page.is_none() || (searching && self.listing)) {
            return;
        }
        let p = theme::palette(ui.ctx());
        let n = group_digits(self.entries.len() as u64);
        let (text, button) = if self.next_page.is_none() {
            ("A lista pode estar desatualizada.".to_string(), None)
        } else if searching {
            ("A busca parou antes do fim do bucket para limitar o custo.".to_string(), Some("Continuar busca"))
        } else if !self.filter.is_empty() {
            (format!("Filtrando só os {n} itens carregados."), Some("Carregar tudo"))
        } else if self.sort != (SortColumn::Name, true) {
            (format!("Ordenando só os {n} itens carregados."), Some("Carregar tudo"))
        } else {
            (format!("{n} itens carregados. Role para ver mais."), Some("Carregar tudo"))
        };
        let (mut more, mut refresh) = (false, false);
        ui.horizontal(|ui| {
            ui.set_height(30.0);
            ui.add_space(14.0);
            ui.label(RichText::new(text).color(p.secondary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(14.0);
                if let Some(b) = button {
                    more = ui
                        .add_enabled(!self.listing, egui::Button::new(b).small())
                        .on_hover_text("Cada 1.000 itens são uma requisição cobrada pelo serviço.")
                        .clicked();
                }
                if self.stale {
                    refresh = ui.add_enabled(!self.listing, egui::Button::new("Atualizar").small()).clicked();
                }
            });
        });
        let r = ui.available_rect_before_wrap();
        ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.separator));
        if refresh {
            self.refresh_keep_selection();
        } else if more {
            self.load_more(if searching { SEARCH_PAGES } else { usize::MAX });
        }
    }

    /// The bar at the top of the trash, like Finder's.
    fn trash_bar(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        let mut empty = false;
        ui.horizontal(|ui| {
            ui.set_height(36.0);
            ui.add_space(14.0);
            ui.label(RichText::new("Lixeira").font(theme::semibold(13.0)).color(p.text));
            ui.label(RichText::new("Itens apagados deste bucket ficam aqui até você esvaziar a Lixeira.").color(p.secondary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(14.0);
                empty = ui.add_enabled(!self.entries.is_empty() && !self.read_only(), egui::Button::new("Esvaziar")).clicked();
            });
        });
        let r = ui.available_rect_before_wrap();
        ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.separator));
        if empty {
            self.ask_empty_trash();
        }
    }

    /// The bar under the toolbar while searching: where to search.
    fn search_scope_bar(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        let bucket = self.bucket.clone().unwrap_or_default();
        let at_root = self.prefix.is_empty();
        let mut scope = self.search_scope;
        if at_root && scope == SearchScope::Subfolders {
            scope = SearchScope::Bucket;
        }
        let bucket_label = format!("Todo o \"{bucket}\"");
        let mut options = vec![(SearchScope::Folder, "Esta pasta")];
        if !at_root {
            options.push((SearchScope::Subfolders, "Esta pasta e subpastas"));
        }
        options.push((SearchScope::Bucket, bucket_label.as_str()));
        ui.horizontal(|ui| {
            ui.set_height(36.0);
            ui.add_space(12.0);
            ui.label(RichText::new("Buscar em:").color(p.secondary));
            ui.add_space(4.0);
            if widgets::segmented(ui, &mut scope, &options) {
                self.set_search_scope(scope);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(14.0);
                if self.deep_search() {
                    if self.listing || self.search_due.is_some() {
                        ui.label(RichText::new("Buscando…").color(p.secondary));
                        ui.add(egui::Spinner::new().size(12.0).color(p.tertiary));
                    } else {
                        let n = self.view.len();
                        let text = if n == 1 { "1 resultado".to_string() } else { format!("{} resultados", group_digits(n as u64)) };
                        ui.label(RichText::new(text).color(p.secondary));
                    }
                }
            });
        });
        let r = ui.available_rect_before_wrap();
        ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.separator));
    }

    /// What clicks on items asked for, in any of the views.
    fn run_item_actions(&mut self, ui: &mut Ui, actions: Vec<ItemAction>, rename_done: Option<bool>) {
        if let Some(commit) = rename_done {
            if commit {
                self.commit_rename();
            } else {
                self.rename = None;
            }
        }
        let mut pending_rename: Option<(usize, Instant)> = None;
        for action in actions {
            match action {
                ItemAction::Open(vi) => {
                    self.rename = None;
                    let e = self.entries[self.view[vi]].clone();
                    // ⌘ + double-click opens a folder in a new tab, as in Finder.
                    if e.is_dir && ui.ctx().input(|i| i.modifiers.command) && !trash::is_trash_key(&e.key) {
                        if let Some(b) = self.bucket.clone() {
                            self.new_tab(Some((b, e.key)));
                        }
                    } else {
                        self.open_entry(e);
                    }
                }
                ItemAction::Drag(vi) => {
                    let key = self.entries[self.view[vi]].key.clone();
                    if !self.selected.contains(&key) {
                        self.select_only(vi);
                    }
                    if let Some(bucket) = self.bucket.clone() {
                        if !self.in_trash() && !self.read_only() {
                            let keys = self.selected_entries().into_iter().map(|e| e.key).collect();
                            egui::DragAndDrop::set_payload(ui.ctx(), DragItems { bucket, keys });
                        }
                    }
                }
                ItemAction::DropOn(vi, items) => {
                    let key = self.entries[self.view[vi]].key.clone();
                    if let Some(b) = self.bucket.clone() {
                        self.drop_items(&items, b, key);
                    }
                }
                ItemAction::Click(vi, mods) => {
                    if self.rename.is_some() {
                        self.commit_rename();
                    }
                    self.click_row(vi, mods);
                }
                ItemAction::Menu(vi) => {
                    let key = self.entries[self.view[vi]].key.clone();
                    if !self.selected.contains(&key) {
                        self.select_only(vi);
                    }
                }
                ItemAction::Rename(vi) => {
                    // Wait past the double-click window so a double-click opens instead.
                    pending_rename = Some((vi, Instant::now()));
                }
            }
        }
        if let Some((vi, _)) = pending_rename {
            let id = egui::Id::unique("pending_rename");
            ui.ctx().data_mut(|d| d.insert_temp(id, (vi, ui.ctx().input(|i| i.time))));
        }
        let id = egui::Id::unique("pending_rename");
        if let Some((vi, t)) = ui.ctx().data(|d| d.get_temp::<(usize, f64)>(id)) {
            let now = ui.ctx().input(|i| i.time);
            let dbl = ui.ctx().input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary));
            if dbl {
                ui.ctx().data_mut(|d| d.remove::<(usize, f64)>(id));
            } else if now - t > 0.5 {
                ui.ctx().data_mut(|d| d.remove::<(usize, f64)>(id));
                if self.cursor == Some(vi) && self.selected.len() == 1 && self.rename.is_none() {
                    self.start_rename();
                }
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(80));
            }
        }
    }
}

/// Turns clicks on an item into actions, the same way in every view.
fn item_response(resp: &egui::Response, vi: usize, selected: bool, n_selected: usize, renaming: bool, actions: &mut Vec<ItemAction>) {
    if resp.double_clicked() {
        actions.push(ItemAction::Open(vi));
    } else if resp.clicked() {
        let mods = resp.ctx.input(|i| i.modifiers);
        // Clicking an already selected item starts a rename, as in Finder.
        if selected && !mods.any() && n_selected == 1 && !renaming {
            actions.push(ItemAction::Rename(vi));
        } else {
            actions.push(ItemAction::Click(vi, mods));
        }
    }
    if resp.secondary_clicked() {
        actions.push(ItemAction::Menu(vi));
    }
    if resp.drag_started() {
        actions.push(ItemAction::Drag(vi));
    }
}

/// The text field for renaming in place. Returns `Some(true)` to commit and
/// `Some(false)` to cancel.
fn rename_editor(ui: &mut Ui, r: &mut Rename, width: f32) -> Option<bool> {
    let resp = ui.add(
        egui::TextEdit::singleline(&mut r.text)
            .desired_width(width)
            .margin(Margin::symmetric(4, 1)),
    );
    if r.focus {
        resp.request_focus();
        // Select the name without the extension, like Finder.
        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), resp.id) {
            let stem = if r.is_dir {
                r.text.chars().count()
            } else {
                r.text
                    .rfind('.')
                    .filter(|&i| i > 0)
                    .map(|i| r.text[..i].chars().count())
                    .unwrap_or(r.text.chars().count())
            };
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(stem),
            )));
            state.store(ui.ctx(), resp.id);
        }
        r.focus = false;
    }
    if ui.input(|i| i.key_pressed(Key::Escape)) {
        Some(false)
    } else if resp.lost_focus() {
        Some(true)
    } else {
        None
    }
}

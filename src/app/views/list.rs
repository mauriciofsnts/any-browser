//! The list view.

use crate::app::App;
use crate::app::browse::parent_of;
use crate::app::state::{DragItems, ItemAction, SortColumn, ViewMode};
use crate::app::views::{item_response, rename_editor};
use crate::i18n::{Lang, lang};
use crate::ui::file_kind;
use crate::ui::format::{fmt_date, fmt_size};
use crate::ui::theme::{self, icon};
use crate::ui::widgets;
use eframe::egui::{
    self, Align, Color32, CornerRadius, Layout, Margin, Rect, RichText, Sense, Stroke, Ui, vec2,
};
use egui_extras::{Column, TableBuilder};

impl App {
    pub(in crate::app) fn file_list(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        if self.session.is_none() && !self.accounts.is_empty() {
            self.disconnected_state(ui);
            return;
        }
        if self.session.is_none() {
            let mut add = false;
            let mut language = None;
            ui.allocate_ui_with_layout(ui.available_size(), Layout::top_down(Align::Center), |ui| {
                ui.add_space((ui.available_height() * 0.30).max(20.0));
                widgets::big_icon(ui, icon::CLOUD, 52.0, p.tertiary);
                ui.add_space(6.0);
                ui.label(RichText::new(tr!("Welcome to Any Browser", "Bem-vindo ao Any Browser")).font(theme::semibold(17.0)).color(p.text));
                ui.label(RichText::new(tr!("Connect an account from Amazon S3 or a compatible service.", "Conecte uma conta do Amazon S3 ou de um serviço compatível.")).color(p.secondary));
                ui.add_space(12.0);
                add = widgets::primary_button(ui, tr!("Add account…", "Adicionar conta…"), true).clicked();
                ui.add_space(10.0);
                for other in Lang::ALL.into_iter().filter(|l| *l != lang()) {
                    if ui.link(other.name()).clicked() {
                        language = Some(other);
                    }
                }
            });
            if language.is_some() {
                self.set_language(language);
            }
            if add {
                self.open_accounts_sheet();
            }
            return;
        }
        if self.bucket.is_none() {
            widgets::empty_state(ui, icon::HARD_DRIVES, tr!("No bucket selected", "Nenhum bucket selecionado"), tr!("Choose a bucket in the sidebar.", "Escolha um bucket na barra lateral."));
            return;
        }
        self.rebuild_view();
        let held = self.outgoing.as_ref().map(|o| o.since.elapsed());
        if let Some(elapsed) = held {
            // Its items are from the folder being left: show them, inert.
            self.fade_held_list(ui, elapsed);
        }
        self.with_shown_list(|app| app.folder_contents(ui, held.is_some()));
    }

    /// The open folder, or with `held` the one being left.
    fn folder_contents(&mut self, ui: &mut Ui, held: bool) {
        let p = theme::palette(ui.ctx());
        if !self.filter.is_empty() && !self.in_trash() {
            self.search_scope_bar(ui);
        }
        if self.in_trash() {
            self.trash_bar(ui);
        }
        self.partial_bar(ui);

        if let Some(error) = self.list_error.clone().filter(|_| self.view.is_empty()) {
            let title = if self.searched.is_empty() { tr!("Could not open the folder", "Não foi possível abrir a pasta") } else { tr!("The search failed", "A busca falhou") };
            if widgets::error_state(ui, title, &error, tr!("Try again", "Tentar de novo"), !self.listing) {
                self.start_listing(true);
            }
            return;
        }
        if self.view.is_empty() && !self.listing && self.next_page.is_some() && self.loads_by_scrolling() {
            self.load_more(1); // a page may have nothing to show
        }
        if self.view.is_empty() && self.awaiting_list && !held && self.searched.is_empty() {
            if self.listing_is_slow() {
                widgets::loading_state(ui, tr!("Loading…", "Carregando…"));
            }
            return;
        }
        let settled = held || !self.listing || (!self.awaiting_list && self.next_page.is_none());
        if self.view.is_empty() && settled {
            if !self.filter.is_empty() {
                widgets::empty_state(ui, icon::MAGNIFYING_GLASS, &trf!("No results for \"{}\"", "Nenhum resultado para \"{}\"", self.filter), "");
            } else if self.in_trash() {
                widgets::empty_state(ui, icon::TRASH, tr!("The Trash is empty", "A Lixeira está vazia"), tr!("Deleted items stay here until you empty the Trash.", "Itens apagados ficam aqui até você esvaziar a Lixeira."));
            } else {
                widgets::empty_state(ui, icon::FOLDER_OPEN, tr!("Empty folder", "Pasta vazia"), if self.read_only() { "" } else { tr!("Drag files here or click Upload.", "Arraste arquivos para cá ou clique em Enviar.") });
            }
            // Right-click on empty space still offers the folder actions.
            let resp = ui.interact(ui.max_rect(), ui.scope_id().with("empty_bg"), Sense::click());
            resp.context_menu(|ui| {
                ui.set_min_width(200.0);
                self.actions_menu(ui, &[]);
            });
            return;
        }
        match self.view_mode {
            ViewMode::Icons => return self.icon_grid(ui),
            ViewMode::Gallery => return self.gallery_view(ui),
            ViewMode::List => {}
        }

        let mut actions: Vec<ItemAction> = Vec::new();
        let mut sort_by = None;
        let row_height = 24.0;
        let n = self.view.len();
        let sort = self.sort;
        let table_x = ui.available_rect_before_wrap().x_range();
        let list_focused_color = p.selection.gamma_multiply(ui.opacity());
        let mut rename_done: Option<bool> = None;
        let mut last_visible = 0;
        let deep = self.deep_search();
        let in_trash = self.in_trash();
        let bucket_name = self.bucket.clone().unwrap_or_default();
        let dragging = egui::DragAndDrop::payload::<DragItems>(ui.ctx());

        let header = |ui: &mut Ui, label: &str, col: SortColumn, right: bool| -> bool {
            let active = sort.0 == col;
            let text = RichText::new(label)
                .size(11.5)
                .color(if active { p.text } else { p.secondary });
            let text = if active { text.font(theme::semibold(11.5)) } else { text };
            let layout = if right { Layout::right_to_left(Align::Center) } else { Layout::left_to_right(Align::Center) };
            ui.with_layout(layout, |ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                if right {
                    ui.add_space(8.0);
                }
                let mut clicked = false;
                if active && right {
                    let arrow = if sort.1 { icon::CARET_UP } else { icon::CARET_DOWN };
                    clicked |= ui.add(egui::Label::new(RichText::new(arrow).font(theme::ic(10.0)).color(p.secondary)).sense(Sense::click())).clicked();
                }
                clicked |= ui.add(egui::Label::new(text).sense(Sense::click())).clicked();
                if active && !right {
                    let arrow = if sort.1 { icon::CARET_UP } else { icon::CARET_DOWN };
                    clicked |= ui.add(egui::Label::new(RichText::new(arrow).font(theme::ic(10.0)).color(p.secondary)).sense(Sense::click())).clicked();
                }
                clicked
            })
            .inner
        };

        ui.visuals_mut().widgets.noninteractive.bg_stroke = Stroke::NONE;
        let mut table = TableBuilder::new(ui)
            .striped(false)
            .resizable(true)
            .sense(Sense::click_and_drag())
            // No vertical cell margin: rows touch, so stripes and selections form solid bands.
            .cell_margin(Margin::symmetric(4, 0))
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::remainder().at_least(180.0).clip(true))
            .column(Column::initial(168.0).at_least(90.0).clip(true))
            .column(Column::initial(90.0).at_least(60.0))
            .column(Column::initial(150.0).at_least(70.0).clip(true))
            .animate_scrolling(false);
        if let Some(offset) = self.scroll_start.take() {
            table = table.vertical_scroll_offset(offset);
        }
        if let Some(row) = self.scroll_to.take() {
            table = table.scroll_to_row(row, None);
        }
        let out = table
            .header(24.0, |mut h| {
                h.col(|ui| {
                    ui.add_space(30.0);
                    if header(ui, tr!("Name", "Nome"), SortColumn::Name, false) {
                        sort_by = Some(SortColumn::Name);
                    }
                });
                h.col(|ui| {
                    if header(ui, if in_trash { tr!("Date deleted", "Data em que foi apagado") } else { tr!("Date modified", "Data de modificação") }, SortColumn::Modified, false) {
                        sort_by = Some(SortColumn::Modified);
                    }
                });
                h.col(|ui| {
                    if header(ui, tr!("Size", "Tamanho"), SortColumn::Size, true) {
                        sort_by = Some(SortColumn::Size);
                    }
                });
                h.col(|ui| {
                    if header(ui, if deep { tr!("Location", "Local") } else { tr!("Kind", "Tipo") }, SortColumn::Kind, false) {
                        sort_by = Some(SortColumn::Kind);
                    }
                });
            })
            .body(|mut body| {
                let top = body.max_rect().top();
                body.ui_mut().painter().hline(table_x, top, Stroke::new(1.0, p.separator));
                body.rows(row_height, n, |mut row| {
                    let vi = row.index();
                    last_visible = last_visible.max(vi);
                    let e = &self.entries[self.view[vi]];
                    let selected = self.selected.contains(&e.key);
                    let cut = self.clip.as_ref().is_some_and(|c| c.cut && c.keys.contains(&e.key));
                    let renaming = self.rename.as_ref().is_some_and(|r| r.key == e.key);
                    row.set_hovered(false);
                    let text_color = if selected { Color32::WHITE } else { p.text };
                    let secondary = if selected { Color32::from_white_alpha(210) } else { p.secondary };
                    row.col(|ui| {
                        // Row background: zebra stripes and the rounded selection.
                        let clip = ui.clip_rect();
                        let cell = ui.max_rect();
                        let full = Rect::from_x_y_ranges(table_x, cell.y_range());
                        let painter = ui.ctx().layer_painter(ui.layer_id()).with_clip_rect(Rect::from_x_y_ranges(table_x, clip.y_range()));
                        if selected {
                            // Adjacent selected rows join into one block, like Finder.
                            let sel_at = |j: usize| self.view.get(j).is_some_and(|&k| self.selected.contains(&self.entries[k].key));
                            let above = vi > 0 && sel_at(vi - 1);
                            let below = sel_at(vi + 1);
                            let r = |join: bool| if join { 0 } else { 5 };
                            let corners = CornerRadius { nw: r(above), ne: r(above), sw: r(below), se: r(below) };
                            let mut rect = full.shrink2(vec2(6.0, 0.0));
                            if !above {
                                rect.min.y += 0.5;
                            }
                            if !below {
                                rect.max.y -= 0.5;
                            }
                            painter.rect_filled(rect, corners, list_focused_color);
                        } else if vi % 2 == 1 {
                            painter.rect_filled(full, CornerRadius::ZERO, p.row_alt);
                        }
                        let drop_here = e.is_dir
                            && dragging.as_ref().is_some_and(|d| !d.keys.contains(&e.key))
                            && ui.ctx().pointer_hover_pos().is_some_and(|pos| full.contains(pos));
                        if drop_here {
                            painter.rect(full.shrink2(vec2(6.0, 1.0)), CornerRadius::same(5), p.accent.gamma_multiply(0.18), Stroke::new(2.0, p.accent), egui::StrokeKind::Inside);
                        }
                        ui.add_space(10.0);
                        let (glyph, color, font) = if e.is_dir {
                            (egui_phosphor::fill::FOLDER, if selected { Color32::WHITE } else { p.folder }, theme::icon_fill(16.0))
                        } else {
                            let (g, c) = file_kind::file_glyph(&e.name);
                            (g, if selected { Color32::WHITE } else { c.unwrap_or(p.secondary) }, theme::ic(16.0))
                        };
                        let mut icon_text = RichText::new(glyph).font(font).color(color);
                        if cut {
                            icon_text = icon_text.color(color.gamma_multiply(0.45));
                        }
                        ui.label(icon_text);
                        ui.add_space(2.0);
                        if renaming {
                            let w = ui.available_width() - 8.0;
                            if let Some(done) = rename_editor(ui, self.rename.as_mut().unwrap(), w) {
                                rename_done = Some(done);
                            }
                        } else {
                            let mut t = RichText::new(&e.name).color(text_color);
                            if cut {
                                t = t.color(text_color.gamma_multiply(0.5));
                            }
                            ui.add(egui::Label::new(t).truncate().selectable(false));
                        }
                    });
                    row.col(|ui| {
                        if let Some(m) = e.modified {
                            ui.label(RichText::new(fmt_date(m)).color(secondary));
                        } else {
                            ui.label(RichText::new("--").color(secondary));
                        }
                    });
                    row.col(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(8.0);
                            let s = if e.is_dir || in_trash { "--".to_string() } else { fmt_size(e.size) };
                            ui.label(RichText::new(s).color(secondary));
                        });
                    });
                    row.col(|ui| {
                        ui.add_space(8.0);
                        if deep {
                            let parent = parent_of(&e.key);
                            let place = if parent.is_empty() { bucket_name.clone() } else { parent.trim_end_matches('/').to_string() };
                            ui.add(egui::Label::new(RichText::new(place).color(secondary)).truncate());
                        } else {
                            ui.label(RichText::new(file_kind::kind_label(&e.name, e.is_dir)).color(secondary));
                        }
                    });
                    let resp = row.response();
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
                });
            });

        self.list_scroll = out.state.clamped_offset().y;
        // Before the actions, which may open another folder.
        self.scrolled_to(last_visible);
        if let Some(col) = sort_by {
            if self.sort.0 == col {
                self.sort.1 = !self.sort.1;
            } else {
                self.sort = (col, !matches!(col, SortColumn::Modified | SortColumn::Size));
            }
            self.view_dirty = true;
        }
        self.run_item_actions(ui, actions, rename_done);

        // Click on empty space below the rows clears the selection.
        let rest = ui.available_rect_before_wrap();
        if rest.height() > 2.0 {
            let resp = ui.interact(rest, ui.scope_id().with("list_bg"), Sense::click());
            if resp.clicked() {
                self.selected.clear();
                self.cursor = None;
                if self.rename.is_some() {
                    self.commit_rename();
                }
            }
            resp.context_menu(|ui| {
                ui.set_min_width(200.0);
                self.actions_menu(ui, &[]);
            });
        }
    }
}

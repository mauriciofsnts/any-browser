//! The toolbar and its menus.

use crate::app::App;
use crate::app::state::ViewMode;
use crate::core::s3::Entry;
use crate::ui::theme::{self, icon};
use crate::ui::widgets::{self, delete_label, enter_label, menu_item, sc};
use eframe::egui::{self, Align, Key, Layout, RichText, Sense, Ui};

impl App {
    pub(in crate::app) fn toolbar(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        let sel = self.selected_entries();
        let n_sel = sel.len();
        let single_file = n_sel == 1 && !sel[0].is_dir;
        let has_bucket = self.bucket.is_some();
        let in_trash = self.in_trash();
        // Things you can add to a folder (not to the trash).
        let ro = self.read_only();
        let can_add = has_bucket && !in_trash && !ro;

        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if widgets::tool_button_sized(ui, icon::SIDEBAR_SIMPLE, tr!("Show/hide sidebar", "Mostrar/ocultar barra lateral"), true, false).clicked() {
                self.show_sidebar = !self.show_sidebar;
                self.save_ui_state();
            }
            ui.add_space(10.0);
            if widgets::tool_button(ui, icon::CARET_LEFT, &trf!("Back  {}", "Voltar  {}", sc(true, false, "[")), !self.back.is_empty()).clicked() {
                self.go_back();
            }
            if widgets::tool_button(ui, icon::CARET_RIGHT, &trf!("Forward  {}", "Avançar  {}", sc(true, false, "]")), !self.forward.is_empty()).clicked() {
                self.go_forward();
            }
            ui.add_space(10.0);

            // Title: the current folder.
            let title = match &self.bucket {
                None => self
                    .account
                    .and_then(|i| self.accounts.get(i))
                    .map(|a| a.name.clone())
                    .unwrap_or_else(|| "Any Browser".into()),
                Some(b) if self.prefix.is_empty() => b.clone(),
                Some(_) if in_trash => tr!("Trash", "Lixeira").to_string(),
                Some(_) => self.prefix.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_string(),
            };
            let title_resp = ui.add(
                egui::Label::new(RichText::new(title).font(theme::semibold(15.0)).color(p.text))
                    .truncate()
                    .sense(Sense::click()),
            );
            if has_bucket {
                title_resp.context_menu(|ui| self.path_menu(ui));
            }
            if ro {
                ui.add_space(6.0);
                let tip = tr!("Read-only: you can view and download without changing anything. Click to turn on editing", "Somente leitura: dá para ver e baixar, sem alterar nada. Clique para habilitar a edição");
                if widgets::tool_button(ui, icon::LOCK_SIMPLE, tip, true).clicked() {
                    self.ask_enable_editing();
                }
            }
            if self.listing_is_slow() || self.busy > 0 {
                ui.add_space(6.0);
                ui.add(egui::Spinner::new().size(12.0).color(p.tertiary));
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let mut q = self.filter.clone();
                let r = widgets::search_field(ui, &mut q, if in_trash { tr!("Search the Trash", "Buscar na Lixeira") } else { tr!("Search", "Buscar") }, 200.0);
                if self.focus_search {
                    r.request_focus();
                    self.focus_search = false;
                }
                if q != self.filter {
                    self.filter = q;
                    self.on_filter_changed();
                }
                if r.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                    self.filter.clear();
                    self.on_filter_changed();
                    r.surrender_focus();
                }
                ui.add_space(12.0);

                self.transfers_button(ui);
                if widgets::tool_button_sized(ui, icon::INFO, &trf!("Info  {}", "Informações  {}", sc(true, false, "I")), true, self.show_inspector).clicked() {
                    self.show_inspector = !self.show_inspector;
                    self.save_ui_state();
                }
                let more = widgets::tool_button(ui, icon::DOTS_THREE_CIRCLE, tr!("More actions", "Mais ações"), has_bucket);
                egui::Popup::menu(&more).show(|ui| {
                    ui.set_min_width(220.0);
                    self.actions_menu(ui, &sel);
                    ui.separator();
                    let check = if self.show_thumbnails { "✓" } else { "   " };
                    if menu_item(ui, &trf!("{check}  Image thumbnails", "{check}  Miniaturas das imagens"), None) {
                        self.toggle_thumbnails();
                    }
                });
                ui.add_space(6.0);
                let trash_tip = if in_trash {
                    tr!("Delete forever…", "Apagar para sempre…").to_string()
                } else {
                    trf!("Move to Trash  {}", "Mover para a Lixeira  {}", sc(true, false, "⌫"))
                };
                if widgets::tool_button(ui, icon::TRASH, &trash_tip, n_sel > 0 && !ro).clicked() {
                    self.trash_selected();
                }
                if widgets::tool_button(ui, icon::LINK, tr!("Copy share link…", "Copiar link de compartilhamento…"), single_file).clicked() {
                    if let Some(e) = sel.first() {
                        self.open_share(e);
                    }
                }
                ui.add_space(6.0);
                if widgets::tool_button(ui, icon::TRAY_ARROW_DOWN, tr!("Download", "Baixar"), n_sel > 0).clicked() {
                    self.download_selected();
                }
                let up = widgets::tool_button(ui, icon::TRAY_ARROW_UP, tr!("Upload", "Enviar"), can_add);
                egui::Popup::menu(&up).show(|ui| {
                    ui.set_min_width(180.0);
                    if menu_item(ui, tr!("Upload files…", "Enviar arquivos…"), Some(sc(true, true, "U"))) {
                        self.pick_and_upload_files();
                    }
                    if menu_item(ui, tr!("Upload folder…", "Enviar pasta…"), None) {
                        self.pick_and_upload_folder();
                    }
                });
                if widgets::tool_button(ui, icon::FOLDER_PLUS, &trf!("New folder  {}", "Nova pasta  {}", sc(true, true, "N")), can_add).clicked() {
                    self.new_folder();
                }
                ui.add_space(10.0);
                let mut mode = self.view_mode;
                let tips = [
                    trf!("List  {}", "Lista  {}", sc(true, false, "1")),
                    trf!("Icons  {}", "Ícones  {}", sc(true, false, "2")),
                    trf!("Gallery  {}", "Galeria  {}", sc(true, false, "3")),
                ];
                if widgets::icon_segmented(
                    ui,
                    &mut mode,
                    &[
                        (ViewMode::List, icon::LIST, tips[0].as_str()),
                        (ViewMode::Icons, icon::SQUARES_FOUR, tips[1].as_str()),
                        (ViewMode::Gallery, icon::SLIDESHOW, tips[2].as_str()),
                    ],
                ) {
                    self.set_view_mode(mode);
                }
            });
        });
    }

    /// The "⋯" menu and the list's context menu share these items.
    pub(in crate::app) fn actions_menu(&mut self, ui: &mut Ui, sel: &[Entry]) {
        let n = sel.len();
        let single = n == 1;
        let single_file = single && !sel[0].is_dir;
        let p = theme::palette(ui.ctx());
        let ro = self.read_only();
        if self.in_trash() {
            if n > 0 && !ro && menu_item(ui, tr!("Put back", "Pôr de volta"), None) {
                self.put_back_selected();
            }
            if single_file && menu_item(ui, tr!("Quick Look", "Visualização Rápida"), Some(tr!("Space", "Espaço").into())) {
                self.open_quicklook(&sel[0]);
            }
            if ro {
                return;
            }
            if n > 0 {
                ui.separator();
                if ui.add(egui::Button::new(RichText::new(tr!("Delete forever…", "Apagar para sempre…")).color(p.danger)).frame(false)).clicked() {
                    self.ask_delete_selected();
                    ui.close();
                }
            }
            if !self.entries.is_empty() && menu_item(ui, tr!("Empty Trash…", "Esvaziar Lixeira…"), None) {
                self.ask_empty_trash();
            }
            return;
        }
        if let Some(op) = self.undo.last().filter(|_| !ro) {
            if menu_item(ui, op.label(), Some(sc(true, false, "Z"))) {
                self.undo_last();
            }
            ui.separator();
        }
        if single && menu_item(ui, tr!("Open", "Abrir"), Some(sc(true, false, "O"))) {
            self.open_entry(sel[0].clone());
        }
        if single && sel[0].is_dir && menu_item(ui, tr!("Open in new tab", "Abrir em nova aba"), None) {
            if let Some(b) = self.bucket.clone() {
                self.new_tab(Some((b, sel[0].key.clone())));
            }
        }
        if single && self.deep_search() && menu_item(ui, tr!("Show in folder", "Mostrar na pasta"), None) {
            self.reveal(&sel[0]);
        }
        if single_file && menu_item(ui, tr!("Quick Look", "Visualização Rápida"), Some(tr!("Space", "Espaço").into())) {
            self.open_quicklook(&sel[0]);
        }
        if n > 0 && menu_item(ui, tr!("Download…", "Baixar…"), None) {
            self.download_selected();
        }
        if n > 0 && !ro {
            ui.separator();
        }
        if single && !ro && menu_item(ui, tr!("Rename", "Renomear"), Some(enter_label())) {
            self.start_rename();
        }
        if n > 0 && !ro && menu_item(ui, tr!("Copy", "Copiar"), Some(sc(true, false, "C"))) {
            self.copy_selected(false);
        }
        if n > 0 && !ro && menu_item(ui, tr!("Cut", "Recortar"), Some(sc(true, false, "X"))) {
            self.copy_selected(true);
        }
        if self.clip.is_some() {
            let label = match &self.clip {
                Some(c) if c.cut => trf!("Move {} item(s) here", "Mover {} item(ns) para cá", c.keys.len()),
                Some(c) => trf!("Paste {} item(s)", "Colar {} item(ns)", c.keys.len()),
                None => String::new(),
            };
            if menu_item(ui, &label, Some(sc(true, false, "V"))) {
                self.paste();
            }
        }
        if single_file {
            ui.separator();
            if menu_item(ui, tr!("Copy share link…", "Copiar link de compartilhamento…"), None) {
                self.open_share(&sel[0]);
            }
            if menu_item(ui, tr!("Get info", "Obter informações"), Some(sc(true, false, "I"))) {
                self.show_inspector = true;
                self.save_ui_state();
            }
        }
        if single && menu_item(ui, tr!("Copy path", "Copiar caminho"), Some(sc(true, true, "C"))) {
            self.ctx.copy_text(sel[0].key.clone());
            self.toast_info(tr!("Path copied", "Caminho copiado"));
        }
        if n > 0 || !ro {
            ui.separator();
        }
        if !ro && menu_item(ui, tr!("New folder", "Nova pasta"), Some(sc(true, true, "N"))) {
            self.new_folder();
        }
        if !ro && menu_item(ui, tr!("Upload files…", "Enviar arquivos…"), Some(sc(true, true, "U"))) {
            self.pick_and_upload_files();
        }
        if menu_item(ui, tr!("Sync folder…", "Sincronizar pasta…"), None) {
            self.open_sync_sheet();
        }
        if n > 0 && !ro {
            ui.separator();
            if menu_item(ui, tr!("Move to Trash", "Mover para a Lixeira"), Some(delete_label())) {
                self.trash_selected();
            }
            if ui
                .add(egui::Button::new(RichText::new(tr!("Delete forever…", "Apagar para sempre…")).color(p.danger)).frame(false))
                .clicked()
            {
                self.ask_delete_selected();
                ui.close();
            }
        }
    }

    fn path_menu(&mut self, ui: &mut Ui) {
        let Some(bucket) = self.bucket.clone() else { return };
        let mut acc = String::new();
        let mut items = vec![(bucket.clone(), String::new())];
        for seg in self.prefix.split('/').filter(|s| !s.is_empty()) {
            acc.push_str(seg);
            acc.push('/');
            items.push((seg.to_string(), acc.clone()));
        }
        for (label, prefix) in items.into_iter().rev() {
            if ui.add(egui::Button::new(label.as_str()).frame(false)).clicked() {
                self.navigate(prefix);
                ui.close();
            }
        }
    }
}

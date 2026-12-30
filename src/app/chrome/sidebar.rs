//! The sidebar with accounts and buckets.

use crate::app::App;
use crate::app::state::{Confirm, ConfirmAction, DragItems, Input, InputAction};
use crate::core::trash;
use crate::i18n::Lang;
use crate::ui::theme::{self, icon};
use crate::ui::widgets::{self, menu_item, sc};
use eframe::egui::{self, Align, Align2, Layout, RichText, Ui, pos2};
use std::sync::Arc;

impl App {
    pub(in crate::app) fn sidebar(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        ui.add_space(8.0);
        widgets::section_header(ui, tr!("Account", "Conta"));
        let current = self.account.and_then(|i| self.accounts.get(i)).cloned();
        let label = match &current {
            Some(a) => a.name.clone(),
            None if self.accounts.is_empty() => tr!("Add account…", "Adicionar conta…").into(),
            None => tr!("Choose account…", "Escolher conta…").into(),
        };
        let glyph = match &current {
            Some(a) if a.read_only => icon::LOCK_SIMPLE,
            Some(_) => icon::CLOUD,
            None => icon::CLOUD_SLASH,
        };
        let resp = widgets::sidebar_item(ui, glyph, None, &label, false);
        {
            // Chevron to show this opens a menu.
            ui.painter().text(
                pos2(resp.rect.right() - 12.0, resp.rect.center().y),
                Align2::CENTER_CENTER,
                icon::CARET_UP_DOWN,
                theme::ic(12.0),
                p.tertiary,
            );
        }
        if self.accounts.is_empty() {
            if resp.clicked() {
                self.open_accounts_sheet();
            }
        } else {
            let mut chosen = None;
            let mut manage = false;
            let mut language = None;
            let (mut reconnect, mut disconnect, mut toggle, mut remove) = (false, false, false, false);
            egui::Popup::menu(&resp).show(|ui| {
                ui.set_min_width(resp.rect.width().max(200.0));
                for (i, a) in self.accounts.iter().enumerate() {
                    let check = if self.account == Some(i) { "✓" } else { "   " };
                    if ui
                        .add(egui::Button::new(format!("{check}  {}", a.name)).frame(false))
                        .clicked()
                    {
                        chosen = Some(i);
                        ui.close();
                    }
                }
                ui.separator();
                if let Some(a) = &current {
                    toggle = menu_item(ui, if a.read_only { tr!("Turn on editing…", "Habilitar edição…") } else { tr!("Go back to read-only", "Voltar para somente leitura") }, None);
                    ui.separator();
                    reconnect = menu_item(ui, tr!("Reconnect", "Reconectar"), None);
                    disconnect = menu_item(ui, tr!("Disconnect", "Desconectar"), None);
                    remove = menu_item(ui, tr!("Remove account…", "Remover conta…"), None);
                    ui.separator();
                }
                if menu_item(ui, tr!("Manage accounts…", "Gerenciar contas…"), Some(sc(true, false, ","))) {
                    manage = true;
                }
                ui.menu_button(tr!("Language", "Idioma"), |ui| {
                    let options = std::iter::once(None).chain(Lang::ALL.map(Some));
                    for option in options {
                        let name = option.map_or(tr!("Same as the system", "Igual ao sistema"), Lang::name);
                        let check = if self.language == option { "✓" } else { "   " };
                        if menu_item(ui, &format!("{check}  {name}"), None) {
                            language = Some(option);
                        }
                    }
                });
            });
            if let Some(i) = chosen {
                if Some(i) != self.account {
                    self.connect(i);
                }
            }
            if let Some(option) = language {
                self.set_language(option);
            }
            if manage {
                self.open_accounts_sheet();
            }
            if toggle {
                match &current {
                    Some(a) if !a.read_only => self.set_read_only(&a.id, true),
                    _ => self.ask_enable_editing(),
                }
            }
            if reconnect {
                self.reconnect();
            }
            if disconnect {
                self.disconnect();
            }
            if let Some(i) = self.account.filter(|_| remove) {
                self.ask_remove_account(i);
            }
        }

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            widgets::section_header(ui, "Buckets");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.session.is_some() {
                    if !self.read_only() && ui
                        .add(egui::Button::new(RichText::new(icon::PLUS).font(theme::ic(14.0)).color(p.secondary)).frame(false))
                        .on_hover_text(tr!("New bucket", "Novo bucket"))
                        .clicked()
                    {
                        self.input = Some(Input {
                            title: tr!("New bucket", "Novo bucket").into(),
                            message: tr!("Bucket names use lowercase letters, numbers, dots and hyphens.", "Nomes de bucket usam letras minúsculas, números, pontos e hífens.").into(),
                            value: String::new(),
                            button: tr!("Create", "Criar").into(),
                            action: InputAction::NewBucket,
                            focus: true,
                        });
                    }
                    if self.buckets_loading {
                        ui.add(egui::Spinner::new().size(10.0).color(p.tertiary));
                    }
                }
            });
        });
        if self.session.is_none() {
            ui.label(RichText::new(tr!("No account connected", "Nenhuma conta conectada")).small().color(p.tertiary));
            return;
        }
        if self.buckets.len() > 8 {
            ui.add_space(2.0);
            widgets::search_field(ui, &mut self.bucket_filter, tr!("Filter", "Filtrar"), ui.available_width());
            ui.add_space(4.0);
        }
        if let Some(e) = &self.connection_error {
            ui.label(RichText::new(tr!("Could not connect", "Não foi possível conectar")).small().color(p.danger)).on_hover_text(e);
            if !self.buckets_loading && ui.link(RichText::new(tr!("Try again", "Tentar de novo")).small()).clicked() {
                self.reconnect();
            }
        } else if !self.buckets_loading && self.buckets.is_empty() {
            ui.label(RichText::new(tr!("No buckets", "Nenhum bucket")).small().color(p.tertiary));
        }
        let filter = self.bucket_filter.to_lowercase();
        let ro = self.read_only();
        let mut open = None;
        let mut delete = None;
        let mut go_trash = false;
        let mut empty_trash = false;
        let mut dropped: Option<(Arc<DragItems>, String, String)> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for b in &self.buckets {
                if !filter.is_empty() && !b.name.to_lowercase().contains(&filter) {
                    continue;
                }
                let selected = self.bucket.as_deref() == Some(b.name.as_str());
                let resp = widgets::sidebar_item(ui, icon::HARD_DRIVES, None, &b.name, selected);
                if resp.clicked() {
                    open = Some(b.name.clone());
                }
                if let Some(items) = self.drop_target(ui, &resp, resp.rect) {
                    dropped = Some((items, b.name.clone(), String::new()));
                }
                let resp = match b.created {
                    Some(c) => resp.on_hover_text(trf!(
                        "{}\nCreated on {}", "{}\nCriado em {}",
                        b.name,
                        c.with_timezone(&chrono::Local).format(tr!("%b %-d, %Y", "%d/%m/%Y"))
                    )),
                    None => resp,
                };
                resp.context_menu(|ui| {
                    ui.set_min_width(180.0);
                    if menu_item(ui, tr!("Open", "Abrir"), None) {
                        open = Some(b.name.clone());
                    }
                    if menu_item(ui, tr!("Copy name", "Copiar nome"), None) {
                        ui.ctx().copy_text(b.name.clone());
                    }
                    if ro {
                        return;
                    }
                    ui.separator();
                    if ui
                        .add(egui::Button::new(RichText::new(tr!("Delete bucket…", "Apagar bucket…")).color(p.danger)).frame(false))
                        .clicked()
                    {
                        delete = Some(b.name.clone());
                        ui.close();
                    }
                });
            }
            if let Some(b) = self.bucket.clone() {
                ui.add_space(12.0);
                widgets::section_header(ui, tr!("Locations", "Locais"));
                let in_trash = self.in_trash();
                let resp = widgets::sidebar_item(ui, icon::TRASH, Some(p.secondary), tr!("Trash", "Lixeira"), in_trash)
                    .on_hover_text(trf!("Items deleted from \"{b}\"", "Itens apagados de \"{b}\""));
                if let Some(items) = self.drop_target(ui, &resp, resp.rect) {
                    dropped = Some((items, b.clone(), trash::PREFIX.to_string()));
                }
                if resp.clicked() && !in_trash {
                    go_trash = true;
                }
                resp.context_menu(|ui| {
                    if menu_item(ui, tr!("Open", "Abrir"), None) {
                        go_trash = true;
                    }
                    if !ro && menu_item(ui, tr!("Empty Trash…", "Esvaziar Lixeira…"), None) {
                        empty_trash = true;
                    }
                });
            }
        });
        if go_trash {
            if let Some(b) = self.bucket.clone() {
                self.go_to(b, trash::PREFIX.to_string(), true);
            }
        }
        if empty_trash {
            self.ask_empty_trash();
        }
        if let Some((items, bucket, prefix)) = dropped {
            self.drop_items(&items, bucket, prefix);
        }
        if let Some(name) = open {
            if self.bucket.as_deref() != Some(name.as_str()) || !self.prefix.is_empty() {
                self.open_bucket(name);
            }
        }
        if let Some(name) = delete {
            self.confirm = Some(Confirm {
                title: trf!("Delete the bucket \"{name}\"?", "Apagar o bucket \"{name}\"?"),
                text: tr!("The bucket must be empty. This cannot be undone.", "O bucket precisa estar vazio. Esta ação não pode ser desfeita.").into(),
                button: tr!("Delete", "Apagar").into(),
                action: ConfirmAction::DeleteBucket(name),
            });
        }
    }
}

//! Editing the saved accounts.

use crate::app::state::AccountsSheet;
use crate::app::{App, Msg};
use crate::core::accounts::{self, Account, AccountKind};
use crate::core::s3::Session;
use crate::ui::theme::{self, icon};
use crate::ui::widgets;
use eframe::egui::{self, CornerRadius, Key, Margin, RichText, Stroke};

/// Height of the connection test result before it scrolls.
const TEST_RESULT_MAX: f32 = 72.0;

impl App {
    pub(in crate::app) fn open_accounts_sheet(&mut self) {
        let mut list = self.accounts.clone();
        if list.is_empty() {
            list.push(Account::new_blank());
        }
        self.accounts_sheet = Some(AccountsSheet {
            selected: self.account.unwrap_or(0).min(list.len() - 1),
            list,
            show_secret: false,
            testing: false,
            test_result: None,
        });
    }

    pub(super) fn accounts_sheet_ui(&mut self, ctx: &egui::Context) {
        let Some(d) = &mut self.accounts_sheet else { return };
        let p = theme::palette(ctx);
        let mut save = false;
        let mut cancel = false;
        let mut test = None;
        widgets::sheet(ctx, "accounts", 640.0, |ui| {
            ui.label(RichText::new("Contas").font(theme::bold(17.0)).color(p.text));
            ui.add_space(12.0);
            ui.horizontal_top(|ui| {
                // Source list with +/− below, like macOS settings.
                ui.vertical(|ui| {
                    egui::Frame::NONE
                        .fill(p.content)
                        .stroke(Stroke::new(1.0, p.separator))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(4))
                        .show(ui, |ui| {
                            ui.set_width(190.0);
                            ui.set_min_height(290.0);
                            egui::ScrollArea::vertical().max_height(290.0).show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                for (i, a) in d.list.iter().enumerate() {
                                    let glyph = match a.kind {
                                        AccountKind::Aws => icon::CLOUD,
                                        AccountKind::Compatible => icon::PLUGS,
                                    };
                                    let name = if a.name.trim().is_empty() { "Sem nome" } else { a.name.as_str() };
                                    if widgets::sidebar_item(ui, glyph, None, name, d.selected == i).clicked() {
                                        d.selected = i;
                                        d.test_result = None;
                                    }
                                }
                            });
                        });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        if widgets::tool_button(ui, icon::PLUS, "Adicionar conta", true).clicked() {
                            d.list.push(Account::new_blank());
                            d.selected = d.list.len() - 1;
                            d.test_result = None;
                        }
                        if widgets::tool_button(ui, icon::MINUS, "Remover conta do Any Browser", !d.list.is_empty()).clicked() {
                            d.list.remove(d.selected);
                            d.selected = d.selected.min(d.list.len().saturating_sub(1));
                            d.test_result = None;
                        }
                    });
                });
                ui.add_space(16.0);
                ui.vertical(|ui| {
                    let Some(a) = d.list.get_mut(d.selected) else {
                        ui.add_space(100.0);
                        ui.label(RichText::new("Clique em + para adicionar uma conta.").color(p.secondary));
                        return;
                    };
                    let lw = 96.0;
                    let fw = 300.0;
                    widgets::form_row(ui, "Nome:", lw, |ui| {
                        widgets::text_field(ui, &mut a.name, "Minha conta", fw);
                    });
                    widgets::form_row(ui, "Serviço:", lw, |ui| {
                        let mut k = a.kind;
                        if widgets::segmented(ui, &mut k, &[(AccountKind::Aws, "Amazon S3"), (AccountKind::Compatible, "Compatível com S3")]) {
                            a.kind = k;
                            if k == AccountKind::Compatible && a.endpoint.is_empty() {
                                a.path_style = true;
                            }
                        }
                    });
                    if a.kind == AccountKind::Compatible {
                        widgets::form_row(ui, "Endpoint:", lw, |ui| {
                            widgets::text_field(ui, &mut a.endpoint, "https://s3.exemplo.com", fw);
                        });
                    }
                    widgets::form_row(ui, "Região:", lw, |ui| {
                        widgets::text_field(ui, &mut a.region, "us-east-1", fw);
                    });
                    widgets::form_row(ui, "Access key:", lw, |ui| {
                        widgets::text_field(ui, &mut a.access_key, "AKIA…", fw);
                    });
                    widgets::form_row(ui, "Secret key:", lw, |ui| {
                        widgets::text_field_ext(ui, &mut a.secret, "", fw - 34.0, !d.show_secret);
                        let g = if d.show_secret { icon::EYE_SLASH } else { icon::EYE };
                        if widgets::tool_button(ui, g, if d.show_secret { "Ocultar" } else { "Mostrar" }, true).clicked() {
                            d.show_secret = !d.show_secret;
                        }
                    });
                    if a.kind == AccountKind::Compatible {
                        widgets::form_row(ui, "", lw, |ui| {
                            ui.checkbox(&mut a.path_style, "Endereço no estilo caminho (path-style)");
                        });
                    }
                    widgets::form_row(ui, "", lw, |ui| {
                        let text = if a.read_only {
                            "Somente leitura. Para alterar arquivos, conecte e habilite a edição no menu da conta."
                        } else {
                            "Edição habilitada. Dá para voltar para somente leitura no menu da conta."
                        };
                        ui.add(egui::Label::new(RichText::new(text).small().color(p.secondary)).wrap());
                    });
                    ui.add_space(8.0);
                    widgets::form_row(ui, "", lw, |ui| {
                        if ui.add_enabled(!d.testing, egui::Button::new("Testar conexão")).clicked() {
                            test = Some(a.clone());
                        }
                        if d.testing {
                            ui.add(egui::Spinner::new().size(14.0));
                        }
                    });
                    if let Some(r) = &d.test_result {
                        widgets::form_row(ui, "", lw, |ui| {
                            let (g, c, t) = match r {
                                Ok(m) => (egui_phosphor::fill::CHECK_CIRCLE, p.success, m.as_str()),
                                Err(e) => (egui_phosphor::fill::WARNING_CIRCLE, p.danger, e.as_str()),
                            };
                            ui.label(RichText::new(g).font(theme::icon_fill(14.0)).color(c));
                            // Some servers answer with pages of text.
                            ui.vertical(|ui| {
                                egui::ScrollArea::vertical().max_height(TEST_RESULT_MAX).show(ui, |ui| {
                                    ui.add(egui::Label::new(RichText::new(t).small().color(p.secondary)).wrap());
                                });
                            });
                        });
                    }
                    ui.add_space(6.0);
                    widgets::form_row(ui, "", lw, |ui| {
                        ui.label(
                            RichText::new("A secret key é guardada no cofre de senhas do sistema.")
                                .small()
                                .color(p.tertiary),
                        );
                    });
                });
            });
            ui.add_space(14.0);
            widgets::sheet_footer(ui, |ui| {
                if widgets::primary_button(ui, "Salvar", true).clicked() {
                    save = true;
                }
                if widgets::secondary_button(ui, "Cancelar").clicked() {
                    cancel = true;
                }
            });
        });
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            cancel = true;
        }
        if let Some(account) = test {
            d.testing = true;
            d.test_result = None;
            self.spawn(async move {
                let s = Session::new(account);
                Msg::TestConnection(s.list_buckets().await.map(|b| b.len()))
            });
        }
        if save {
            let Some(d) = &mut self.accounts_sheet else { return };
            let mut list = d.list.clone();
            let selected = d.selected;
            match accounts::save(&mut list) {
                Ok(()) => {
                    let plain = list.iter().any(|a| a.secret_in_plain_text());
                    let old = std::mem::replace(&mut self.accounts, list);
                    self.accounts_sheet = None;
                    self.accounts_changed(old, Some(selected));
                    if plain {
                        self.toast_error("Cofre de senhas indisponível: a secret key foi salva no arquivo de configuração.");
                    }
                }
                Err(e) => {
                    d.test_result = Some(Err(format!("Não foi possível salvar: {e:#}")));
                }
            }
        } else if cancel {
            self.accounts_sheet = None;
        }
    }
}

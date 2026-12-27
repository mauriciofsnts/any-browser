//! Asking before something that cannot be undone.

use crate::app::state::ConfirmAction;
use crate::app::{App, Msg};
use crate::core::trash;
use crate::ui::theme;
use crate::ui::widgets;
use eframe::egui::{self, Key, RichText};
use std::collections::HashSet;

impl App {
    pub(super) fn confirm_sheet(&mut self, ctx: &egui::Context) {
        let Some(c) = &self.confirm else { return };
        let p = theme::palette(ctx);
        let mut yes = false;
        let mut no = false;
        widgets::sheet(ctx, "confirm", 380.0, |ui| {
            ui.horizontal_top(|ui| {
                ui.label(RichText::new(egui_phosphor::fill::WARNING).font(theme::icon_fill(40.0)).color(p.warning));
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.add(egui::Label::new(RichText::new(&c.title).font(theme::bold(14.0)).color(p.text)).wrap());
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(RichText::new(&c.text).color(p.secondary)).wrap());
                });
            });
            ui.add_space(16.0);
            widgets::sheet_footer(ui, |ui| {
                if widgets::destructive_button(ui, &c.button).clicked() {
                    yes = true;
                }
                if widgets::secondary_button(ui, "Cancelar").clicked() {
                    no = true;
                }
            });
        });
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            no = true;
        }
        if ctx.input(|i| i.key_pressed(Key::Enter)) {
            yes = true;
        }
        if yes {
            if let Some(c) = self.confirm.take() {
                self.run_confirmed(c.action);
            }
        } else if no {
            self.confirm = None;
        }
    }

    fn run_confirmed(&mut self, action: ConfirmAction) {
        if let ConfirmAction::RemoveAccount(id) = &action {
            self.remove_account(id);
            return;
        }
        let Some(session) = self.session.clone() else {
            return;
        };
        match action {
            ConfirmAction::EmptyTrash(bucket) => {
                if self.in_trash() {
                    self.entries.clear();
                    self.view_dirty = true;
                    self.rebuild_view();
                }
                self.job(true, false, async move {
                    session.delete_keys(&bucket, &[trash::PREFIX.to_string()]).await?;
                    Ok("Lixeira esvaziada".into())
                });
            }
            ConfirmAction::DeleteKeys { bucket, keys } => {
                // Remove from the list right away so the UI feels instant.
                let gone: HashSet<&String> = keys.iter().collect();
                self.entries.retain(|e| {
                    !gone.contains(&e.key) && !trash::item_folder(&e.key).is_some_and(|f| gone.contains(&f))
                });
                self.selected.clear();
                self.view_dirty = true;
                self.rebuild_view();
                self.job(true, false, async move {
                    let n = session.delete_keys(&bucket, &keys).await?;
                    Ok(match n {
                        1 => "1 item apagado".into(),
                        n => format!("{n} itens apagados"),
                    })
                });
            }
            ConfirmAction::DeleteBucket(name) => {
                if self.bucket.as_deref() == Some(name.as_str()) {
                    self.bucket = None;
                    self.entries.clear();
                    self.view.clear();
                    self.view_dirty = true;
                }
                self.job(false, true, async move {
                    session.delete_bucket(&name).await?;
                    Ok(format!("Bucket \"{name}\" apagado"))
                });
            }
            ConfirmAction::DeleteVersion { bucket, key, version } => {
                self.inspector.versions = None;
                self.inspector.versions_loading = true;
                let tx = self.tx.clone();
                let ctx = self.ctx.clone();
                self.job(true, false, async move {
                    let r = session.delete_version(&bucket, &key, &version).await;
                    let _ = tx.send(Msg::Versions {
                        result: session.versions(&bucket, &key).await,
                        key,
                    });
                    ctx.request_repaint();
                    r?;
                    Ok("Versão apagada".to_string())
                });
            }
            ConfirmAction::RunSync => self.run_sync(),
            ConfirmAction::RemoveAccount(_) => {} // handled above
        }
    }
}

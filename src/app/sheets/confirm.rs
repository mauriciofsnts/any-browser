//! Asking before something that cannot be undone.

use crate::app::state::ConfirmAction;
use crate::app::{App, Msg};
use crate::core::trash;
use crate::ui::widgets;
use eframe::egui;
use std::collections::HashSet;

impl App {
    pub(super) fn confirm_sheet(&mut self, ctx: &egui::Context) {
        let Some(c) = &self.confirm else { return };
        match widgets::confirm(ctx, &c.title, &c.text, &c.button) {
            Some(true) => {
                if let Some(c) = self.confirm.take() {
                    self.run_confirmed(c.action);
                }
            }
            Some(false) => self.confirm = None,
            None => {}
        }
    }

    fn run_confirmed(&mut self, action: ConfirmAction) {
        if let ConfirmAction::RemoveAccount(id) = &action {
            self.remove_account(id);
            return;
        }
        if let ConfirmAction::EnableEditing(id) = &action {
            self.set_read_only(id, false);
            return;
        }
        // Paused transfers outlive the connection, so no session is needed.
        if let ConfirmAction::CancelTransfers(only) = action {
            self.cancel_transfers(only);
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
                    Ok(tr!("Trash emptied", "Lixeira esvaziada").into())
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
                        1 => tr!("1 item deleted", "1 item apagado").into(),
                        n => trf!("{n} items deleted", "{n} itens apagados"),
                    })
                });
            }
            ConfirmAction::DeleteBucket(name) => {
                self.visited.forget_bucket(&name);
                if self.bucket.as_deref() == Some(name.as_str()) {
                    self.bucket = None;
                    self.entries.clear();
                    self.view.clear();
                    self.view_dirty = true;
                }
                self.job(false, true, async move {
                    session.delete_bucket(&name).await?;
                    Ok(trf!("Bucket \"{name}\" deleted", "Bucket \"{name}\" apagado"))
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
                    Ok(tr!("Version deleted", "Versão apagada").to_string())
                });
            }
            ConfirmAction::RunSync => self.run_sync(),
            ConfirmAction::RemoveAccount(_) | ConfirmAction::EnableEditing(_) | ConfirmAction::CancelTransfers(_) => {} // handled above
        }
    }
}

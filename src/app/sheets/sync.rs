//! Planning and running a folder sync.

use crate::app::state::{Confirm, ConfirmAction, SyncSheet};
use crate::app::{App, Msg};
use crate::core::sync::{self, ActionKind, SyncDirection};
use crate::core::transfer::{Direction, NewTransfer};
use crate::ui::format::fmt_size;
use crate::ui::theme::{self, icon};
use crate::ui::widgets;
use eframe::egui::{self, Align, Key, Layout, RichText};
use std::path::PathBuf;

impl App {
    pub(in crate::app) fn open_sync_sheet(&mut self) {
        if self.bucket.is_some() {
            self.sync = Some(SyncSheet {
                local: String::new(),
                direction: if self.read_only() { SyncDirection::RemoteToLocal } else { SyncDirection::LocalToRemote },
                delete_extra: false,
                planning: false,
                plan: None,
                error: None,
            });
        }
    }

    fn start_sync_plan(&mut self) {
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        let Some(s) = &mut self.sync else { return };
        if s.local.trim().is_empty() {
            s.error = Some(tr!("Choose a folder on this computer.", "Escolha uma pasta do computador.").into());
            return;
        }
        let local = PathBuf::from(s.local.trim());
        if !local.is_dir() {
            if s.direction == SyncDirection::RemoteToLocal {
                if let Err(e) = std::fs::create_dir_all(&local) {
                    s.error = Some(trf!("Could not create the folder: {e}", "Não foi possível criar a pasta: {e}"));
                    return;
                }
            } else {
                s.error = Some(tr!("This folder does not exist.", "Essa pasta não existe.").into());
                return;
            }
        }
        s.planning = true;
        s.plan = None;
        s.error = None;
        let (direction, delete_extra) = (s.direction, s.delete_extra);
        let prefix = self.prefix.clone();
        self.spawn(async move {
            Msg::SyncPlan(sync::plan(&session, &bucket, &prefix, &local, direction, delete_extra).await)
        });
    }

    pub(super) fn run_sync(&mut self) {
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        let Some(plan) = self.sync.take().and_then(|s| s.plan) else {
            return;
        };
        let mut delete_remote = Vec::new();
        let mut delete_local = Vec::new();
        let mut transfers = Vec::new();
        for a in plan {
            match a.kind {
                ActionKind::Upload => transfers.push(NewTransfer::new(Direction::Upload, bucket.clone(), a.key, a.local, a.size)),
                ActionKind::Download => transfers.push(NewTransfer {
                    set_mtime: a.remote_mtime,
                    ..NewTransfer::new(Direction::Download, bucket.clone(), a.key, a.local, a.size)
                }),
                ActionKind::DeleteRemote => delete_remote.push(a.key),
                ActionKind::DeleteLocal => delete_local.push(a.local),
            }
        }
        let transfer_count = transfers.len();
        self.transfers.enqueue_all(&session, transfers);
        if !delete_remote.is_empty() || !delete_local.is_empty() {
            self.job(true, false, async move {
                let mut n = 0;
                if !delete_remote.is_empty() {
                    n += session.delete_keys(&bucket, &delete_remote).await?;
                }
                for p in delete_local {
                    if tokio::fs::remove_file(&p).await.is_ok() {
                        n += 1;
                    }
                }
                Ok(trf!("Sync: {n} item(s) deleted", "Sincronização: {n} item(ns) apagados"))
            });
        }
        if transfer_count > 0 {
            self.toast_info(trf!("Syncing {transfer_count} file(s)", "Sincronizando {transfer_count} arquivo(s)"));
        }
    }

    pub(super) fn sync_sheet(&mut self, ctx: &egui::Context) {
        let ro = self.read_only();
        let Some(s) = &mut self.sync else { return };
        let p = theme::palette(ctx);
        let picking = self.picking;
        let mut choose = false;
        let mut analyze = false;
        let mut run = false;
        let mut close = false;
        let remote = format!("{}/{}", self.bucket.as_deref().unwrap_or_default(), self.prefix);
        widgets::sheet(ctx, "sync", 560.0, |ui| {
            ui.label(RichText::new(tr!("Sync folder", "Sincronizar pasta")).font(theme::bold(15.0)).color(p.text));
            ui.add_space(12.0);
            let lw = 110.0;
            widgets::form_row(ui, tr!("On this computer:", "Neste computador:"), lw, |ui| {
                widgets::text_field(ui, &mut s.local, tr!("Choose a folder", "Escolha uma pasta"), 320.0);
                choose = ui.add_enabled(!picking && !s.planning, egui::Button::new(tr!("Choose…", "Escolher…"))).clicked();
            });
            widgets::form_row(ui, tr!("In the bucket:", "No bucket:"), lw, |ui| {
                ui.label(RichText::new(remote.as_str()).color(p.secondary));
            });
            widgets::form_row(ui, tr!("Direction:", "Direção:"), lw, |ui| {
                if ro {
                    ui.label(RichText::new(tr!("Bucket → Computer (read-only account)", "Bucket → Computador (conta somente leitura)")).color(p.secondary));
                    return;
                }
                let mut d = s.direction;
                if widgets::segmented(ui, &mut d, &[(SyncDirection::LocalToRemote, tr!("Computer → Bucket", "Computador → Bucket")), (SyncDirection::RemoteToLocal, tr!("Bucket → Computer", "Bucket → Computador"))]) {
                    s.direction = d;
                    s.plan = None;
                }
            });
            widgets::form_row(ui, "", lw, |ui| {
                if widgets::switch(ui, &mut s.delete_extra).changed() {
                    s.plan = None;
                }
                ui.label(tr!("Delete from the destination what is not in the source", "Apagar no destino o que não existe na origem"));
            });
            ui.add_space(10.0);
            if let Some(e) = &s.error {
                ui.label(RichText::new(e).color(p.danger));
            }
            if s.planning {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(14.0));
                    ui.label(RichText::new(tr!("Comparing files…", "Comparando arquivos…")).color(p.secondary));
                });
            }
            if let Some(plan) = &s.plan {
                widgets::separator(ui);
                ui.add_space(6.0);
                if plan.is_empty() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(egui_phosphor::fill::CHECK_CIRCLE).font(theme::icon_fill(16.0)).color(p.success));
                        ui.label(tr!("Up to date. Nothing to sync.", "Tudo em dia. Nada para sincronizar."));
                    });
                } else {
                    let bytes: u64 = plan.iter().filter(|a| matches!(a.kind, ActionKind::Upload | ActionKind::Download)).map(|a| a.size).sum();
                    ui.label(RichText::new(trf!("{} change(s) — {} to transfer", "{} alteração(ões) — {} para transferir", plan.len(), fmt_size(bytes))).color(p.text));
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        for a in plan.iter().take(2000) {
                            ui.horizontal(|ui| {
                                let (g, c) = match a.kind {
                                    ActionKind::Upload => (icon::TRAY_ARROW_UP, p.accent),
                                    ActionKind::Download => (icon::TRAY_ARROW_DOWN, p.accent),
                                    _ => (icon::TRASH, p.danger),
                                };
                                ui.label(RichText::new(g).font(theme::ic(14.0)).color(c));
                                ui.add(egui::Label::new(RichText::new(&a.rel).color(p.text)).truncate());
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(RichText::new(format!("{} · {}", a.reason, fmt_size(a.size))).small().color(p.secondary));
                                });
                            });
                        }
                        if plan.len() > 2000 {
                            ui.label(RichText::new(trf!("… and {} more", "… e mais {}", plan.len() - 2000)).color(p.secondary));
                        }
                    });
                }
            }
            ui.add_space(14.0);
            widgets::sheet_footer(ui, |ui| {
                let ready = s.plan.as_ref().is_some_and(|p| !p.is_empty());
                if ready {
                    if widgets::primary_button(ui, tr!("Sync", "Sincronizar"), true).clicked() {
                        run = true;
                    }
                } else if widgets::primary_button(ui, tr!("Compare", "Comparar"), !picking && !s.planning && !s.local.trim().is_empty()).clicked() {
                    analyze = true;
                }
                if widgets::secondary_button(ui, tr!("Cancel", "Cancelar")).clicked() {
                    close = true;
                }
            });
        });
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            close = true;
        }
        let deletes = s.plan.as_ref().map(|p| p.iter().filter(|a| matches!(a.kind, ActionKind::DeleteLocal | ActionKind::DeleteRemote)).count()).unwrap_or(0);
        if choose {
            self.pick(
                || rfd::AsyncFileDialog::new().pick_folder(),
                |app, dir| {
                    if let Some(s) = &mut app.sync {
                        s.local = dir.path().display().to_string();
                        s.plan = None;
                    }
                },
            );
        }
        if analyze {
            self.start_sync_plan();
        }
        if run {
            if deletes > 0 {
                self.confirm = Some(Confirm {
                    title: trf!("Delete {deletes} file(s) from the destination?", "Apagar {deletes} arquivo(s) no destino?"),
                    text: tr!("The sync will delete files that are not in the source. This cannot be undone.", "A sincronização vai apagar arquivos que não existem na origem. Esta ação não pode ser desfeita.").into(),
                    button: tr!("Sync", "Sincronizar").into(),
                    action: ConfirmAction::RunSync,
                });
            } else {
                self.run_sync();
            }
        }
        if close {
            self.sync = None;
        }
    }
}

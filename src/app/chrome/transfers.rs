//! The transfers button and its popover.

use crate::app::App;
use crate::app::state::{Confirm, ConfirmAction};
use crate::core::transfer::{Direction, Group, Status, Transfer};
use crate::ui::file_kind;
use crate::ui::format::{fmt_eta, fmt_size};
use crate::ui::theme::{self, icon};
use crate::ui::widgets;
use eframe::egui::{self, Align, Layout, RichText, Ui, vec2};
use std::cmp::Reverse;
use std::sync::Arc;
use std::time::Duration;

/// The popover is for a quick look: the rest of a long queue is in the panel.
const POPOVER_ROWS: usize = 50;

/// The queue as shown: what is running first, what ended last (latest on top).
pub(super) fn queue_order(list: &[Arc<Transfer>]) -> Vec<(Arc<Transfer>, Status)> {
    let mut queue: Vec<_> = list.iter().map(|t| (t.clone(), t.status())).collect();
    queue.sort_by_cached_key(|(t, status)| {
        let rank = match status {
            Status::Running | Status::Retrying(_) => 0,
            Status::Queued => 1,
            Status::Paused => 2,
            Status::Failed(_) => 3,
            Status::Done | Status::Cancelled => 4,
        };
        let ended = if status.finished() { *t.finished_at.lock().unwrap() } else { None };
        (rank, Reverse(ended))
    });
    queue
}

impl App {
    pub(super) fn transfers_button(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        let list = self.transfers.snapshot();
        let active: Vec<_> = list.iter().filter(|t| !t.status().finished()).collect();
        let all_paused = !active.is_empty() && active.iter().all(|t| t.status() == Status::Paused);
        let (total, done) = active.iter().fold((0u64, 0u64), |(a, b), t| {
            (
                a + t.total.load(std::sync::atomic::Ordering::Relaxed),
                b + t.done.load(std::sync::atomic::Ordering::Relaxed),
            )
        });
        let failed = list.iter().any(|t| matches!(t.status(), Status::Failed(_)));
        let resp = widgets::tool_button(ui, if active.is_empty() { icon::ARROW_CIRCLE_DOWN } else { "" }, tr!("Transfers", "Transferências"), true);
        if !active.is_empty() {
            let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
            let color = if all_paused { p.tertiary } else { p.accent };
            widgets::ring(ui.painter(), resp.rect.center(), 8.0, frac, color, p.separator);
            if !all_paused {
                ui.ctx().request_repaint_after(Duration::from_millis(120));
            }
        }
        if failed {
            ui.painter().circle_filled(resp.rect.right_top() + vec2(-6.0, 6.0), 3.5, p.danger);
        }
        egui::Popup::from_toggle_button_response(&resp)
            .id(egui::Id::unique("transfers_popup"))
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .width(380.0)
            .show(|ui| self.transfers_popover(ui));
    }

    pub(super) fn ask_cancel_transfers(&mut self, only: Option<Group>, count: usize) {
        self.confirm = Some(Confirm {
            // The other button says "Cancel", so the question uses another verb.
            title: match count {
                1 => tr!("Stop and discard 1 transfer?", "Parar e descartar 1 transferência?").into(),
                n => trf!("Stop and discard {n} transfers?", "Parar e descartar {n} transferências?"),
            },
            text: match only {
                Some(_) => tr!("What was already sent or received of these files is discarded. The other transfers go on.", "O que já foi enviado ou recebido desses arquivos é descartado. As outras transferências continuam."),
                None => tr!("Everything running, waiting or paused is cancelled, and what was already sent or received of those files is discarded. Finished files are kept.", "Tudo que está em andamento, aguardando ou pausado é cancelado, e o que já foi enviado ou recebido desses arquivos é descartado. Os arquivos concluídos ficam."),
            }
            .into(),
            button: tr!("Discard", "Descartar").into(),
            action: ConfirmAction::CancelTransfers(only),
        });
    }

    pub(in crate::app) fn cancel_transfers(&mut self, only: Option<Group>) {
        match self.transfers.cancel_all(only) {
            0 => {} // all finished while the question was open
            1 => self.toast_info(tr!("1 transfer cancelled", "1 transferência cancelada")),
            n => self.toast_info(trf!("{n} transfers cancelled", "{n} transferências canceladas")),
        }
    }

    fn transfers_popover(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        let list = self.transfers.snapshot();
        ui.set_width(380.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("Transfers", "Transferências")).font(theme::semibold(13.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let finished = list.iter().any(|t| t.status().finished());
                if ui.add_enabled(finished, egui::Button::new(tr!("Clear", "Limpar")).small()).clicked() {
                    self.transfers.clear_finished(None);
                }
                let label = if self.show_transfers { tr!("Close panel", "Fechar painel") } else { tr!("Open panel", "Abrir painel") };
                if ui.add(egui::Button::new(label).small()).clicked() {
                    self.set_show_transfers(!self.show_transfers);
                    ui.close();
                }
            });
        });
        let unfinished = list.iter().filter(|t| !t.status().finished()).count();
        if unfinished > 0 {
            ui.horizontal(|ui| {
                if list.iter().any(|t| t.status().active())
                    && ui.add(egui::Button::new(tr!("Pause all", "Pausar tudo")).small()).clicked()
                {
                    self.transfers.pause_all();
                }
                if list.iter().any(|t| t.status() == Status::Paused)
                    && ui.add(egui::Button::new(tr!("Resume all", "Retomar tudo")).small()).clicked()
                {
                    self.transfers.resume_all();
                }
                if ui.add(egui::Button::new(tr!("Cancel all…", "Cancelar tudo…")).small()).clicked() {
                    self.ask_cancel_transfers(None, unfinished);
                    ui.close();
                }
            });
        }
        widgets::separator(ui);
        if list.is_empty() {
            ui.add_space(18.0);
            ui.vertical_centered(|ui| {
                widgets::big_icon(ui, icon::ARROW_CIRCLE_DOWN, 28.0, p.tertiary);
                ui.label(RichText::new(tr!("No transfers", "Nenhuma transferência")).color(p.secondary));
            });
            ui.add_space(18.0);
            return;
        }
        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            let queue = queue_order(&list);
            for (t, status) in queue.iter().take(POPOVER_ROWS) {
                let name = t.key.rsplit('/').next().unwrap_or(&t.key);
                let done = t.done.load(std::sync::atomic::Ordering::Relaxed);
                let total = t.total.load(std::sync::atomic::Ordering::Relaxed);
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let (g, c) = file_kind::file_glyph(name);
                    ui.label(RichText::new(g).font(theme::ic(24.0)).color(c.unwrap_or(p.secondary)));
                    ui.vertical(|ui| {
                        ui.set_width(270.0);
                        ui.add(egui::Label::new(RichText::new(name).color(p.text)).truncate())
                            .on_hover_text(format!("{}/{}\n{}", t.bucket, t.key, t.local.display()));
                        match status {
                            Status::Running | Status::Queued | Status::Paused | Status::Retrying(_) => {
                                let paused = *status == Status::Paused;
                                widgets::progress(ui, t.fraction(), 270.0, if paused { p.tertiary } else { p.accent });
                                let detail = if *status == Status::Queued {
                                    tr!("Waiting…", "Aguardando…").to_string()
                                } else if paused && t.blocked() {
                                    tr!("Paused — the account is read-only", "Pausado — a conta está em somente leitura").to_string()
                                } else if paused {
                                    trf!("Paused — {} of {}", "Pausado — {} de {}", fmt_size(done), fmt_size(total))
                                } else if let Status::Retrying(n) = status {
                                    trf!("Connection failed — trying again ({n} of 5)…", "Falha na conexão — tentando de novo ({n} de 5)…")
                                } else {
                                    let speed = t.speed();
                                    let eta = if speed > 1.0 && total > done {
                                        trf!(" — {} left", " — falta {}", fmt_eta((total - done) as f64 / speed))
                                    } else {
                                        String::new()
                                    };
                                    trf!("{} of {} ({}/s){eta}", "{} de {} ({}/s){eta}", fmt_size(done), fmt_size(total), fmt_size(speed as u64))
                                };
                                ui.label(RichText::new(detail).small().color(p.secondary));
                            }
                            Status::Done => {
                                let verb = if t.direction == Direction::Upload { tr!("Uploaded", "Enviado") } else { tr!("Downloaded", "Baixado") };
                                ui.label(RichText::new(format!("{verb} — {}", fmt_size(total))).small().color(p.secondary));
                            }
                            Status::Cancelled => {
                                ui.label(RichText::new(tr!("Cancelled", "Cancelado")).small().color(p.secondary));
                            }
                            Status::Failed(e) => {
                                ui.add(egui::Label::new(RichText::new(e).small().color(p.danger)).truncate())
                                    .on_hover_text(e);
                            }
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        self.transfer_buttons(ui, t, status);
                    });
                });
                ui.add_space(4.0);
            }
            if let Some(more) = queue.len().checked_sub(POPOVER_ROWS).filter(|n| *n > 0) {
                ui.vertical_centered(|ui| {
                    if ui.link(trf!("{more} more in the panel", "Mais {more} no painel")).clicked() {
                        self.set_show_transfers(true);
                        ui.close();
                    }
                });
            }
        });
    }

    pub(super) fn set_show_transfers(&mut self, show: bool) {
        self.show_transfers = show;
        self.save_ui_state();
    }

    /// What can be done with one transfer, laid out from the right.
    pub(super) fn transfer_buttons(&mut self, ui: &mut Ui, t: &Arc<Transfer>, status: &Status) {
        if !status.finished() {
            if widgets::tool_button(ui, icon::X_CIRCLE, tr!("Cancel", "Cancelar"), true).clicked() {
                self.transfers.cancel(t);
            }
            if *status == Status::Paused {
                if widgets::tool_button(ui, icon::PLAY_CIRCLE, tr!("Resume", "Retomar"), !t.blocked()).clicked() {
                    self.transfers.resume(t);
                }
            } else if widgets::tool_button(ui, icon::PAUSE_CIRCLE, tr!("Pause", "Pausar"), true).clicked() {
                self.transfers.pause(t);
            }
        } else if matches!(status, Status::Failed(_) | Status::Cancelled) {
            if widgets::tool_button(ui, icon::X, tr!("Remove from the list", "Remover da lista"), true).clicked() {
                self.transfers.remove(t);
            }
            if widgets::tool_button(ui, icon::ARROW_CLOCKWISE, tr!("Try again", "Tentar de novo"), true).clicked() {
                self.transfers.retry(t);
            }
        } else if t.direction == Direction::Download
            && widgets::tool_button(ui, icon::MAGNIFYING_GLASS, tr!("Show in the file manager", "Mostrar no gerenciador de arquivos"), true).clicked()
        {
            if let Some(dir) = t.local.parent() {
                let _ = open::that_detached(dir);
            }
        }
    }
}

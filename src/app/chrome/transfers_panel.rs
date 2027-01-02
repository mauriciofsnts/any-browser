//! The transfers panel: the whole queue, open while browsing.

use super::transfers::queue_order;
use crate::app::App;
use crate::core::transfer::{Direction, Group, Status, Transfer};
use crate::ui::format::{fmt_eta, fmt_size};
use crate::ui::theme::{self, icon};
use crate::ui::widgets;
use eframe::egui::{self, Align, CornerRadius, Layout, Margin, Rect, RichText, Stroke, Ui, vec2};
use egui_extras::{Column, TableBuilder};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// Below this width the size and the destination are left out, and the buttons
/// go under the filter.
const WIDE: f32 = 980.0;

#[derive(Default)]
pub(in crate::app) struct TransfersPanel {
    /// `None` shows everything.
    filter: Option<Group>,
    rate: Rate,
}

/// Speed of the whole queue. Small files start and end all the time, so it is
/// measured over the total and smoothed instead of adding up each speed.
#[derive(Default)]
struct Rate {
    last: Option<(Instant, u64)>,
    speed: f64,
}

impl Rate {
    fn update(&mut self, now: Instant, moved: u64) {
        let Some((at, before)) = self.last else {
            self.last = Some((now, moved));
            return;
        };
        let secs = now.duration_since(at).as_secs_f64();
        if secs < 0.5 {
            return;
        }
        // The total goes down when transfers leave the list or start over.
        let speed = moved.saturating_sub(before) as f64 / secs;
        self.speed = if self.speed == 0.0 { speed } else { self.speed * 0.7 + speed * 0.3 };
        self.last = Some((now, moved));
    }
}

#[derive(Default)]
struct Totals {
    active: usize,
    paused: usize,
    failed: usize,
    finished: usize,
    done: usize,
    cancelled: usize,
    bytes: u64,
    bytes_done: u64,
    /// Of the active ones.
    bytes_left: u64,
    moved: u64,
}

impl Totals {
    fn of(queue: &[(Arc<Transfer>, Status)]) -> Self {
        let mut n = Totals::default();
        for (t, status) in queue {
            let total = t.total.load(Ordering::Relaxed);
            let done = t.done.load(Ordering::Relaxed);
            n.moved += t.moved();
            match status.group() {
                Group::Active => {
                    n.active += 1;
                    n.bytes_left += total.saturating_sub(done);
                }
                Group::Paused => n.paused += 1,
                Group::Failed => n.failed += 1,
                Group::Finished => n.finished += 1,
            }
            match status {
                Status::Cancelled => {
                    n.cancelled += 1;
                    continue;
                }
                Status::Done => n.done += 1,
                _ => {}
            }
            n.bytes += total;
            n.bytes_done += if *status == Status::Done { total } else { done };
        }
        n
    }

    fn count(&self, group: Option<Group>) -> usize {
        match group {
            None => self.active + self.paused + self.failed + self.finished,
            Some(Group::Active) => self.active,
            Some(Group::Paused) => self.paused,
            Some(Group::Failed) => self.failed,
            Some(Group::Finished) => self.finished,
        }
    }
}

impl App {
    pub(in crate::app) fn transfers_panel(&mut self, ui: &mut Ui) {
        // The panel takes the height of what is in it: keep the one chosen.
        ui.set_min_height(ui.available_height());
        let queue = queue_order(&self.transfers.snapshot());
        let totals = Totals::of(&queue);
        if totals.active == 0 {
            self.transfers_panel.rate = Rate::default();
        } else {
            self.transfers_panel.rate.update(Instant::now(), totals.moved);
            ui.ctx().request_repaint_after(Duration::from_millis(120));
        }
        egui::Frame::NONE.inner_margin(Margin { left: 12, right: 8, top: 6, bottom: 4 }).show(ui, |ui| {
            self.transfers_summary(ui, &totals);
            ui.add_space(2.0);
            self.transfers_actions(ui, &totals);
        });
        let filter = self.transfers_panel.filter;
        let rows: Vec<_> = queue.into_iter().filter(|(_, s)| filter.is_none_or(|g| g == s.group())).collect();
        if rows.is_empty() {
            let p = theme::palette(ui.ctx());
            ui.centered_and_justified(|ui| ui.label(RichText::new(tr!("No transfers", "Nenhuma transferência")).color(p.secondary)));
        } else {
            self.transfers_table(ui, &rows);
        }
    }

    fn transfers_summary(&mut self, ui: &mut Ui, n: &Totals) {
        let p = theme::palette(ui.ctx());
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("Transfers", "Transferências")).font(theme::semibold(13.0)).color(p.text));
            let wanted = n.count(None) - n.cancelled;
            if wanted > 0 {
                let mut parts = vec![
                    trf!("{} of {wanted} done", "{} de {wanted} concluídas", n.done),
                    trf!("{} of {}", "{} de {}", fmt_size(n.bytes_done), fmt_size(n.bytes)),
                ];
                let speed = self.transfers_panel.rate.speed;
                if n.active > 0 && speed > 1.0 {
                    parts.push(format!("{}/s", fmt_size(speed as u64)));
                    parts.push(trf!("{} left", "falta {}", fmt_eta(n.bytes_left as f64 / speed)));
                }
                ui.label(RichText::new(parts.join("  ·  ")).color(p.secondary));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::tool_button(ui, icon::X, tr!("Close panel", "Fechar painel"), true).clicked() {
                    self.set_show_transfers(false);
                }
            });
        });
    }

    /// The filter, and what can be done with everything it shows.
    fn transfers_actions(&mut self, ui: &mut Ui, n: &Totals) {
        let wide = ui.available_width() >= WIDE;
        ui.horizontal(|ui| {
            let label = |name: &str, group| match n.count(group) {
                0 => name.to_string(),
                count => format!("{name} {count}"),
            };
            let options = [
                (None, label(tr!("All", "Todas"), None)),
                (Some(Group::Active), label(tr!("Active", "Ativas"), Some(Group::Active))),
                (Some(Group::Paused), label(tr!("Paused", "Pausadas"), Some(Group::Paused))),
                (Some(Group::Failed), label(tr!("Failed", "Falhas"), Some(Group::Failed))),
                (Some(Group::Finished), label(tr!("Finished", "Encerradas"), Some(Group::Finished))),
            ];
            let options: Vec<_> = options.iter().map(|(group, text)| (*group, text.as_str())).collect();
            widgets::segmented(ui, &mut self.transfers_panel.filter, &options);

            if wide {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.transfers_bulk_buttons(ui, n));
            }
        });
        if !wide {
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 22.0), Layout::right_to_left(Align::Center), |ui| {
                self.transfers_bulk_buttons(ui, n);
            });
        }
    }

    /// What does not apply is disabled, not hidden: the queue changes by itself
    /// and a button must not move away from under the pointer.
    fn transfers_bulk_buttons(&mut self, ui: &mut Ui, n: &Totals) {
        let filter = self.transfers_panel.filter;
        let shows = |group| filter.is_none_or(|f| f == group);
        let count = |groups: &[Group]| groups.iter().filter(|g| shows(**g)).map(|g| n.count(Some(*g))).sum::<usize>();
        let button = |ui: &mut Ui, text: &str, groups: &[Group]| {
            groups.iter().any(|g| shows(*g)) && ui.add_enabled(count(groups) > 0, egui::Button::new(text).small()).clicked()
        };
        // With a filter on, "all" could be read as the whole queue.
        let cancel = if filter.is_none() { tr!("Cancel all…", "Cancelar tudo…") } else { tr!("Cancel these…", "Cancelar estas…") };
        let unfinished = [Group::Active, Group::Paused];
        if button(ui, cancel, &unfinished) {
            self.ask_cancel_transfers(filter, count(&unfinished));
        }
        if button(ui, tr!("Clear", "Limpar"), &[Group::Failed, Group::Finished]) {
            self.transfers.clear_finished(filter);
        }
        if button(ui, tr!("Retry failed", "Repetir falhas"), &[Group::Failed]) {
            self.transfers.retry_failed();
        }
        if button(ui, tr!("Resume all", "Retomar tudo"), &[Group::Paused]) {
            self.transfers.resume_all();
        }
        if button(ui, tr!("Pause all", "Pausar tudo"), &[Group::Active]) {
            self.transfers.pause_all();
        }
    }

    fn transfers_table(&mut self, ui: &mut Ui, rows: &[(Arc<Transfer>, Status)]) {
        let p = theme::palette(ui.ctx());
        let wide = ui.available_width() >= WIDE;
        let table_x = ui.available_rect_before_wrap().x_range();
        let head = |ui: &mut Ui, text: &str| {
            ui.label(RichText::new(text).size(11.5).color(p.secondary));
        };
        ui.visuals_mut().widgets.noninteractive.bg_stroke = Stroke::NONE;
        let mut table = TableBuilder::new(ui)
            .id_salt(("transfers_table", wide))
            .striped(false)
            .auto_shrink(false)
            .cell_margin(Margin::symmetric(4, 0))
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::remainder().at_least(160.0).clip(true))
            .column(Column::exact(200.0).clip(true));
        if wide {
            table = table.column(Column::exact(140.0).clip(true)).column(Column::exact(190.0).clip(true));
        }
        table
            .column(Column::exact(80.0))
            .column(Column::exact(70.0))
            .column(Column::exact(72.0))
            .header(22.0, |mut h| {
                h.col(|ui| {
                    ui.add_space(30.0);
                    head(ui, tr!("Name", "Nome"));
                });
                h.col(|ui| head(ui, tr!("Progress", "Progresso")));
                if wide {
                    h.col(|ui| head(ui, tr!("Size", "Tamanho")));
                    h.col(|ui| head(ui, tr!("Destination", "Destino")));
                }
                h.col(|ui| head(ui, tr!("Speed", "Velocidade")));
                h.col(|ui| head(ui, tr!("Left", "Falta")));
                h.col(|_| {});
            })
            .body(|mut body| {
                let top = body.max_rect().top();
                body.ui_mut().painter().hline(table_x, top, Stroke::new(1.0, p.separator));
                body.rows(28.0, rows.len(), |mut row| {
                    let i = row.index();
                    let (t, status) = &rows[i];
                    let total = t.total.load(Ordering::Relaxed);
                    let done = t.done.load(Ordering::Relaxed);
                    let speed = if *status == Status::Running { t.speed() } else { 0.0 };
                    row.col(|ui| {
                        if i % 2 == 1 {
                            let clip = Rect::from_x_y_ranges(table_x, ui.clip_rect().y_range());
                            let full = Rect::from_x_y_ranges(table_x, ui.max_rect().y_range());
                            ui.ctx().layer_painter(ui.layer_id()).with_clip_rect(clip).rect_filled(full, CornerRadius::ZERO, p.row_alt);
                        }
                        ui.add_space(8.0);
                        let (glyph, tip) = match t.direction {
                            Direction::Upload => (icon::ARROW_UP, tr!("Upload", "Envio")),
                            Direction::Download => (icon::ARROW_DOWN, tr!("Download", "Download")),
                        };
                        ui.label(RichText::new(glyph).font(theme::ic(14.0)).color(p.secondary)).on_hover_text(tip);
                        let name = t.key.rsplit('/').next().unwrap_or(&t.key);
                        ui.add(egui::Label::new(RichText::new(name).color(p.text)).truncate())
                            .on_hover_text(format!("{}/{}\n{}", t.bucket, t.key, t.local.display()));
                    });
                    row.col(|ui| transfer_state(ui, t, status));
                    if wide {
                        row.col(|ui| {
                            let size = if status.finished() || done == 0 { fmt_size(total) } else { trf!("{} of {}", "{} de {}", fmt_size(done), fmt_size(total)) };
                            ui.label(RichText::new(size).color(p.secondary));
                        });
                        row.col(|ui| {
                            ui.add(egui::Label::new(RichText::new(destination(t)).color(p.secondary)).truncate());
                        });
                    }
                    row.col(|ui| {
                        if speed > 1.0 {
                            ui.label(RichText::new(format!("{}/s", fmt_size(speed as u64))).color(p.secondary));
                        }
                    });
                    row.col(|ui| {
                        if speed > 1.0 && total > done {
                            ui.label(RichText::new(fmt_eta((total - done) as f64 / speed)).color(p.secondary));
                        }
                    });
                    row.col(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            self.transfer_buttons(ui, t, status);
                        });
                    });
                });
            });
    }
}

fn transfer_state(ui: &mut Ui, t: &Transfer, status: &Status) {
    let p = theme::palette(ui.ctx());
    let text = match status {
        Status::Running | Status::Paused => {
            let paused = *status == Status::Paused;
            widgets::progress(ui, t.fraction(), 100.0, if paused { p.tertiary } else { p.accent });
            let percent = (t.fraction() * 100.0) as u32;
            if paused && t.blocked() {
                tr!("Read-only", "Somente leitura").to_string()
            } else if paused {
                trf!("Paused {percent}%", "Pausada {percent}%")
            } else {
                format!("{percent}%")
            }
        }
        Status::Queued => tr!("Waiting…", "Aguardando…").to_string(),
        Status::Retrying(n) => trf!("Trying again ({n} of 5)…", "Tentando de novo ({n} de 5)…"),
        Status::Done if t.direction == Direction::Upload => tr!("Uploaded", "Enviado").to_string(),
        Status::Done => tr!("Downloaded", "Baixado").to_string(),
        Status::Cancelled => tr!("Cancelled", "Cancelado").to_string(),
        Status::Failed(e) => {
            ui.add(egui::Label::new(RichText::new(e).color(p.danger)).truncate()).on_hover_text(e);
            return;
        }
    };
    ui.label(RichText::new(text).color(p.secondary));
}

/// The folder a transfer writes to.
fn destination(t: &Transfer) -> String {
    match t.direction {
        Direction::Upload => match t.key.rfind('/') {
            Some(i) => format!("{}/{}", t.bucket, &t.key[..i]),
            None => t.bucket.clone(),
        },
        Direction::Download => t.local.parent().map(|d| d.display().to_string()).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_smooths_and_survives_a_smaller_total() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut rate = Rate::default();
        rate.update(at(0), 1000);
        assert_eq!(rate.speed, 0.0);
        rate.update(at(100), 9000); // too soon to tell
        assert_eq!(rate.speed, 0.0);
        rate.update(at(1000), 2000);
        assert_eq!(rate.speed, 1000.0);
        rate.update(at(2000), 4000);
        assert_eq!(rate.speed, 1300.0);
        rate.update(at(3000), 0); // the finished ones were cleared
        assert_eq!(rate.speed.round(), 910.0);
    }
}

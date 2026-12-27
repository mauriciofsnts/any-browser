//! HUD-style notifications.

use crate::app::App;
use crate::app::state::{Toast, ToastKind};
use crate::ui::theme::{self, icon};
use eframe::egui::{self, Align2, CornerRadius, Margin, RichText, Sense, Stroke, pos2};
use std::time::{Duration, Instant};

impl App {
    fn toast(&mut self, text: impl Into<String>, kind: ToastKind) {
        let secs = match kind {
            ToastKind::Error => 7,
            _ => 3,
        };
        self.toasts.push(Toast {
            text: text.into(),
            kind,
            until: Instant::now() + Duration::from_secs(secs),
            undo: false,
        });
        if self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
    }

    pub(in crate::app) fn toast_info(&mut self, text: impl Into<String>) {
        self.toast(text, ToastKind::Info);
    }

    pub(in crate::app) fn toast_ok(&mut self, text: impl Into<String>) {
        self.toast(text, ToastKind::Success);
    }

    pub(in crate::app) fn toast_error(&mut self, text: impl Into<String>) {
        self.toast(text, ToastKind::Error);
    }

    /// A notification with a "Desfazer" button, shown a little longer.
    pub(in crate::app) fn toast_undo(&mut self, text: impl Into<String>) {
        self.toast(text, ToastKind::Success);
        if let Some(t) = self.toasts.last_mut() {
            t.undo = true;
            t.until = Instant::now() + Duration::from_secs(6);
        }
    }

    pub(in crate::app) fn toasts_overlay(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.toasts.retain(|t| t.until > now);
        if self.toasts.is_empty() {
            return;
        }
        let p = theme::palette(ctx);
        let screen = ctx.content_rect();
        let mut y = screen.bottom() - 46.0;
        let mut dismiss = None;
        let mut undo_clicked = None;
        let mut hovered = false;
        for (i, t) in self.toasts.iter().enumerate().rev() {
            let (glyph, color) = match t.kind {
                ToastKind::Info => (icon::INFO, p.accent),
                ToastKind::Success => (egui_phosphor::fill::CHECK_CIRCLE, p.success),
                ToastKind::Error => (egui_phosphor::fill::WARNING_CIRCLE, p.danger),
            };
            let resp = egui::Area::new(egui::Id::unique(("toast", i)))
                .order(egui::Order::Tooltip)
                .pivot(Align2::CENTER_BOTTOM)
                .fixed_pos(pos2(screen.center().x, y))
                .interactable(true)
                .show(ctx, |ui| {
                    egui::Frame::NONE
                        .fill(p.sheet)
                        .stroke(Stroke::new(1.0, p.separator))
                        .corner_radius(CornerRadius::same(18))
                        .inner_margin(Margin::symmetric(16, 9))
                        .shadow(ctx.global_style().visuals.popup_shadow)
                        .show(ui, |ui| {
                            ui.set_max_width(560.0);
                            ui.horizontal(|ui| {
                                let f = if matches!(t.kind, ToastKind::Info) { theme::ic(16.0) } else { theme::icon_fill(16.0) };
                                ui.label(RichText::new(glyph).font(f).color(color));
                                ui.add(egui::Label::new(RichText::new(&t.text).color(p.text)).wrap());
                                if t.undo {
                                    ui.add_space(6.0);
                                    if ui
                                        .add(egui::Button::new(RichText::new("Desfazer").font(theme::semibold(13.0)).color(p.accent)).frame(false))
                                        .clicked()
                                    {
                                        undo_clicked = Some(i);
                                    }
                                }
                            });
                        });
                })
                .response;
            if resp.interact(Sense::click()).clicked() {
                dismiss = Some(i);
            }
            hovered |= resp.hovered();
            y -= resp.rect.height() + 8.0;
        }
        if let Some(i) = undo_clicked {
            self.toasts.remove(i);
            self.undo_last();
        } else if let Some(i) = dismiss {
            self.toasts.remove(i);
        }
        let next = self.toasts.iter().map(|t| t.until).min();
        if let Some(n) = next {
            ctx.request_repaint_after(n.saturating_duration_since(Instant::now()));
        }
        if hovered {
            // Keep notifications on screen while the pointer is over them.
            for t in &mut self.toasts {
                t.until = t.until.max(Instant::now() + Duration::from_millis(800));
            }
        }
    }
}

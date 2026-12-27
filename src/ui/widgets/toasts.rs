//! HUD-style notifications, stacked at the bottom of the window.

use crate::ui::theme::{ic, icon, icon_fill, palette, semibold};
use eframe::egui::{self, Align2, CornerRadius, Margin, RichText, Sense, Stroke, pos2};
use std::time::{Duration, Instant};

/// Showing more than this drops the oldest.
const MAX: usize = 3;

#[derive(Clone, Copy, PartialEq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

struct Toast {
    text: String,
    kind: ToastKind,
    until: Instant,
    /// Label of a button in the notification.
    action: Option<&'static str>,
}

#[derive(Default)]
pub struct Toasts {
    list: Vec<Toast>,
}

impl Toasts {
    pub fn push(&mut self, text: String, kind: ToastKind, time: Duration, action: Option<&'static str>) {
        self.list.push(Toast { text, kind, until: Instant::now() + time, action });
        if self.list.len() > MAX {
            self.list.remove(0);
        }
    }

    /// Draws the notifications. Returns true when an action button was clicked.
    pub fn show(&mut self, ctx: &egui::Context) -> bool {
        let now = Instant::now();
        self.list.retain(|t| t.until > now);
        if self.list.is_empty() {
            return false;
        }
        let p = palette(ctx);
        let screen = ctx.content_rect();
        let mut y = screen.bottom() - 46.0;
        let mut dismiss = None;
        let mut acted = None;
        let mut hovered = false;
        for (i, t) in self.list.iter().enumerate().rev() {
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
                                let f = if matches!(t.kind, ToastKind::Info) { ic(16.0) } else { icon_fill(16.0) };
                                ui.label(RichText::new(glyph).font(f).color(color));
                                ui.add(egui::Label::new(RichText::new(&t.text).color(p.text)).wrap());
                                if let Some(action) = t.action {
                                    ui.add_space(6.0);
                                    if ui
                                        .add(egui::Button::new(RichText::new(action).font(semibold(13.0)).color(p.accent)).frame(false))
                                        .clicked()
                                    {
                                        acted = Some(i);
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
        if let Some(i) = acted {
            self.list.remove(i);
        } else if let Some(i) = dismiss {
            self.list.remove(i);
        }
        let next = self.list.iter().map(|t| t.until).min();
        if let Some(n) = next {
            ctx.request_repaint_after(n.saturating_duration_since(Instant::now()));
        }
        if hovered {
            // Keep notifications on screen while the pointer is over them.
            for t in &mut self.list {
                t.until = t.until.max(Instant::now() + Duration::from_millis(800));
            }
        }
        acted.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::widgets::test_ui::{context, frame};
    use eframe::egui::{Event, Modifiers, PointerButton};

    const LONG: Duration = Duration::from_secs(60);

    #[test]
    fn drops_old_and_expired() {
        let mut toasts = Toasts::default();
        for i in 0..4 {
            toasts.push(i.to_string(), ToastKind::Info, LONG, None);
        }
        assert_eq!(toasts.list.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["1", "2", "3"]);
        toasts.push("agora".into(), ToastKind::Error, Duration::ZERO, None);
        frame(&context(), vec![], |ui| toasts.show(ui.ctx()));
        assert_eq!(toasts.list.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["2", "3"]);
    }

    /// Clicks a notification at `x` pixels from its right edge.
    fn click(action: Option<&'static str>, x: f32) -> (bool, usize) {
        let ctx = context();
        let mut toasts = Toasts::default();
        toasts.push("Pasta criada".into(), ToastKind::Success, LONG, action);
        for _ in 0..3 {
            frame(&ctx, vec![], |ui| toasts.show(ui.ctx()));
        }
        let rect = ctx.memory(|m| m.area_rect(egui::Id::unique(("toast", 0usize)))).unwrap();
        let pos = pos2(rect.right() - x, rect.center().y);
        let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let mut acted = false;
        for e in [Event::PointerMoved(pos), button(true), button(false)] {
            acted |= frame(&ctx, vec![e], |ui| toasts.show(ui.ctx()));
        }
        (acted, toasts.list.len())
    }

    #[test]
    fn clicks_act_or_dismiss() {
        assert_eq!(click(Some("Desfazer"), 40.0), (true, 0));
        assert_eq!(click(None, 40.0), (false, 0));
    }
}

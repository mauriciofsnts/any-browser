//! What the app says in notifications, and for how long.

use crate::app::App;
use crate::ui::widgets::ToastKind;
use eframe::egui;
use std::time::Duration;

impl App {
    pub(in crate::app) fn toast_info(&mut self, text: impl Into<String>) {
        self.toasts.push(text.into(), ToastKind::Info, Duration::from_secs(3), None);
    }

    pub(in crate::app) fn toast_ok(&mut self, text: impl Into<String>) {
        self.toasts.push(text.into(), ToastKind::Success, Duration::from_secs(3), None);
    }

    pub(in crate::app) fn toast_error(&mut self, text: impl Into<String>) {
        self.toasts.push(text.into(), ToastKind::Error, Duration::from_secs(7), None);
    }

    /// A notification with a "Desfazer" button, shown a little longer.
    pub(in crate::app) fn toast_undo(&mut self, text: impl Into<String>) {
        self.toasts.push(text.into(), ToastKind::Success, Duration::from_secs(6), Some(tr!("Undo", "Desfazer")));
    }

    pub(in crate::app) fn toasts_overlay(&mut self, ctx: &egui::Context) {
        if self.toasts.show(ctx) {
            self.undo_last();
        }
    }
}

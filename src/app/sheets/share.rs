//! Creating a temporary link.

use crate::app::state::ShareSheet;
use crate::app::{App, Msg};
use crate::core::s3::Entry;
use crate::ui::theme;
use crate::ui::widgets;
use eframe::egui::{self, CornerRadius, Key, Margin, RichText, Stroke};
use std::time::Duration;

impl App {
    pub(in crate::app) fn open_share(&mut self, entry: &Entry) {
        let Some(bucket) = self.bucket.clone() else {
            return;
        };
        self.share = Some(ShareSheet {
            bucket,
            key: entry.key.clone(),
            hours: 24,
            url: None,
            loading: false,
            error: None,
        });
        self.generate_link();
    }

    fn generate_link(&mut self) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let Some(s) = &mut self.share else { return };
        s.loading = true;
        s.url = None;
        s.error = None;
        let (bucket, key, hours) = (s.bucket.clone(), s.key.clone(), s.hours);
        self.spawn(async move {
            Msg::Presigned {
                result: session.presign(&bucket, &key, Duration::from_secs(hours * 3600)).await,
                key,
            }
        });
    }

    pub(super) fn share_sheet(&mut self, ctx: &egui::Context) {
        let Some(s) = &mut self.share else { return };
        let p = theme::palette(ctx);
        let mut regenerate = false;
        let mut copy = None;
        let mut close = false;
        widgets::sheet(ctx, "share", 460.0, |ui| {
            ui.label(RichText::new(tr!("Share link", "Compartilhar link")).font(theme::bold(15.0)).color(p.text));
            ui.add_space(2.0);
            ui.add(egui::Label::new(RichText::new(s.key.rsplit('/').next().unwrap_or(&s.key)).color(p.secondary)).truncate());
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.label(tr!("Expires in:", "Expira em:"));
                let mut h = s.hours;
                if widgets::segmented(ui, &mut h, &[(1, tr!("1 hour", "1 hora")), (24, tr!("1 day", "1 dia")), (72, tr!("3 days", "3 dias")), (168, tr!("7 days", "7 dias"))]) {
                    s.hours = h;
                    regenerate = true;
                }
            });
            ui.add_space(10.0);
            egui::Frame::NONE
                .fill(p.content)
                .stroke(Stroke::new(1.0, p.separator))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(64.0);
                    if s.loading {
                        ui.add(egui::Spinner::new().color(p.tertiary));
                    } else if let Some(e) = &s.error {
                        ui.label(RichText::new(e).color(p.danger));
                    } else if let Some(url) = &s.url {
                        ui.add(egui::Label::new(RichText::new(url).monospace().size(11.0).color(p.secondary)).wrap());
                    }
                });
            ui.add_space(6.0);
            ui.label(RichText::new(tr!("Anyone with the link can download the file until it expires.", "Qualquer pessoa com o link pode baixar o arquivo até ele expirar.")).small().color(p.tertiary));
            ui.add_space(14.0);
            widgets::sheet_footer(ui, |ui| {
                if widgets::primary_button(ui, tr!("Copy link", "Copiar link"), s.url.is_some()).clicked() {
                    copy = s.url.clone();
                }
                if widgets::secondary_button(ui, tr!("Close", "Fechar")).clicked() {
                    close = true;
                }
            });
        });
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            close = true;
        }
        if let Some(url) = copy {
            self.ctx.copy_text(url);
            self.share = None;
            self.toast_ok(tr!("Link copied", "Link copiado"));
            return;
        }
        if regenerate {
            self.generate_link();
        }
        if close {
            self.share = None;
        }
    }
}

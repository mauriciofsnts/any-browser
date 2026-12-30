//! Quick Look and thumbnails.

use super::state::{PreviewContent, QuickLook, Thumb};
use super::{App, Msg};
use crate::core::s3::Entry;
use crate::ui::file_kind;
use crate::ui::format::fmt_size;
use crate::ui::theme::{self, icon};
use crate::ui::widgets;
use anyhow::Result;
use eframe::egui::{self, Align, Color32, CornerRadius, Layout, Margin, RichText, Stroke, vec2};
use std::sync::Arc;

pub(super) const PREVIEW_TEXT_MAX: u64 = 256 * 1024;
const PREVIEW_IMAGE_MAX: u64 = 24 * 1024 * 1024;
/// Images up to this size get a thumbnail in the icon and gallery views.
const THUMB_MAX: u64 = 16 * 1024 * 1024;
const THUMB_PX: u32 = 256;
pub(super) const THUMB_DOWNLOADS: usize = 4;

pub(super) enum PreviewKind {
    Image,
    Text,
    Unknown,
}

impl App {
    pub(super) fn open_quicklook(&mut self, entry: &Entry) {
        if entry.is_dir {
            return;
        }
        if let Some(q) = self.load_preview(entry) {
            if let Some(old) = self.quicklook.replace(q) {
                self.forget_preview(&old);
            }
        }
    }

    /// Frees the image bytes a preview held (unless the other preview shows it).
    pub(super) fn forget_preview(&self, q: &QuickLook) {
        if let PreviewContent::Image(uri) = &q.content {
            let in_use = [&self.quicklook, &self.gallery]
                .into_iter()
                .flatten()
                .any(|o| matches!(&o.content, PreviewContent::Image(u) if u == uri));
            if !in_use {
                self.ctx.forget_image(uri);
            }
        }
    }

    /// Starts loading a preview of a file (image or text).
    pub(super) fn load_preview(&mut self, entry: &Entry) -> Option<QuickLook> {
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return None;
        };
        let kind = preview_kind(&entry.name);
        let mut q = QuickLook {
            key: entry.key.clone(),
            name: entry.name.clone(),
            size: entry.size,
            content: PreviewContent::Loading,
        };
        let max = match kind {
            PreviewKind::Image if entry.size <= PREVIEW_IMAGE_MAX => Some(entry.size.max(1)),
            PreviewKind::Image => {
                q.content = PreviewContent::None(tr!("This image is too large to preview.", "Imagem grande demais para pré-visualizar.").into());
                None
            }
            PreviewKind::Text => Some(PREVIEW_TEXT_MAX),
            PreviewKind::Unknown if entry.size <= PREVIEW_TEXT_MAX => Some(PREVIEW_TEXT_MAX),
            PreviewKind::Unknown => {
                q.content = PreviewContent::None(String::new());
                None
            }
        };
        if let Some(max) = max {
            let key = entry.key.clone();
            self.spawn(async move {
                Msg::Preview {
                    result: session.get_bytes(&bucket, &key, max).await,
                    key,
                }
            });
        }
        Some(q)
    }

    pub(super) fn quicklook_ui(&mut self, ctx: &egui::Context) {
        let Some(q) = &self.quicklook else { return };
        let p = theme::palette(ctx);
        let screen = ctx.content_rect();
        let size = vec2((screen.width() * 0.72).max(420.0), (screen.height() * 0.78).max(320.0));
        let mut close = false;
        let mut open_it = false;
        let mut download = false;
        let modal = egui::Modal::new(egui::Id::unique("quicklook"))
            .frame(
                egui::Frame::NONE
                    .fill(p.sheet)
                    .corner_radius(CornerRadius::same(12))
                    .stroke(Stroke::new(1.0, p.separator))
                    .inner_margin(Margin::same(0))
                    .shadow(ctx.global_style().visuals.window_shadow),
            )
            .backdrop_color(Color32::from_black_alpha(90))
            .show(ctx, |ui| {
                ui.set_width(size.x);
                ui.set_height(size.y);
                // Title bar.
                egui::Frame::NONE.inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if widgets::tool_button(ui, icon::X, tr!("Close (Space)", "Fechar (Espaço)"), true).clicked() {
                            close = true;
                        }
                        ui.add_space(6.0);
                        ui.add(egui::Label::new(RichText::new(&q.name).font(theme::semibold(13.0)).color(p.text)).truncate());
                        ui.label(RichText::new(fmt_size(q.size)).small().color(p.secondary));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button(tr!("Open", "Abrir")).clicked() {
                                open_it = true;
                            }
                            if widgets::tool_button(ui, icon::TRAY_ARROW_DOWN, tr!("Download…", "Baixar…"), true).clicked() {
                                download = true;
                            }
                        });
                    });
                });
                widgets::separator(ui);
                let body = ui.available_rect_before_wrap();
                ui.scope_builder(egui::UiBuilder::new().max_rect(body.shrink(12.0)), |ui| match &q.content {
                    PreviewContent::Loading => {
                        ui.centered_and_justified(|ui| {
                            ui.add(egui::Spinner::new().size(28.0).color(p.tertiary));
                        });
                    }
                    PreviewContent::Image(uri) => {
                        ui.centered_and_justified(|ui| {
                            ui.add(egui::Image::new(uri.clone()).fit_to_exact_size(ui.available_size()).maintain_aspect_ratio(true).corner_radius(4));
                        });
                    }
                    PreviewContent::Text(text, truncated) => {
                        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                            ui.add(egui::Label::new(RichText::new(text.as_str()).monospace().size(12.0).color(p.text)).extend());
                            if *truncated {
                                ui.add_space(8.0);
                                ui.label(RichText::new(tr!("… preview limited to the first 256 KB", "… pré-visualização limitada aos primeiros 256 KB")).small().color(p.tertiary));
                            }
                        });
                    }
                    PreviewContent::None(msg) => {
                        ui.allocate_ui_with_layout(ui.available_size(), Layout::top_down(Align::Center), |ui| {
                            ui.add_space(ui.available_height() * 0.3);
                            let (g, c) = file_kind::file_glyph(&q.name);
                            widgets::big_icon(ui, g, 72.0, c.unwrap_or(p.secondary));
                            ui.add_space(8.0);
                            ui.label(RichText::new(&q.name).font(theme::semibold(15.0)).color(p.text));
                            ui.label(RichText::new(format!("{} — {}", file_kind::kind_label(&q.name, false), fmt_size(q.size))).color(p.secondary));
                            if !msg.is_empty() {
                                ui.add_space(4.0);
                                ui.label(RichText::new(msg).small().color(p.tertiary));
                            }
                        });
                    }
                });
            });
        if modal.should_close() {
            close = true;
        }
        let entry = self.selected_entries().into_iter().next();
        if open_it {
            if let Some(e) = &entry {
                self.open_file(e);
            }
            close = true;
        }
        if download {
            close = true;
            self.download_selected();
        }
        if close {
            if let Some(old) = self.quicklook.take() {
                self.forget_preview(&old);
            }
        }
    }

    /// The thumbnail of an image, if it is ready; starts loading it if not.
    pub(super) fn thumbnail(&mut self, e: &Entry) -> Option<egui::TextureHandle> {
        if !self.show_thumbnails || e.is_dir || e.size == 0 || e.size > THUMB_MAX || !matches!(preview_kind(&e.name), PreviewKind::Image) {
            return None;
        }
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return None;
        };
        let id = format!(
            "thumb/{bucket}/{}/{}/{}",
            e.key,
            e.size,
            e.modified.map(|m| m.timestamp()).unwrap_or(0)
        );
        match self.thumbs.get(&id) {
            Some(Thumb::Ready(t)) => return Some(t.clone()),
            Some(_) => return None,
            None => {}
        }
        if self.thumbs.len() > 800 {
            self.thumbs.retain(|_, t| matches!(t, Thumb::Loading));
        }
        self.thumbs.insert(id.clone(), Thumb::Loading);
        let limit = self.thumb_limit.clone();
        let key = e.key.clone();
        let size = e.size;
        self.spawn(async move {
            let result = async {
                let _permit = limit.acquire_owned().await?;
                let (bytes, _) = session.get_bytes(&bucket, &key, size).await?;
                tokio::task::spawn_blocking(move || -> Result<egui::ColorImage> {
                    let img = image::load_from_memory(&bytes)?.thumbnail(THUMB_PX, THUMB_PX).to_rgba8();
                    Ok(egui::ColorImage::from_rgba_unmultiplied(
                        [img.width() as usize, img.height() as usize],
                        img.as_raw(),
                    ))
                })
                .await?
            }
            .await;
            Msg::Thumb { id, result }
        });
        None
    }

    pub(super) fn toggle_thumbnails(&mut self) {
        self.show_thumbnails = !self.show_thumbnails;
        // Drops the downloads still waiting for their turn. What is already
        // loaded stays, so turning thumbnails back on does not fetch it again.
        self.thumb_limit.close();
        self.thumb_limit = Arc::new(tokio::sync::Semaphore::new(THUMB_DOWNLOADS));
        self.thumbs.retain(|_, t| matches!(t, Thumb::Ready(_)));
        self.save_ui_state();
    }
}

pub(super) fn preview_kind(name: &str) -> PreviewKind {
    let ext = name.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" => PreviewKind::Image,
        "txt" | "md" | "log" | "csv" | "json" | "xml" | "yml" | "yaml" | "toml" | "ini" | "html" | "htm" | "css"
        | "js" | "ts" | "tsx" | "jsx" | "rs" | "py" | "go" | "java" | "c" | "cpp" | "h" | "sh" | "sql" | "env"
        | "conf" | "cfg" | "tsv" => PreviewKind::Text,
        _ => PreviewKind::Unknown,
    }
}

pub(super) fn preview_from_bytes(ctx: &egui::Context, name: &str, bytes: Vec<u8>, total: u64, counter: u64) -> PreviewContent {
    match preview_kind(name) {
        PreviewKind::Image => {
            let uri = format!("bytes://preview/{counter}/{name}");
            ctx.include_bytes(uri.clone(), bytes);
            PreviewContent::Image(uri)
        }
        _ => {
            let sample = &bytes[..bytes.len().min(4096)];
            let binary = sample.iter().filter(|&&b| b == 0).count() > 0
                || std::str::from_utf8(sample).is_err() && String::from_utf8_lossy(sample).matches('\u{FFFD}').count() > 8;
            if binary {
                PreviewContent::None(String::new())
            } else {
                let truncated = total > bytes.len() as u64;
                PreviewContent::Text(String::from_utf8_lossy(&bytes).into_owned(), truncated)
            }
        }
    }
}

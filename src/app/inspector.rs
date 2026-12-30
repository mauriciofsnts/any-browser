//! The info panel on the right: details, metadata, access and versions.

use super::state::{Confirm, ConfirmAction, InfoTab};
use super::{App, Msg};
use crate::core::accounts::AccountKind;
use crate::core::s3::{self, Entry, ObjectProps};
use crate::ui::file_kind;
use crate::ui::format::{fmt_date, fmt_size, group_digits};
use crate::ui::theme::{self, Palette, icon};
use crate::ui::widgets::{self, info_grid, menu_item};
use eframe::egui::{self, Align, Color32, Layout, RichText, Sense, Ui, vec2};
use std::time::{Duration, Instant};

impl App {
    fn load_inspector(&mut self, key: String) {
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        self.inspector.reset_for(Some(key.clone()));
        self.spawn(async move {
            Msg::Props {
                result: session.head(&bucket, &key).await,
                key,
            }
        });
    }

    fn load_acl(&mut self) {
        let (Some(session), Some(bucket), Some(key)) =
            (self.session.clone(), self.bucket.clone(), self.inspector.key.clone())
        else {
            return;
        };
        self.inspector.acl_loading = true;
        self.spawn(async move {
            Msg::Acl {
                result: session.get_acl(&bucket, &key).await,
                key,
            }
        });
    }

    fn load_versions(&mut self) {
        let (Some(session), Some(bucket), Some(key)) =
            (self.session.clone(), self.bucket.clone(), self.inspector.key.clone())
        else {
            return;
        };
        self.inspector.versions_loading = true;
        self.spawn(async move {
            Msg::Versions {
                result: session.versions(&bucket, &key).await,
                key,
            }
        });
    }

    pub(super) fn update_inspector_target(&mut self) {
        if !self.show_inspector {
            return;
        }
        let sel = self.selected_entries();
        let want = (sel.len() == 1 && !sel[0].is_dir).then(|| sel[0].key.clone());
        match want {
            None => {
                if self.inspector.key.is_some() {
                    self.inspector.reset_for(None);
                }
                self.inspector.pending = None;
            }
            Some(k) if self.inspector.key.as_deref() == Some(k.as_str()) => {
                self.inspector.pending = None;
            }
            Some(k) => {
                // Wait for the selection to settle (arrowing through a list).
                let due = match &self.inspector.pending {
                    Some((pk, at)) if *pk == k => *at,
                    _ => {
                        let at = Instant::now() + Duration::from_millis(160);
                        self.inspector.pending = Some((k.clone(), at));
                        at
                    }
                };
                if Instant::now() >= due {
                    self.inspector.pending = None;
                    self.load_inspector(k);
                } else {
                    self.ctx.request_repaint_after(due - Instant::now());
                }
            }
        }
        let i = &self.inspector;
        if i.key.is_some() && i.tab == InfoTab::Access && i.acl.is_none() && !i.acl_loading {
            self.load_acl();
        }
        let i = &self.inspector;
        if i.key.is_some() && i.tab == InfoTab::Versions && i.versions.is_none() && !i.versions_loading {
            self.load_versions();
        }
    }

    pub(super) fn inspector_panel(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        let sel = self.selected_entries();
        ui.add_space(16.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(ui.available_width() - 4.0);
            match sel.len() {
                0 => self.inspector_bucket(ui, &p),
                1 if sel[0].is_dir => {
                    let e = &sel[0];
                    inspector_header(ui, &p, egui_phosphor::fill::FOLDER, Some(p.folder), true, &e.name, tr!("Folder", "Pasta"));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if widgets::secondary_button(ui, tr!("Open", "Abrir")).clicked() {
                            self.navigate(e.key.clone());
                        }
                        if widgets::secondary_button(ui, tr!("Download…", "Baixar…")).clicked() {
                            self.download_selected();
                        }
                    });
                }
                1 => self.inspector_file(ui, &p, &sel[0]),
                n => {
                    let total: u64 = sel.iter().map(|e| e.size).sum();
                    let folders = sel.iter().filter(|e| e.is_dir).count();
                    let sub = if folders > 0 {
                        trf!("{} — {folders} folder(s) not counted", "{} — {folders} pasta(s) não somadas", fmt_size(total))
                    } else {
                        fmt_size(total)
                    };
                    inspector_header(ui, &p, icon::FILES, None, false, &trf!("{n} items", "{n} itens"), &sub);
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if widgets::secondary_button(ui, tr!("Download…", "Baixar…")).clicked() {
                            self.download_selected();
                        }
                    });
                }
            }
        });
    }

    fn inspector_bucket(&mut self, ui: &mut Ui, p: &Palette) {
        let Some(bucket) = self.bucket.clone() else {
            ui.vertical_centered(|ui| {
                ui.add_space(40.0);
                ui.label(RichText::new(tr!("Nothing selected", "Nada selecionado")).color(p.tertiary));
            });
            return;
        };
        inspector_header(ui, p, icon::HARD_DRIVES, Some(p.accent), false, &bucket, "Bucket");
        ui.add_space(14.0);
        let (files, folders, total, partial) = self.with_shown_list(|app| {
            let files = app.entries.iter().filter(|e| !e.is_dir).count();
            let total: u64 = app.entries.iter().map(|e| e.size).sum();
            (files, app.entries.len() - files, total, app.next_page.is_some())
        });
        info_grid(ui, p, "bucket_info", |row| {
            row(if partial { tr!("Loaded", "Carregados") } else { tr!("In this folder", "Nesta pasta") }, trf!("{files} file(s), {folders} folder(s)", "{files} arquivo(s), {folders} pasta(s)"));
            row(tr!("Size", "Tamanho"), fmt_size(total));
            if let Some(a) = self.account.and_then(|i| self.accounts.get(i)) {
                match a.kind {
                    AccountKind::Aws => row(tr!("Service", "Serviço"), "Amazon S3".into()),
                    AccountKind::Compatible => row("Endpoint", a.endpoint.clone()),
                }
            }
        });
        ui.add_space(14.0);
        widgets::separator(ui);
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(tr!("Versioning", "Versionamento")).color(p.text));
                let text = match self.versioning.as_deref() {
                    Some("Enabled") => tr!("Keeps earlier versions of files.", "Mantém versões anteriores dos arquivos."),
                    Some("Suspended") => tr!("Suspended: new versions are not kept.", "Suspenso: novas versões não são guardadas."),
                    Some(_) => tr!("Off.", "Desativado."),
                    None => tr!("Checking…", "Verificando…"),
                };
                ui.label(RichText::new(text).small().color(p.secondary));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut on = self.versioning.as_deref() == Some("Enabled");
                let ro = self.read_only();
                if self.versioning.is_some() && ui.add_enabled_ui(!ro, |ui| widgets::switch(ui, &mut on)).inner.changed() {
                    self.set_versioning(on);
                }
            });
        });
        ui.add_space(14.0);
        if widgets::secondary_button(ui, tr!("Sync folder…", "Sincronizar pasta…")).clicked() {
            self.open_sync_sheet();
        }
    }

    fn inspector_file(&mut self, ui: &mut Ui, p: &Palette, e: &Entry) {
        let ro = self.read_only();
        let (g, c) = file_kind::file_glyph(&e.name);
        inspector_header(ui, p, g, c, false, &e.name, &format!("{} — {}", file_kind::kind_label(&e.name, false), fmt_size(e.size)));
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if widgets::secondary_button(ui, tr!("Open", "Abrir")).clicked() {
                self.open_file(e);
            }
            if widgets::secondary_button(ui, tr!("Download…", "Baixar…")).clicked() {
                self.download_selected();
            }
            if ui.add(egui::Button::new(RichText::new(icon::LINK).font(theme::ic(15.0))).min_size(vec2(30.0, 26.0))).on_hover_text(tr!("Copy link…", "Copiar link…")).clicked() {
                self.open_share(e);
            }
        });
        ui.add_space(12.0);
        let mut tab = self.inspector.tab;
        if widgets::segmented(
            ui,
            &mut tab,
            &[
                (InfoTab::General, tr!("General", "Geral")),
                (InfoTab::Metadata, tr!("Metadata", "Metadados")),
                (InfoTab::Access, tr!("Access", "Acesso")),
                (InfoTab::Versions, tr!("Versions", "Versões")),
            ],
        ) {
            self.inspector.tab = tab;
        }
        ui.add_space(12.0);
        if let Some(err) = &self.inspector.error {
            ui.label(RichText::new(err).small().color(p.danger));
            ui.add_space(6.0);
        }
        let loading = self.inspector.key.as_deref() != Some(e.key.as_str()) || self.inspector.props.is_none();
        match self.inspector.tab {
            InfoTab::General => {
                let Some(props) = self.inspector.props.clone().filter(|_| !loading) else {
                    ui.add(egui::Spinner::new().color(p.tertiary));
                    return;
                };
                info_grid(ui, p, "general", |row| {
                    row(tr!("Size", "Tamanho"), format!("{} ({} bytes)", fmt_size(props.size), group_digits(props.size)));
                    row(
                        tr!("Modified", "Modificado"),
                        props.modified.map(fmt_date).unwrap_or_else(|| "--".into()),
                    );
                    if !props.content_type.is_empty() {
                        row(tr!("Kind", "Tipo"), props.content_type.clone());
                    }
                    row(tr!("Class", "Classe"), props.storage_class.clone());
                    row("ETag", props.etag.clone());
                    if !props.version_id.is_empty() && props.version_id != "null" {
                        row(tr!("Version", "Versão"), props.version_id.clone());
                    }
                    row(tr!("Encryption", "Criptografia"), if props.encryption.is_empty() { tr!("None", "Nenhuma").into() } else { props.encryption.clone() });
                    row(tr!("Path", "Caminho"), e.key.clone());
                });
            }
            InfoTab::Metadata => {
                if loading {
                    ui.add(egui::Spinner::new().color(p.tertiary));
                    return;
                }
                if ro {
                    ui.disable();
                }
                let mut save = false;
                let ed = &mut self.inspector.edit;
                let w = ui.available_width();
                for (label, value, hint) in [
                    ("Content-Type", &mut ed.content_type, "application/octet-stream"),
                    ("Cache-Control", &mut ed.cache_control, "max-age=3600"),
                    ("Content-Disposition", &mut ed.content_disposition, "attachment"),
                    ("Content-Encoding", &mut ed.content_encoding, "gzip"),
                ] {
                    ui.label(RichText::new(label).small().color(p.secondary));
                    widgets::text_field(ui, value, hint, w);
                    ui.add_space(4.0);
                }
                ui.add_space(6.0);
                ui.label(RichText::new(tr!("Custom metadata", "Metadados personalizados")).font(theme::semibold(12.0)).color(p.text));
                let mut remove = None;
                for (i, (k, v)) in ed.metadata.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        widgets::text_field(ui, k, tr!("key", "chave"), (w - 40.0) * 0.4);
                        widgets::text_field(ui, v, tr!("value", "valor"), (w - 40.0) * 0.6);
                        if widgets::tool_button(ui, icon::MINUS_CIRCLE, tr!("Remove", "Remover"), true).clicked() {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    ed.metadata.remove(i);
                }
                if ui.add(egui::Button::new(RichText::new(tr!("+ Add", "+ Adicionar")).color(p.accent)).frame(false)).clicked() {
                    ed.metadata.push((String::new(), String::new()));
                }
                ui.add_space(10.0);
                let changed = self.inspector.props.as_ref().is_some_and(|o| !same_meta(o, &self.inspector.edit));
                ui.horizontal(|ui| {
                    if widgets::primary_button(ui, tr!("Save", "Salvar"), changed).clicked() {
                        save = true;
                    }
                    if changed && widgets::secondary_button(ui, tr!("Undo", "Desfazer")).clicked() {
                        if let Some(o) = self.inspector.props.clone() {
                            self.inspector.edit = o;
                        }
                    }
                });
                if save && !self.deny_write() {
                    if let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) {
                        let edit = self.inspector.edit.clone();
                        self.inspector.props = Some(edit.clone());
                        let key = e.key.clone();
                        self.job(false, false, async move {
                            session.update_metadata(&bucket, &key, &edit).await?;
                            Ok(tr!("Metadata saved", "Metadados salvos").into())
                        });
                    }
                }
            }
            InfoTab::Access => {
                let Some((owner, grants)) = self.inspector.acl.clone() else {
                    ui.add(egui::Spinner::new().color(p.tertiary));
                    return;
                };
                let public = grants.iter().any(|g| g.public);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(tr!("Public access", "Acesso público")).color(p.text));
                        ui.label(
                            RichText::new(if public { tr!("Anyone can read this file.", "Qualquer pessoa pode ler este arquivo.") } else { tr!("Only those with permission.", "Somente quem tem permissão.") })
                                .small()
                                .color(p.secondary),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mut on = public;
                        if ui.add_enabled_ui(!ro, |ui| widgets::switch(ui, &mut on)).inner.changed() {
                            self.set_public(e.key.clone(), on);
                        }
                    });
                });
                ui.add_space(12.0);
                ui.label(RichText::new(trf!("Owner: {owner}", "Dono: {owner}")).small().color(p.secondary));
                ui.add_space(6.0);
                for g in &grants {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(icon::USER_CIRCLE).font(theme::ic(16.0)).color(p.secondary));
                        ui.add(egui::Label::new(RichText::new(&g.grantee).color(p.text)).truncate());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(permission_label(&g.permission)).small().color(p.secondary));
                        });
                    });
                }
                ui.add_space(8.0);
                ui.label(
                    RichText::new(tr!("Buckets with \"Object Ownership\" set to \"Bucket owner enforced\" do not use ACLs.", "Buckets com \"Object Ownership\" definido como \"Bucket owner enforced\" não usam ACLs."))
                        .small()
                        .color(p.tertiary),
                );
            }
            InfoTab::Versions => {
                let Some(versions) = self.inspector.versions.clone() else {
                    ui.add(egui::Spinner::new().color(p.tertiary));
                    return;
                };
                if versions.len() <= 1 && self.versioning.as_deref() != Some("Enabled") {
                    ui.label(RichText::new(tr!("Versioning is off in this bucket.", "O versionamento está desativado neste bucket.")).color(p.secondary));
                    ui.add_space(6.0);
                    if !ro && ui.link(tr!("Turn on versioning", "Ativar versionamento")).clicked() {
                        self.set_versioning(true);
                    }
                    return;
                }
                let mut download = None;
                let mut restore = None;
                let mut delete = None;
                for v in &versions {
                    ui.horizontal(|ui| {
                        let dot = if v.is_latest { p.accent } else { p.tertiary };
                        let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 3.5, dot);
                        ui.vertical(|ui| {
                            let when = v.modified.map(fmt_date).unwrap_or_default();
                            let title = if v.is_latest { trf!("{when} (current)", "{when} (atual)") } else { when };
                            ui.label(RichText::new(title).color(p.text));
                            let sub = if v.is_delete_marker { tr!("Marked as deleted", "Marcado como apagado").to_string() } else { fmt_size(v.size) };
                            ui.label(RichText::new(sub).small().color(p.secondary));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let more = widgets::tool_button(ui, icon::DOTS_THREE, "", !(ro && v.is_delete_marker));
                            egui::Popup::menu(&more).show(|ui| {
                                ui.set_min_width(180.0);
                                if !v.is_delete_marker && menu_item(ui, tr!("Download this version…", "Baixar esta versão…"), None) {
                                    download = Some(v.version_id.clone());
                                }
                                if ro {
                                    return;
                                }
                                if !v.is_latest && !v.is_delete_marker && menu_item(ui, tr!("Restore as current", "Restaurar como atual"), None) {
                                    restore = Some(v.version_id.clone());
                                }
                                ui.separator();
                                if ui.add(egui::Button::new(RichText::new(tr!("Delete version…", "Apagar versão…")).color(p.danger)).frame(false)).clicked() {
                                    delete = Some(v.version_id.clone());
                                    ui.close();
                                }
                            });
                        });
                    });
                    ui.add_space(4.0);
                }
                self.version_actions(e, download, restore, delete);
            }
        }
    }

    fn set_public(&mut self, key: String, public: bool) {
        if self.deny_write() {
            return;
        }
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        self.inspector.acl = None;
        self.inspector.acl_loading = true;
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.job(false, false, async move {
            let r = session.set_canned_acl(&bucket, &key, public).await;
            let acl = session.get_acl(&bucket, &key).await;
            let _ = tx.send(Msg::Acl { key, result: acl });
            ctx.request_repaint();
            r?;
            Ok(if public { tr!("File is public", "Arquivo público").into() } else { tr!("File is private", "Arquivo privado").into() })
        });
    }

    fn set_versioning(&mut self, enable: bool) {
        if self.deny_write() {
            return;
        }
        let (Some(session), Some(name)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        let previous = self.versioning.clone();
        self.versioning = Some(if enable { "Enabled" } else { "Suspended" }.into());
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.job(false, false, async move {
            let r = session.set_versioning(&name, enable).await;
            if r.is_err() {
                let _ = tx.send(Msg::Versioning {
                    bucket: name.clone(),
                    result: previous.ok_or_else(|| anyhow::anyhow!("")),
                });
                ctx.request_repaint();
            }
            r?;
            Ok(if enable {
                tr!("Versioning turned on", "Versionamento ativado").into()
            } else {
                tr!("Versioning suspended", "Versionamento suspenso").into()
            })
        });
    }

    fn version_actions(&mut self, e: &Entry, download: Option<String>, restore: Option<String>, delete: Option<String>) {
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        let key = e.key.clone();
        if let Some(vid) = download {
            let dialog = rfd::AsyncFileDialog::new().set_title(tr!("Save version as", "Salvar versão como")).set_file_name(&e.name);
            let (s, b, k) = (session.clone(), bucket.clone(), key.clone());
            self.pick(
                || dialog.save_file(),
                move |app, file| {
                    app.job(false, false, async move {
                        s3::download_version_to(&s, &b, &k, &vid, file.path()).await?;
                        Ok(tr!("Version downloaded", "Versão baixada").into())
                    });
                },
            );
        }
        if let Some(vid) = restore {
            self.inspector.versions = None;
            self.inspector.versions_loading = true;
            let tx = self.tx.clone();
            let ctx = self.ctx.clone();
            let (s, b, k) = (session.clone(), bucket.clone(), key.clone());
            self.job(true, false, async move {
                let r = s.restore_version(&b, &k, &vid).await;
                let _ = tx.send(Msg::Versions { result: s.versions(&b, &k).await, key: k });
                ctx.request_repaint();
                r?;
                Ok(tr!("Version restored", "Versão restaurada").into())
            });
        }
        if let Some(vid) = delete {
            self.confirm = Some(Confirm {
                title: tr!("Delete this version?", "Apagar esta versão?").into(),
                text: tr!("The version will be deleted permanently. This cannot be undone.", "A versão será apagada permanentemente. Esta ação não pode ser desfeita.").into(),
                button: tr!("Delete", "Apagar").into(),
                action: ConfirmAction::DeleteVersion { bucket, key, version: vid },
            });
        }
    }
}

fn inspector_header(ui: &mut Ui, p: &Palette, glyph: &str, color: Option<Color32>, fill: bool, title: &str, subtitle: &str) {
    ui.vertical_centered(|ui| {
        let font = if fill { theme::icon_fill(56.0) } else { theme::ic(56.0) };
        ui.label(RichText::new(glyph).font(font).color(color.unwrap_or(p.secondary)));
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(title).font(theme::semibold(14.0)).color(p.text)).wrap().halign(Align::Center));
        ui.label(RichText::new(subtitle).small().color(p.secondary));
    });
}

fn permission_label(p: &str) -> &str {
    match p {
        "FULL_CONTROL" => tr!("Full control", "Controle total"),
        "READ" => tr!("Read", "Leitura"),
        "WRITE" => tr!("Write", "Gravação"),
        "READ_ACP" => tr!("Read permissions", "Ler permissões"),
        "WRITE_ACP" => tr!("Change permissions", "Alterar permissões"),
        other => other,
    }
}

fn same_meta(a: &ObjectProps, b: &ObjectProps) -> bool {
    a.content_type == b.content_type
        && a.cache_control == b.cache_control
        && a.content_disposition == b.content_disposition
        && a.content_encoding == b.content_encoding
        && a.metadata == b.metadata
}

//! Uploading, downloading, copying, renaming, trashing and undoing.

use super::browse::parent_of;
use super::state::{Clip, Confirm, ConfirmAction, Input, InputAction, Rename, UndoOp};
use super::{App, Msg};
use crate::core::local_files;
use crate::core::s3::{Entry, Session};
use crate::core::transfer::{Direction, NewTransfer};
use crate::core::trash;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

impl App {
    /// Where uploads go: the open bucket, if it can be written to.
    fn upload_target(&mut self) -> Option<(Arc<Session>, String)> {
        if self.deny_write() {
            return None;
        }
        let target = self.session.clone().zip(self.bucket.clone());
        if target.is_none() {
            self.toast_error(tr!("Open a bucket before uploading files.", "Abra um bucket antes de enviar arquivos."));
        }
        target
    }

    pub(super) fn upload_paths(&mut self, paths: Vec<PathBuf>) {
        let Some((session, bucket)) = self.upload_target() else { return };
        self.upload_to(session, bucket, self.prefix.clone(), paths);
    }

    fn upload_to(&mut self, session: Arc<Session>, bucket: String, prefix: String, paths: Vec<PathBuf>) {
        if !self.has_account(&session) {
            return;
        }
        let manager = self.transfers.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.rt.spawn_blocking(move || {
            let mut new = Vec::new();
            for path in paths {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if path.is_dir() {
                    for (file, rel, size, _) in local_files::walk_local(&path) {
                        new.push(NewTransfer::new(Direction::Upload, bucket.clone(), format!("{prefix}{name}/{rel}"), file, size));
                    }
                } else if path.is_file() {
                    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    new.push(NewTransfer::new(Direction::Upload, bucket.clone(), format!("{prefix}{name}"), path, size));
                }
            }
            let n = new.len();
            manager.enqueue_all(&session, new);
            let _ = tx.send(Msg::Job {
                result: Ok(match n {
                    0 => String::new(),
                    1 => tr!("Uploading 1 file", "Enviando 1 arquivo").into(),
                    n => trf!("Uploading {n} files", "Enviando {n} arquivos"),
                }),
                refresh: false,
                refresh_buckets: false,
                undo: None,
            });
            ctx.request_repaint();
        });
        self.busy += 1;
    }

    /// False once the account was removed, which can happen while a file dialog is open.
    fn has_account(&self, session: &Session) -> bool {
        self.accounts.iter().any(|a| a.id == session.account.id)
    }

    pub(super) fn pick_and_upload_files(&mut self) {
        let Some((session, bucket)) = self.upload_target() else { return };
        let prefix = self.prefix.clone();
        let dialog = rfd::AsyncFileDialog::new().set_title(tr!("Upload files", "Enviar arquivos"));
        self.pick(
            || dialog.pick_files(),
            |app, files| {
                let paths = files.iter().map(|f| f.path().to_path_buf()).collect();
                app.upload_to(session, bucket, prefix, paths);
            },
        );
    }

    pub(super) fn pick_and_upload_folder(&mut self) {
        let Some((session, bucket)) = self.upload_target() else { return };
        let prefix = self.prefix.clone();
        let dialog = rfd::AsyncFileDialog::new().set_title(tr!("Upload folder", "Enviar pasta"));
        self.pick(
            || dialog.pick_folder(),
            |app, dir| app.upload_to(session, bucket, prefix, vec![dir.path().to_path_buf()]),
        );
    }

    /// Double-click / ⌘O on a file: download to a temp folder and open it.
    pub(super) fn open_file(&mut self, entry: &Entry) {
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        let dir = std::env::temp_dir()
            .join("any-browser")
            .join(format!("{:x}", chrono::Utc::now().timestamp_millis()));
        let Some(path) = local_files::safe_local_path(&dir, &entry.name) else {
            return;
        };
        self.transfers.enqueue(
            session,
            NewTransfer { open_after: true, ..NewTransfer::new(Direction::Download, bucket, entry.key.clone(), path, entry.size) },
        );
        self.toast_info(trf!("Opening \"{}\"…", "Abrindo \"{}\"…", entry.name));
    }

    pub(super) fn open_entry(&mut self, entry: Entry) {
        if trash::is_trash_key(&entry.key) {
            self.toast_info(tr!("To open this item, put it back first.", "Para abrir este item, ponha-o de volta primeiro."));
            return;
        }
        if entry.is_dir {
            self.navigate(entry.key);
        } else {
            self.open_file(&entry);
        }
    }

    pub(super) fn download_selected(&mut self) {
        let items = self.selected_entries();
        if items.is_empty() {
            return;
        }
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        if items.len() == 1 && !items[0].is_dir {
            let item = items[0].clone();
            let dialog = rfd::AsyncFileDialog::new().set_title(tr!("Save as", "Salvar como")).set_file_name(&item.name);
            self.pick(
                || dialog.save_file(),
                move |app, file| {
                    if !app.has_account(&session) {
                        return;
                    }
                    let path = file.path().to_path_buf();
                    app.transfers.enqueue(session, NewTransfer::new(Direction::Download, bucket, item.key, path, item.size));
                    app.toast_info(trf!("Downloading \"{}\"", "Baixando \"{}\"", item.name));
                },
            );
            return;
        }
        let dialog = rfd::AsyncFileDialog::new().set_title(tr!("Download to…", "Baixar para…"));
        self.pick(
            || dialog.pick_folder(),
            |app, dir| app.download_to(session, bucket, items, dir.path().to_path_buf()),
        );
    }

    fn download_to(&mut self, session: Arc<Session>, bucket: String, items: Vec<Entry>, dir: PathBuf) {
        if !self.has_account(&session) {
            return;
        }
        let manager = self.transfers.clone();
        self.job(false, false, async move {
            let mut new = Vec::new();
            for item in items {
                if item.is_dir {
                    let root = dir.join(&item.name);
                    for o in session.list_all(&bucket, &item.key).await? {
                        if o.key.ends_with('/') {
                            continue;
                        }
                        let rel = &o.key[item.key.len()..];
                        if let Some(local) = local_files::safe_local_path(&root, rel) {
                            new.push(NewTransfer::new(Direction::Download, bucket.clone(), o.key.clone(), local, o.size));
                        }
                    }
                } else if let Some(local) = local_files::safe_local_path(&dir, &item.name) {
                    new.push(NewTransfer::new(Direction::Download, bucket.clone(), item.key.clone(), local, item.size));
                }
            }
            let n = new.len();
            manager.enqueue_all(&session, new);
            Ok(match n {
                1 => tr!("Downloading 1 file", "Baixando 1 arquivo").into(),
                n => trf!("Downloading {n} files", "Baixando {n} arquivos"),
            })
        });
    }

    /// ⌘⌫: move the selection to the trash, no questions asked (it can be undone).
    pub(super) fn trash_selected(&mut self) {
        if self.deny_write() {
            return;
        }
        if self.in_trash() {
            self.ask_delete_selected();
            return;
        }
        let keys = self.selected_entries().into_iter().map(|e| e.key).collect();
        self.trash_keys(keys);
    }

    /// Moves items of the open bucket to its trash.
    pub(super) fn trash_keys(&mut self, keys: Vec<String>) {
        if self.deny_write() {
            return;
        }
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        if keys.is_empty() || keys.iter().any(|k| trash::is_trash_key(k)) {
            return;
        }
        let millis = chrono::Utc::now().timestamp_millis();
        let mut pairs = Vec::new();
        for k in &keys {
            self.trash_seq += 1;
            pairs.push((k.clone(), trash::trash_key(k, millis, self.trash_seq)));
        }
        let gone: HashSet<&String> = pairs.iter().map(|p| &p.0).collect();
        self.entries.retain(|e| !gone.contains(&e.key));
        self.selected.clear();
        self.view_dirty = true;
        self.rebuild_view();
        let n = pairs.len();
        let undo = UndoOp::Trash { bucket: bucket.clone(), items: pairs.clone() };
        self.job_undo(true, undo, async move {
            for (original, in_trash) in &pairs {
                session.copy_tree(&bucket, original, &bucket, in_trash, true).await?;
            }
            Ok(if n == 1 { tr!("1 item moved to the Trash", "1 item movido para a Lixeira").into() } else { trf!("{n} items moved to the Trash", "{n} itens movidos para a Lixeira") })
        });
    }

    /// In the trash: put the selected items back where they were.
    pub(super) fn put_back_selected(&mut self) {
        if self.deny_write() {
            return;
        }
        let items = self.selected_entries();
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        let pairs: Vec<(String, String)> = items
            .iter()
            .filter_map(|e| trash::parse(&e.key).map(|(orig, _)| (e.key.clone(), orig)))
            .collect();
        if pairs.is_empty() {
            return;
        }
        let gone: HashSet<&String> = pairs.iter().map(|p| &p.0).collect();
        self.entries.retain(|e| !gone.contains(&e.key));
        self.selected.clear();
        self.view_dirty = true;
        self.rebuild_view();
        let n = pairs.len();
        self.job(true, false, async move {
            for (in_trash, original) in &pairs {
                // Never overwrite something that took its place.
                let taken = if original.ends_with('/') {
                    !session.list_all(&bucket, original).await?.is_empty()
                } else {
                    session.head(&bucket, original).await.is_ok()
                };
                let dst = if taken { copy_name(original) } else { original.clone() };
                session.copy_tree(&bucket, in_trash, &bucket, &dst, true).await?;
            }
            Ok(if n == 1 { tr!("1 item put back", "1 item posto de volta").into() } else { trf!("{n} items put back", "{n} itens postos de volta") })
        });
    }

    pub(super) fn ask_empty_trash(&mut self) {
        if self.deny_write() {
            return;
        }
        let Some(bucket) = self.bucket.clone() else { return };
        self.confirm = Some(Confirm {
            title: tr!("Empty the Trash?", "Esvaziar a Lixeira?").into(),
            text: trf!("The items in the Trash of \"{bucket}\" will be deleted forever. This cannot be undone.", "Os itens na Lixeira de \"{bucket}\" serão apagados para sempre. Esta ação não pode ser desfeita."),
            button: tr!("Empty", "Esvaziar").into(),
            action: ConfirmAction::EmptyTrash(bucket),
        });
    }

    pub(super) fn undo_last(&mut self) {
        if self.deny_write() {
            return;
        }
        let Some(op) = self.undo.pop() else {
            self.toast_info(tr!("Nothing to undo", "Nada para desfazer"));
            return;
        };
        let Some(session) = self.session.clone() else { return };
        let millis = chrono::Utc::now().timestamp_millis();
        let seq = self.trash_seq;
        if let UndoOp::Copy { keys, .. } = &op {
            self.trash_seq += keys.len();
        }
        self.job(true, false, async move {
            match op {
                UndoOp::Trash { bucket, items } => {
                    for (original, in_trash) in &items {
                        session.copy_tree(&bucket, in_trash, &bucket, original, true).await?;
                    }
                    Ok(if items.len() == 1 { tr!("1 item restored", "1 item restaurado").into() } else { trf!("{} items restored", "{} itens restaurados", items.len()) })
                }
                UndoOp::Move { src_bucket, dst_bucket, items } => {
                    for (from, to) in &items {
                        session.copy_tree(&dst_bucket, to, &src_bucket, from, true).await?;
                    }
                    Ok(tr!("Undone", "Desfeito").into())
                }
                UndoOp::Copy { bucket, keys } => {
                    for (i, k) in keys.iter().enumerate() {
                        session.copy_tree(&bucket, k, &bucket, &trash::trash_key(k, millis, seq + i + 1), true).await?;
                    }
                    Ok(tr!("Copy undone; the copies are in the Trash", "Cópia desfeita; as cópias foram para a Lixeira").into())
                }
                UndoOp::NewFolder { bucket, key } => {
                    if session.list_all(&bucket, &key).await?.iter().any(|o| o.key != key) {
                        anyhow::bail!(tr!("The folder is no longer empty; move it to the Trash to delete it.", "A pasta não está mais vazia; mova-a para a Lixeira se quiser apagá-la."));
                    }
                    session.delete_keys(&bucket, &[key]).await?;
                    Ok(tr!("Folder removed", "Pasta removida").into())
                }
            }
        });
    }

    /// Delete for good, after asking.
    pub(super) fn ask_delete_selected(&mut self) {
        if self.deny_write() {
            return;
        }
        let items = self.selected_entries();
        let Some(bucket) = self.bucket.clone() else {
            return;
        };
        if items.is_empty() {
            return;
        }
        if self.in_trash() {
            let keys: Vec<String> = items.iter().filter_map(|e| trash::item_folder(&e.key)).collect();
            let title = if items.len() == 1 {
                trf!("Delete \"{}\" forever?", "Apagar \"{}\" para sempre?", items[0].name)
            } else {
                trf!("Delete {} items forever?", "Apagar {} itens para sempre?", items.len())
            };
            self.confirm = Some(Confirm {
                title,
                text: tr!("This cannot be undone.", "Esta ação não pode ser desfeita.").into(),
                button: tr!("Delete", "Apagar").into(),
                action: ConfirmAction::DeleteKeys { bucket, keys },
            });
            return;
        }
        let (title, text) = if items.len() == 1 {
            let it = &items[0];
            if it.is_dir {
                (
                    trf!("Delete the folder \"{}\"?", "Apagar a pasta \"{}\"?", it.name),
                    tr!("The folder and everything in it will be deleted. This cannot be undone.", "A pasta e tudo o que há dentro dela serão apagados. Esta ação não pode ser desfeita.").to_string(),
                )
            } else {
                (
                    trf!("Delete \"{}\"?", "Apagar \"{}\"?", it.name),
                    tr!("This item will be deleted immediately. This cannot be undone.", "Este item será apagado imediatamente. Esta ação não pode ser desfeita.").to_string(),
                )
            }
        } else {
            let folders = items.iter().any(|e| e.is_dir);
            (
                trf!("Delete {} items?", "Apagar {} itens?", items.len()),
                if folders {
                    tr!("The selected items and everything in the folders will be deleted immediately. This cannot be undone.", "Os itens selecionados e todo o conteúdo das pastas serão apagados imediatamente. Esta ação não pode ser desfeita.")
                } else {
                    tr!("The selected items will be deleted immediately. This cannot be undone.", "Os itens selecionados serão apagados imediatamente. Esta ação não pode ser desfeita.")
                }
                .to_string(),
            )
        };
        self.confirm = Some(Confirm {
            title,
            text,
            button: tr!("Delete", "Apagar").into(),
            action: ConfirmAction::DeleteKeys {
                bucket,
                keys: items.into_iter().map(|e| e.key).collect(),
            },
        });
    }

    pub(super) fn copy_selected(&mut self, cut: bool) {
        if self.deny_write() {
            return;
        }
        let Some(bucket) = self.bucket.clone() else {
            return;
        };
        let keys: Vec<String> = self.selected_entries().into_iter().map(|e| e.key).collect();
        if keys.is_empty() {
            return;
        }
        let n = keys.len();
        self.clip = Some(Clip { bucket, keys, cut });
        let what = if n == 1 { "1 item".to_string() } else { trf!("{n} items", "{n} itens") };
        self.toast_info(if cut {
            trf!("{what} ready to move — open the destination and paste", "{what} pronto(s) para mover — abra o destino e cole")
        } else {
            trf!("{what} copied", "{what} copiado(s)")
        });
    }

    pub(super) fn paste(&mut self) {
        if self.deny_write() {
            return;
        }
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        let Some(clip) = self.clip.take() else {
            return;
        };
        let prefix = self.prefix.clone();
        let cut = clip.cut;
        if !cut {
            self.clip = Some(Clip {
                bucket: clip.bucket.clone(),
                keys: clip.keys.clone(),
                cut: false,
            });
        }
        let pairs: Vec<(String, String)> = clip
            .keys
            .iter()
            .map(|key| {
                let name = key.trim_end_matches('/').rsplit('/').next().unwrap_or(key);
                let mut dst = if key.ends_with('/') {
                    format!("{prefix}{name}/")
                } else {
                    format!("{prefix}{name}")
                };
                // Pasting next to the original makes "name copy", like Finder.
                if !cut && clip.bucket == bucket && &dst == key {
                    dst = copy_name(&dst);
                }
                (key.clone(), dst)
            })
            .filter(|(from, to)| !(clip.bucket == bucket && from == to))
            .collect();
        if pairs.is_empty() {
            return;
        }
        let undo = if cut {
            UndoOp::Move { src_bucket: clip.bucket.clone(), dst_bucket: bucket.clone(), items: pairs.clone() }
        } else {
            UndoOp::Copy { bucket: bucket.clone(), keys: pairs.iter().map(|p| p.1.clone()).collect() }
        };
        self.job_undo(true, undo, async move {
            let mut n = 0;
            for (from, to) in &pairs {
                n += session.copy_tree(&clip.bucket, from, &bucket, to, cut).await?;
            }
            Ok(match (n, cut) {
                (1, true) => tr!("1 item moved", "1 item movido").into(),
                (1, false) => tr!("1 item copied", "1 item copiado").into(),
                (n, true) => trf!("{n} items moved", "{n} itens movidos"),
                (n, false) => trf!("{n} items copied", "{n} itens copiados"),
            })
        });
    }

    pub(super) fn start_rename(&mut self) {
        let items = self.selected_entries();
        if items.len() != 1 || self.read_only() {
            return;
        }
        let it = &items[0];
        self.rename = Some(Rename {
            key: it.key.clone(),
            is_dir: it.is_dir,
            text: it.name.clone(),
            focus: true,
        });
    }

    pub(super) fn commit_rename(&mut self) {
        let Some(r) = self.rename.take() else { return };
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        let name = r.text.trim().trim_matches('/').to_string();
        if name.is_empty() || name.contains('/') {
            if name.contains('/') {
                self.toast_error(tr!("The name cannot contain \"/\".", "O nome não pode conter \"/\"."));
            }
            return;
        }
        // The item's own folder (search results can come from anywhere).
        let parent = parent_of(&r.key);
        let dst = if r.is_dir {
            format!("{parent}{name}/")
        } else {
            format!("{parent}{name}")
        };
        if dst == r.key {
            return;
        }
        if self.entries.iter().any(|e| e.key == dst) {
            self.toast_error(trf!("There is already an item named \"{name}\".", "Já existe um item chamado \"{name}\"."));
            return;
        }
        // Show the new name right away; the listing refresh confirms it.
        if let Some(e) = self.entries.iter_mut().find(|e| e.key == r.key) {
            e.name = name.clone();
            e.key = dst.clone();
            self.view_dirty = true;
        }
        self.selected.clear();
        self.selected.insert(dst.clone());
        let key = r.key;
        let partial = self.next_page.is_some() || !self.searched.is_empty();
        let undo = UndoOp::Move { src_bucket: bucket.clone(), dst_bucket: bucket.clone(), items: vec![(key.clone(), dst.clone())] };
        self.job_undo(true, undo, async move {
            // The name may be taken by an item that is not in the list.
            if partial && session.exists(&bucket, &dst).await? {
                anyhow::bail!(trf!("There is already an item named \"{name}\".", "Já existe um item chamado \"{name}\"."));
            }
            session.copy_tree(&bucket, &key, &bucket, &dst, true).await?;
            Ok(String::new())
        });
    }

    pub(super) fn new_folder(&mut self) {
        if self.deny_write() {
            return;
        }
        if self.bucket.is_none() || self.in_trash() {
            return;
        }
        let mut name = tr!("New folder", "Nova pasta").to_string();
        let mut i = 2;
        while self.entries.iter().any(|e| e.is_dir && e.name == name) {
            name = trf!("New folder {i}", "Nova pasta {i}");
            i += 1;
        }
        self.input = Some(Input {
            title: tr!("New folder", "Nova pasta").into(),
            message: trf!("Create a folder in {}.", "Criar uma pasta em {}.", self.location_label()),
            value: name,
            button: tr!("Create", "Criar").into(),
            action: InputAction::NewFolder,
            focus: true,
        });
    }
}

/// "photo.jpg" -> "photo copy.jpg", folders "x/" -> "x copy/".
fn copy_name(key: &str) -> String {
    if let Some(stripped) = key.strip_suffix('/') {
        return trf!("{stripped} copy/", "{stripped} cópia/");
    }
    let (dir, name) = match key.rfind('/') {
        Some(i) => (&key[..=i], &key[i + 1..]),
        None => ("", key),
    };
    match name.rfind('.').filter(|&i| i > 0) {
        Some(i) => trf!("{dir}{} copy{}", "{dir}{} cópia{}", &name[..i], &name[i..]),
        None => trf!("{dir}{name} copy", "{dir}{name} cópia"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_names() {
        assert_eq!(copy_name("a/photo.jpg"), "a/photo copy.jpg");
        assert_eq!(copy_name("a/folder/"), "a/folder copy/");
        assert_eq!(copy_name(".env"), ".env copy");
    }
}

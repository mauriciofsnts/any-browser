//! Connecting to accounts, removing them and read-only mode.

use super::state::{Confirm, ConfirmAction, Thumb};
use super::{App, Msg};
use crate::core::accounts::{self, Account};
use crate::core::s3::Session;
use anyhow::Result;
use std::sync::Arc;

impl App {
    pub(super) fn connect(&mut self, index: usize) {
        let Some(session) = self.new_session(index) else {
            return;
        };
        self.reset_browser();
        self.last_account = Some(session.account.id.clone());
        self.account = Some(index);
        self.session = Some(session);
        self.disconnected = false;
        self.save_ui_state();
        self.load_buckets();
    }

    fn new_session(&mut self, index: usize) -> Option<Arc<Session>> {
        let account = self.accounts.get_mut(index)?;
        if account.secret.is_empty() {
            // The keyring may have been locked when the app started.
            account.load_secret();
        }
        Some(Session::new(account.clone()))
    }

    /// Clears everything that belongs to the open account and leaves none open.
    fn reset_browser(&mut self) {
        // Results still on their way belong to the account that left.
        self.buckets_generation += 1;
        self.stop_listing();
        self.next_page = None;
        self.stale = false;
        self.reveal_key = None;
        self.buckets_loading = false;
        self.replace_on_page = false;
        self.outgoing = None;
        self.visited.clear();
        self.awaiting_list = false;
        self.list_error = None;
        self.refresh_pending = None;
        self.search_due = None;
        self.searched.clear();
        self.filter.clear();
        self.account = None;
        self.session = None;
        self.connection_error = None;
        self.tabs = vec![None];
        self.active_tab = 0;
        self.bucket = None;
        self.versioning = None;
        self.prefix.clear();
        self.entries.clear();
        self.view.clear();
        self.selected.clear();
        self.cursor = None;
        self.anchor = None;
        self.back.clear();
        self.forward.clear();
        self.buckets.clear();
        self.bucket_filter.clear();
        self.thumbs.clear();
        self.gallery = None;
        self.rename = None;
        // Buckets of another account can have the same names.
        self.clip = None;
        self.undo.clear();
        self.view_dirty = true;
        self.inspector.reset_for(None);
    }

    /// Closes the account but keeps it saved, pausing its transfers.
    pub(super) fn disconnect(&mut self) {
        let Some(id) = self.account.and_then(|i| self.accounts.get(i)).map(|a| a.id.clone()) else {
            return;
        };
        let paused = self.transfers.pause_account(&id);
        self.reset_browser();
        self.disconnected = true;
        self.save_ui_state();
        self.toast_info(match paused {
            0 => tr!("Account disconnected", "Conta desconectada").to_string(),
            1 => tr!("Account disconnected. 1 transfer was paused.", "Conta desconectada. 1 transferência foi pausada.").to_string(),
            n => trf!("Account disconnected. {n} transfers were paused.", "Conta desconectada. {n} transferências foram pausadas."),
        });
    }

    /// Connects again to the open account, staying in the same folder, or to
    /// the last one used.
    pub(super) fn reconnect(&mut self) {
        let Some(index) = self.account else {
            if let Some(i) = self.last_account_index() {
                self.connect(i);
            }
            return;
        };
        self.session = self.new_session(index);
        self.connection_error = None;
        self.thumbs.retain(|_, t| matches!(t, Thumb::Ready(_)));
        self.load_buckets();
        self.start_listing(true);
    }

    pub(super) fn last_account_index(&self) -> Option<usize> {
        let id = self.last_account.as_ref()?;
        self.accounts.iter().position(|a| &a.id == id)
    }

    fn save_accounts(&mut self) -> Result<()> {
        if self.demo.is_some() {
            return Ok(());
        }
        let plain = |list: &[Account]| list.iter().filter(|a| a.secret_in_plain_text()).count();
        let before = plain(&self.accounts);
        accounts::save(&mut self.accounts)?;
        if plain(&self.accounts) > before {
            self.toast_error(tr!("Password vault unavailable: the secret key was saved in the settings file.", "Cofre de senhas indisponível: a secret key foi salva no arquivo de configuração."));
        }
        Ok(())
    }

    pub(super) fn ask_remove_account(&mut self, index: usize) {
        let Some(a) = self.accounts.get(index) else { return };
        self.confirm = Some(Confirm {
            title: trf!("Remove the account \"{}\"?", "Remover a conta \"{}\"?", a.name),
            text: tr!("The account and its saved secret key are removed from Any Browser, and its transfers are cancelled. Buckets and files in S3 are not changed.", "A conta e a secret key salva saem do Any Browser, e as transferências dela são canceladas. Os buckets e arquivos no S3 não são alterados.").into(),
            button: tr!("Remove", "Remover").into(),
            action: ConfirmAction::RemoveAccount(a.id.clone()),
        });
    }

    pub(super) fn remove_account(&mut self, id: &str) {
        let old = self.accounts.clone();
        self.accounts.retain(|a| a.id != id);
        if let Err(e) = self.save_accounts() {
            self.accounts = old;
            self.toast_error(trf!("Could not remove the account: {e:#}", "Não foi possível remover a conta: {e:#}"));
            return;
        }
        self.accounts_changed(old, None);
        self.toast_ok(tr!("Account removed from Any Browser", "Conta removida do Any Browser"));
    }

    /// Follows up on a new account list: forgets removed accounts and connects
    /// only when needed, so editing one account does not leave another.
    pub(super) fn accounts_changed(&mut self, old: Vec<Account>, selected: Option<usize>) {
        for gone in old.iter().filter(|o| !self.accounts.iter().any(|a| a.id == o.id)) {
            self.transfers.remove_account(&gone.id);
            if self.demo.is_none() {
                accounts::forget_secret(&gone.id);
            }
        }
        for a in &self.accounts {
            self.transfers.set_read_only(&a.id, a.read_only);
        }
        let current = self.account.and_then(|i| old.get(i)).map(|a| a.id.clone());
        let target = connect_after_edit(&old, &self.accounts, current.as_deref(), selected);
        self.account = current.and_then(|id| self.accounts.iter().position(|a| a.id == id));
        if let Some(i) = target {
            self.connect(i);
        } else if let Some(i) = self.account {
            let on = self.accounts[i].read_only;
            self.apply_read_only(on);
        } else {
            self.reset_browser();
            self.disconnected = !self.accounts.is_empty();
        }
        if self.last_account_index().is_none() {
            self.last_account = None;
        }
        self.save_ui_state();
    }

    pub(super) fn read_only(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.read_only())
    }

    /// Call before changing anything on the server. In read-only mode it says
    /// so and returns true.
    pub(super) fn deny_write(&mut self) -> bool {
        let deny = self.read_only();
        if deny {
            self.toast_info(tr!("Read-only. Turn on editing in the account menu.", "Somente leitura. Habilite a edição no menu da conta."));
        }
        deny
    }

    fn apply_read_only(&mut self, on: bool) {
        if let Some(s) = &self.session {
            s.set_read_only(on);
        }
        if on {
            self.rename = None;
            self.clip = None;
        }
    }

    /// The only way to turn editing on: it says what is at stake first.
    pub(super) fn ask_enable_editing(&mut self) {
        let Some(a) = self.account.and_then(|i| self.accounts.get(i)) else { return };
        self.confirm = Some(Confirm {
            title: trf!("Turn on editing in \"{}\"?", "Habilitar edição em \"{}\"?", a.name),
            text: tr!("You will be able to upload, create, rename, move and delete directly in S3. Anything deleted forever or replaced is gone: Any Browser cannot recover it.", "Você poderá enviar, criar, renomear, mover e apagar direto no S3. O que for apagado para sempre ou substituído não tem volta: o Any Browser não consegue recuperar.").into(),
            button: tr!("Turn on editing", "Habilitar edição").into(),
            action: ConfirmAction::EnableEditing(a.id.clone()),
        });
    }

    pub(super) fn set_read_only(&mut self, id: &str, on: bool) {
        let Some(i) = self.accounts.iter().position(|a| a.id == id) else { return };
        let before = std::mem::replace(&mut self.accounts[i].read_only, on);
        if let Err(e) = self.save_accounts() {
            self.accounts[i].read_only = before;
            self.toast_error(trf!("Could not save: {e:#}", "Não foi possível salvar: {e:#}"));
            return;
        }
        self.transfers.set_read_only(id, on);
        if self.account == Some(i) {
            self.apply_read_only(on);
        }
        self.toast_info(if on {
            tr!("Read-only: you can view and download without changing anything", "Somente leitura: dá para ver e baixar, sem alterar nada")
        } else {
            tr!("Editing is on for this account", "Edição habilitada nesta conta")
        });
    }

    pub(super) fn load_buckets(&mut self) {
        let Some(session) = self.session.clone() else {
            return;
        };
        self.buckets_loading = true;
        self.buckets_generation += 1;
        let generation = self.buckets_generation;
        self.spawn(async move { Msg::Buckets(generation, session.list_buckets().await) });
    }
}

/// Which account to connect to after the account list was edited: a new one
/// that is selected, the open one if how it connects changed, or, with none
/// open, the selected one if it was changed. `None` leaves things as they are.
fn connect_after_edit(old: &[Account], new: &[Account], current: Option<&str>, selected: Option<usize>) -> Option<usize> {
    let changed = |i: &usize| !old.iter().any(|o| o.same_connection(&new[*i]));
    let selected = selected.filter(|&i| i < new.len());
    if let Some(i) = selected.filter(|&i| !old.iter().any(|o| o.id == new[i].id)) {
        return Some(i);
    }
    match current.and_then(|id| new.iter().position(|a| a.id == id)) {
        Some(i) => Some(i).filter(changed),
        // The open account was just removed: do not jump to another one.
        None if current.is_some() => None,
        None => selected.filter(changed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(id: &str) -> Account {
        Account { id: id.into(), access_key: "k".into(), secret: "s".into(), ..Default::default() }
    }

    #[test]
    fn connects_only_when_needed() {
        let old = vec![account("a"), account("b")];
        // Nothing changed, another account selected: stay.
        assert_eq!(connect_after_edit(&old, &old, Some("a"), Some(1)), None);
        assert_eq!(connect_after_edit(&old, &old, None, Some(1)), None);
        // Name and read-only do not need a new connection.
        let mut new = old.clone();
        new[0].name = "Outro nome".into();
        new[0].read_only = true;
        assert_eq!(connect_after_edit(&old, &new, Some("a"), Some(0)), None);
        // The open account's key changed, whatever is selected.
        new[0].secret = "other".into();
        assert_eq!(connect_after_edit(&old, &new, Some("a"), Some(1)), Some(0));
        // Disconnected: connect to the account that was edited.
        assert_eq!(connect_after_edit(&old, &new, None, Some(0)), Some(0));
        // A new account.
        new.push(account("c"));
        assert_eq!(connect_after_edit(&old, &new, Some("b"), Some(2)), Some(2));
        // The open account was removed; the list may be empty.
        assert_eq!(connect_after_edit(&old, &old[1..], Some("a"), Some(0)), None);
        assert_eq!(connect_after_edit(&old, &[], Some("a"), Some(0)), None);
    }
}

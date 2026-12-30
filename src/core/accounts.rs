//! Saved S3 accounts. Account details live in a JSON file in the user's
//! config folder; secret keys go to the system keyring (Secret Service on
//! Linux, Credential Manager on Windows, Keychain on macOS). When no keyring
//! is available the secret is kept in the JSON file and the UI says so.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const KEYRING_SERVICE: &str = "any-browser";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AccountKind {
    #[default]
    Aws,
    Compatible,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub kind: AccountKind,
    /// Endpoint URL for S3-compatible services, e.g. `http://localhost:9000`.
    #[serde(default)]
    pub endpoint: String,
    pub region: String,
    pub access_key: String,
    #[serde(default)]
    pub path_style: bool,
    /// Only browse and download: nothing in the buckets can be changed. On
    /// unless the user turned editing on, also for accounts saved before this
    /// field existed.
    #[serde(default = "read_only_by_default")]
    pub read_only: bool,
    /// Only set when the system keyring could not be used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_plain: Option<String>,
    /// Secret key while editing or after loading; never written to JSON.
    #[serde(skip)]
    pub secret: String,
}

fn read_only_by_default() -> bool {
    true
}

impl Account {
    pub fn new_blank() -> Self {
        Account {
            id: format!("{:x}", chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)),
            name: tr!("New account", "Nova conta").into(),
            region: "us-east-1".into(),
            read_only: read_only_by_default(),
            ..Default::default()
        }
    }

    pub fn secret_in_plain_text(&self) -> bool {
        self.secret_plain.is_some()
    }

    /// Whether both connect the same way (the name and the read-only switch
    /// can change without connecting again).
    pub fn same_connection(&self, other: &Account) -> bool {
        self.id == other.id
            && self.kind == other.kind
            && self.endpoint == other.endpoint
            && self.region == other.region
            && self.access_key == other.access_key
            && self.path_style == other.path_style
            && self.secret == other.secret
    }

    /// Reads the secret key from where it was saved. Leaves it empty when the
    /// keyring is locked, so connecting again later can try once more.
    pub fn load_secret(&mut self) {
        self.secret = match &self.secret_plain {
            Some(s) => s.clone(),
            None => keyring_entry(&self.id)
                .and_then(|e| e.get_password())
                .unwrap_or_default(),
        };
    }
}

#[derive(Default, Serialize, Deserialize)]
struct AccountsFile {
    accounts: Vec<Account>,
}

pub fn config_dir() -> PathBuf {
    directories::ProjectDirs::from("dev", "anybrowser", "any-browser")
        .map(|d| d.config_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn accounts_path() -> PathBuf {
    config_dir().join("accounts.json")
}

fn keyring_entry(id: &str) -> keyring::Result<keyring::Entry> {
    keyring::Entry::new(KEYRING_SERVICE, id)
}

pub fn load() -> Result<Vec<Account>> {
    let path = accounts_path();
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(&path)
        .with_context(|| trf!("reading {}", "lendo {}", path.display()))?;
    let file: AccountsFile = serde_json::from_str(&text).context(tr!("invalid accounts.json", "accounts.json inválido"))?;
    let mut accounts = file.accounts;
    for a in &mut accounts {
        a.load_secret();
    }
    Ok(accounts)
}

/// Saves every account. Secrets are written to the keyring; if that fails the
/// secret is stored in the JSON file instead (and `secret_plain` is set).
pub fn save(accounts: &mut [Account]) -> Result<()> {
    for a in accounts.iter_mut() {
        // Empty usually means the keyring was locked when the app started:
        // do not overwrite the secret it still holds.
        if a.secret.is_empty() {
            continue;
        }
        let stored = keyring_entry(&a.id).and_then(|e| e.set_password(&a.secret));
        a.secret_plain = match stored {
            Ok(()) => None,
            Err(_) => Some(a.secret.clone()),
        };
    }
    let path = accounts_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let file = AccountsFile {
        accounts: accounts.to_vec(),
    };
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&file)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

pub fn forget_secret(id: &str) {
    if let Ok(e) = keyring_entry(id) {
        let _ = e.delete_credential();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_is_off_until_turned_on() {
        assert!(Account::new_blank().read_only);
        // As saved by 0.1.0, which had no read-only mode.
        let old = r#"{"id":"1","name":"a","kind":"Aws","region":"us-east-1","access_key":"k"}"#;
        let mut account: Account = serde_json::from_str(old).unwrap();
        assert!(account.read_only);
        account.read_only = false;
        let saved = serde_json::to_string(&account).unwrap();
        assert!(!serde_json::from_str::<Account>(&saved).unwrap().read_only);
    }
}

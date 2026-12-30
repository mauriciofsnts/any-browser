//! Thin layer over `aws-sdk-s3`: one `Session` per account, with a client per
//! bucket region on AWS, and the operations the UI needs.

mod acl;
mod buckets;
mod list;
mod objects;
mod versions;

pub use versions::download_version_to;

use crate::core::accounts::{Account, AccountKind};
use anyhow::{Result, anyhow};
use aws_sdk_s3::Client;
use aws_sdk_s3::config::{
    BehaviorVersion, Credentials, Region, RequestChecksumCalculation, ResponseChecksumValidation,
};
use aws_sdk_s3::error::{ProvideErrorMetadata, SdkError};
use aws_sdk_s3::primitives::DateTime as AwsDateTime;
use chrono::{DateTime, Utc};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Turns SDK errors into readable messages (the default Display is just "service error").
pub trait S3Ctx<T> {
    fn s3(self) -> Result<T>;
}

impl<T, E> S3Ctx<T> for std::result::Result<T, SdkError<E>>
where
    E: ProvideErrorMetadata + std::error::Error + Send + Sync + 'static,
{
    fn s3(self) -> Result<T> {
        self.map_err(|e| anyhow!(readable(&e)))
    }
}

/// What the service answered or, without an answer, every cause in the chain.
fn readable<E>(error: &SdkError<E>) -> String
where
    E: ProvideErrorMetadata + std::error::Error + 'static,
{
    if let Some(answer) = error.raw_response() {
        // Some answers have no body (to HEAD requests, for one), only a status.
        let status = answer.status().as_u16();
        return match (error.message(), error.code()) {
            (Some(message), Some(code)) => format!("{message} ({code})"),
            (Some(text), None) | (None, Some(text)) => format!("{text} (HTTP {status})"),
            (None, None) => format!("HTTP {status}"),
        };
    }
    let mut parts: Vec<String> = Vec::new();
    for e in std::iter::successors(Some(error as &dyn std::error::Error), |e| e.source()) {
        let text = e.to_string();
        // Wrappers often repeat the text of what they wrap.
        if !parts.last().is_some_and(|last| last.contains(&text)) {
            parts.push(text);
        }
    }
    parts.join(": ")
}

pub fn to_chrono(d: Option<&AwsDateTime>) -> Option<DateTime<Utc>> {
    d.and_then(|d| DateTime::from_timestamp(d.secs(), d.subsec_nanos()))
}

const KEY_ENCODE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'/')
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

/// The `x-amz-copy-source` value for a key (and optional version).
pub fn copy_source(bucket: &str, key: &str, version: Option<&str>) -> String {
    let mut s = format!("{}/{}", bucket, utf8_percent_encode(key, KEY_ENCODE));
    if let Some(v) = version {
        s.push_str("?versionId=");
        s.push_str(&utf8_percent_encode(v, NON_ALPHANUMERIC).to_string());
    }
    s
}

#[derive(Clone, Debug)]
pub struct BucketInfo {
    pub name: String,
    pub created: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug)]
pub struct Entry {
    /// Name shown in the list (last path segment, folders without the `/`).
    pub name: String,
    /// Full key; folders end with `/`.
    pub key: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug)]
pub struct ObjectInfo {
    pub key: String,
    pub size: u64,
    pub modified: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, Default)]
pub struct ObjectProps {
    pub etag: String,
    pub size: u64,
    pub modified: Option<DateTime<Utc>>,
    pub storage_class: String,
    pub version_id: String,
    pub encryption: String,
    pub content_type: String,
    pub cache_control: String,
    pub content_disposition: String,
    pub content_encoding: String,
    pub metadata: Vec<(String, String)>,
}

#[derive(Clone, Debug)]
pub struct GrantInfo {
    pub grantee: String,
    /// Granted to everyone.
    pub public: bool,
    pub permission: String,
}

#[derive(Clone, Debug)]
pub struct VersionInfo {
    pub version_id: String,
    pub is_latest: bool,
    pub is_delete_marker: bool,
    pub size: u64,
    pub modified: Option<DateTime<Utc>>,
}

/// Which part of a listing to fetch. Every page is one billed request of up to
/// 1000 keys, so callers ask only for what they need.
#[derive(Clone, Debug, Default)]
pub struct Pages {
    /// Where the last listing stopped; `None` starts from the beginning.
    pub from: Option<String>,
    /// Stop after this many pages.
    pub max: usize,
    /// Go on past `max` until this key was reached, within reason.
    pub until: Option<String>,
}

/// Extra pages fetched at most to reach `Pages::until`.
const UNTIL_MAX: usize = 20;

impl Pages {
    pub fn first(max: usize) -> Self {
        Pages { max, ..Default::default() }
    }

    fn enough(&self, fetched: usize, last_key: Option<&str>) -> bool {
        let reached = match (&self.until, last_key) {
            (Some(u), Some(k)) => k >= u.as_str(),
            (Some(_), None) => false,
            (None, _) => true,
        };
        fetched >= self.max && (reached || fetched >= self.max.saturating_add(UNTIL_MAX))
    }
}

/// What to look for in a search.
pub struct Search {
    pub query: String,
    /// Stop after this many results.
    pub limit: usize,
    /// Folders already found, when continuing a search.
    pub seen_dirs: HashSet<String>,
}

impl Search {
    pub fn new(query: &str, limit: usize) -> Self {
        Search { query: query.to_string(), limit, seen_dirs: HashSet::new() }
    }
}

pub struct Session {
    pub account: Account,
    /// Shared by everything using this session, transfers included, so
    /// switching it takes effect right away.
    read_only: AtomicBool,
    base: Client,
    per_bucket: Mutex<HashMap<String, Client>>,
}

impl Session {
    pub fn new(account: Account) -> Arc<Self> {
        let region = if account.region.trim().is_empty() {
            "us-east-1".to_string()
        } else {
            account.region.trim().to_string()
        };
        let base = build_client(&account, &region);
        Arc::new(Session {
            read_only: AtomicBool::new(account.read_only),
            account,
            base,
            per_bucket: Mutex::new(HashMap::new()),
        })
    }

    pub fn read_only(&self) -> bool {
        self.read_only.load(Ordering::Relaxed)
    }

    pub fn set_read_only(&self, on: bool) {
        self.read_only.store(on, Ordering::Relaxed);
    }

    /// Every operation that changes something on the server starts here, so
    /// a read-only account is safe even if the interface misses a case.
    fn ensure_writable(&self) -> Result<()> {
        if self.read_only() {
            return Err(anyhow!(tr!("this account is read-only", "esta conta está em modo somente leitura")));
        }
        Ok(())
    }

    /// The client to use for a bucket. On AWS this looks up the bucket's
    /// region once, so buckets outside the account's region work too.
    pub async fn client(&self, bucket: &str) -> Client {
        if self.account.kind != AccountKind::Aws {
            return self.base.clone();
        }
        if let Some(c) = self.per_bucket.lock().unwrap().get(bucket) {
            return c.clone();
        }
        let region = match self.base.get_bucket_location().bucket(bucket).send().await {
            Ok(out) => match out.location_constraint() {
                None => "us-east-1".to_string(),
                Some(c) => match c.as_str() {
                    "" => "us-east-1".to_string(),
                    "EU" => "eu-west-1".to_string(),
                    other => other.to_string(),
                },
            },
            Err(_) => return self.base.clone(),
        };
        let client = build_client(&self.account, &region);
        self.per_bucket
            .lock()
            .unwrap()
            .insert(bucket.to_string(), client.clone());
        client
    }
}

fn build_client(account: &Account, region: &str) -> Client {
    let creds = Credentials::new(
        account.access_key.trim(),
        account.secret.trim(),
        None,
        None,
        "any-browser",
    );
    let mut b = aws_sdk_s3::Config::builder()
        .behavior_version(BehaviorVersion::latest())
        .region(Region::new(region.to_string()))
        .credentials_provider(creds)
        .force_path_style(account.path_style);
    if account.kind == AccountKind::Compatible {
        if !account.endpoint.trim().is_empty() {
            b = b.endpoint_url(account.endpoint.trim());
        }
        // Many S3-compatible services reject the SDK's newer default checksums.
        b = b
            .request_checksum_calculation(RequestChecksumCalculation::WhenRequired)
            .response_checksum_validation(ResponseChecksumValidation::WhenRequired);
    }
    Client::from_conf(b.build())
}

//! Thin layer over `aws-sdk-s3`: one `Session` per account, with a client per
//! bucket region on AWS, and the operations the UI needs.

use crate::accounts::{Account, AccountKind};
use anyhow::{Result, anyhow};
use aws_sdk_s3::Client;
use aws_sdk_s3::config::{
    BehaviorVersion, Credentials, Region, RequestChecksumCalculation, ResponseChecksumValidation,
};
use aws_sdk_s3::presigning::PresigningConfig;
use aws_sdk_s3::primitives::{ByteStream, DateTime as AwsDateTime};
use aws_sdk_s3::types::{
    BucketLocationConstraint, BucketVersioningStatus, CreateBucketConfiguration, Delete,
    MetadataDirective, ObjectCannedAcl, ObjectIdentifier, VersioningConfiguration,
};
use chrono::{DateTime, Utc};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Turns SDK errors into readable messages (the default Display is just "service error").
pub trait S3Ctx<T> {
    fn s3(self) -> Result<T>;
}

impl<T, E: std::error::Error + Send + Sync + 'static> S3Ctx<T> for std::result::Result<T, E> {
    fn s3(self) -> Result<T> {
        self.map_err(|e| anyhow!("{}", aws_sdk_s3::error::DisplayErrorContext(&e)))
    }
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
            return Err(anyhow!("esta conta está em modo somente leitura"));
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

    pub async fn list_buckets(&self) -> Result<Vec<BucketInfo>> {
        let mut out = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let resp = self
                .base
                .list_buckets()
                .set_continuation_token(token.clone())
                .send()
                .await
                .s3()?;
            for b in resp.buckets() {
                out.push(BucketInfo {
                    name: b.name().unwrap_or_default().to_string(),
                    created: to_chrono(b.creation_date()),
                });
            }
            match resp.continuation_token() {
                Some(t) if !t.is_empty() && Some(t) != token.as_deref() => {
                    token = Some(t.to_string())
                }
                _ => break,
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    /// Lists one level of a folder, calling `page` for every page received
    /// with its entries and, when there is more, where to continue.
    pub async fn list_folder(
        &self,
        bucket: &str,
        prefix: &str,
        pages: Pages,
        mut page: impl FnMut(Vec<Entry>, Option<String>),
    ) -> Result<()> {
        let client = self.client(bucket).await;
        let mut token = pages.from.clone();
        let mut fetched = 0;
        loop {
            let resp = client
                .list_objects_v2()
                .bucket(bucket)
                .prefix(prefix)
                .delimiter("/")
                .set_continuation_token(token.take())
                .send()
                .await
                .s3()?;
            let mut entries = Vec::new();
            for p in resp.common_prefixes() {
                let key = p.prefix().unwrap_or_default().to_string();
                let name = key[prefix.len()..].trim_end_matches('/').to_string();
                entries.push(Entry {
                    name,
                    key,
                    is_dir: true,
                    size: 0,
                    modified: None,
                });
            }
            for o in resp.contents() {
                let key = o.key().unwrap_or_default().to_string();
                if key == prefix {
                    continue; // the folder marker itself
                }
                entries.push(Entry {
                    name: key[prefix.len()..].to_string(),
                    key,
                    is_dir: false,
                    size: o.size().unwrap_or(0).max(0) as u64,
                    modified: to_chrono(o.last_modified()),
                });
            }
            fetched += 1;
            // Files and folders come in separate lists, each in key order.
            let last_key = entries.iter().map(|e| e.key.as_str()).max().map(str::to_string);
            token = resp.next_continuation_token().filter(|_| resp.is_truncated().unwrap_or(false)).map(str::to_string);
            page(entries, token.clone());
            if token.is_none() || pages.enough(fetched, last_key.as_deref()) {
                return Ok(());
            }
        }
    }

    /// Whether a file, or anything in a folder (key ending in `/`), exists.
    /// One request, however big the folder.
    pub async fn exists(&self, bucket: &str, key: &str) -> Result<bool> {
        let client = self.client(bucket).await;
        let resp = client.list_objects_v2().bucket(bucket).prefix(key).max_keys(1).send().await.s3()?;
        // The key itself sorts before everything it is a prefix of.
        Ok(resp.contents().first().and_then(|o| o.key()).is_some_and(|k| key.ends_with('/') || k == key))
    }

    /// Every object under a prefix (recursive).
    pub async fn list_all(&self, bucket: &str, prefix: &str) -> Result<Vec<ObjectInfo>> {
        let client = self.client(bucket).await;
        let mut out = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let resp = client
                .list_objects_v2()
                .bucket(bucket)
                .prefix(prefix)
                .set_continuation_token(token.take())
                .send()
                .await
                .s3()?;
            for o in resp.contents() {
                out.push(ObjectInfo {
                    key: o.key().unwrap_or_default().to_string(),
                    size: o.size().unwrap_or(0).max(0) as u64,
                    modified: to_chrono(o.last_modified()),
                });
            }
            match resp.next_continuation_token() {
                Some(t) if resp.is_truncated().unwrap_or(false) => token = Some(t.to_string()),
                _ => break,
            }
        }
        Ok(out)
    }

    /// Searches every key under `prefix` for names containing `query`
    /// (case-insensitive). Folders match by name too, also those that exist
    /// only as part of longer keys. Results arrive page by page, with where
    /// to continue; the search stops after `pages` or `limit` results.
    /// `seen_dirs` has the folders already found, when continuing.
    pub async fn search(
        &self,
        bucket: &str,
        prefix: &str,
        query: &str,
        limit: usize,
        pages: Pages,
        mut seen_dirs: std::collections::HashSet<String>,
        mut page: impl FnMut(Vec<Entry>, Option<String>),
    ) -> Result<()> {
        let client = self.client(bucket).await;
        let query = query.to_lowercase();
        let mut found = 0usize;
        let mut fetched = 0;
        let mut token = pages.from.clone();
        loop {
            let resp = client
                .list_objects_v2()
                .bucket(bucket)
                .prefix(prefix)
                .set_continuation_token(token.take())
                .send()
                .await
                .s3()?;
            let mut entries = Vec::new();
            for o in resp.contents() {
                let key = o.key().unwrap_or_default();
                if crate::trash::is_trash_key(key) {
                    continue;
                }
                let rel = &key[prefix.len().min(key.len())..];
                // Folders along the way.
                let mut end = 0;
                while let Some(i) = rel[end..].find('/') {
                    let seg_start = end;
                    end += i + 1;
                    let seg = &rel[seg_start..end - 1];
                    let dir_key = format!("{prefix}{}", &rel[..end]);
                    if seg.to_lowercase().contains(&query) && seen_dirs.insert(dir_key.clone()) {
                        entries.push(Entry { name: seg.to_string(), key: dir_key, is_dir: true, size: 0, modified: None });
                    }
                }
                if key.ends_with('/') {
                    continue;
                }
                let name = &rel[end..];
                if name.to_lowercase().contains(&query) {
                    entries.push(Entry {
                        name: name.to_string(),
                        key: key.to_string(),
                        is_dir: false,
                        size: o.size().unwrap_or(0).max(0) as u64,
                        modified: to_chrono(o.last_modified()),
                    });
                }
            }
            found += entries.len();
            fetched += 1;
            token = resp.next_continuation_token().filter(|_| resp.is_truncated().unwrap_or(false)).map(str::to_string);
            page(entries, token.clone());
            if token.is_none() || found >= limit || fetched >= pages.max {
                return Ok(());
            }
        }
    }

    pub async fn create_bucket(&self, name: &str) -> Result<()> {
        self.ensure_writable()?;
        let mut req = self.base.create_bucket().bucket(name);
        let region = self.account.region.trim();
        if self.account.kind == AccountKind::Aws && !region.is_empty() && region != "us-east-1" {
            req = req.create_bucket_configuration(
                CreateBucketConfiguration::builder()
                    .location_constraint(BucketLocationConstraint::from(region))
                    .build(),
            );
        }
        req.send().await.s3()?;
        Ok(())
    }

    pub async fn delete_bucket(&self, name: &str) -> Result<()> {
        self.ensure_writable()?;
        let client = self.client(name).await;
        client.delete_bucket().bucket(name).send().await.s3()?;
        Ok(())
    }

    pub async fn create_folder(&self, bucket: &str, key: &str) -> Result<()> {
        self.ensure_writable()?;
        let client = self.client(bucket).await;
        client
            .put_object()
            .bucket(bucket)
            .key(key)
            .body(ByteStream::from_static(b""))
            .send()
            .await
            .s3()?;
        Ok(())
    }

    /// Deletes keys in batches of 1000. Keys ending in `/` are expanded to
    /// everything under them.
    pub async fn delete_keys(&self, bucket: &str, keys: &[String]) -> Result<usize> {
        self.ensure_writable()?;
        let mut all = Vec::new();
        for k in keys {
            if k.ends_with('/') {
                all.extend(self.list_all(bucket, k).await?.into_iter().map(|o| o.key));
                all.push(k.clone());
            } else {
                all.push(k.clone());
            }
        }
        all.sort();
        all.dedup();
        let client = self.client(bucket).await;
        for chunk in all.chunks(1000) {
            let objects = chunk
                .iter()
                .map(|k| ObjectIdentifier::builder().key(k).build())
                .collect::<std::result::Result<Vec<_>, _>>()
                .s3()?;
            let delete = Delete::builder()
                .set_objects(Some(objects))
                .quiet(true)
                .build()
                .s3()?;
            let resp = client
                .delete_objects()
                .bucket(bucket)
                .delete(delete)
                .send()
                .await
                .s3()?;
            if let Some(e) = resp.errors().first() {
                return Err(anyhow!(
                    "não foi possível apagar {}: {}",
                    e.key().unwrap_or_default(),
                    e.message().unwrap_or_default()
                ));
            }
        }
        Ok(all.len())
    }

    pub async fn copy_object(
        &self,
        src_bucket: &str,
        src_key: &str,
        dst_bucket: &str,
        dst_key: &str,
    ) -> Result<()> {
        self.ensure_writable()?;
        let client = self.client(dst_bucket).await;
        client
            .copy_object()
            .bucket(dst_bucket)
            .key(dst_key)
            .copy_source(copy_source(src_bucket, src_key, None))
            .send()
            .await
            .s3()?;
        Ok(())
    }

    /// Copies (and with `remove_source`, moves) a file or a whole folder.
    /// `src` may be a key or a folder prefix ending in `/`; `dst` is the new
    /// key or prefix. Returns the number of objects copied.
    pub async fn copy_tree(
        &self,
        src_bucket: &str,
        src: &str,
        dst_bucket: &str,
        dst: &str,
        remove_source: bool,
    ) -> Result<usize> {
        self.ensure_writable()?;
        if src == dst && src_bucket == dst_bucket {
            return Ok(0);
        }
        let pairs: Vec<(String, String)> = if src.ends_with('/') {
            if dst_bucket == src_bucket && dst.starts_with(src) {
                return Err(anyhow!("não dá para copiar uma pasta para dentro dela mesma"));
            }
            self.list_all(src_bucket, src)
                .await?
                .into_iter()
                .map(|o| {
                    let rest = o.key[src.len()..].to_string();
                    (o.key, format!("{dst}{rest}"))
                })
                .collect()
        } else {
            vec![(src.to_string(), dst.to_string())]
        };
        for (from, to) in &pairs {
            self.copy_object(src_bucket, from, dst_bucket, to).await?;
        }
        if remove_source {
            let mut keys: Vec<String> = pairs.iter().map(|(f, _)| f.clone()).collect();
            if src.ends_with('/') {
                keys.push(src.to_string());
            }
            self.delete_keys(src_bucket, &keys).await?;
        }
        Ok(pairs.len())
    }

    pub async fn head(&self, bucket: &str, key: &str) -> Result<ObjectProps> {
        let client = self.client(bucket).await;
        let h = client.head_object().bucket(bucket).key(key).send().await.s3()?;
        let mut metadata: Vec<(String, String)> = h
            .metadata()
            .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        metadata.sort();
        Ok(ObjectProps {
            size: h.content_length().unwrap_or(0).max(0) as u64,
            etag: h.e_tag().unwrap_or_default().trim_matches('"').to_string(),
            modified: to_chrono(h.last_modified()),
            storage_class: h
                .storage_class()
                .map(|s| s.as_str().to_string())
                .unwrap_or_else(|| "STANDARD".into()),
            version_id: h.version_id().unwrap_or_default().to_string(),
            encryption: h
                .server_side_encryption()
                .map(|s| s.as_str().to_string())
                .unwrap_or_default(),
            content_type: h.content_type().unwrap_or_default().to_string(),
            cache_control: h.cache_control().unwrap_or_default().to_string(),
            content_disposition: h.content_disposition().unwrap_or_default().to_string(),
            content_encoding: h.content_encoding().unwrap_or_default().to_string(),
            metadata,
        })
    }

    /// Rewrites an object's headers and user metadata (a copy onto itself).
    pub async fn update_metadata(&self, bucket: &str, key: &str, p: &ObjectProps) -> Result<()> {
        self.ensure_writable()?;
        let client = self.client(bucket).await;
        let meta: HashMap<String, String> = p
            .metadata
            .iter()
            .filter(|(k, _)| !k.trim().is_empty())
            .map(|(k, v)| (k.trim().to_lowercase(), v.clone()))
            .collect();
        let opt = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_string());
        client
            .copy_object()
            .bucket(bucket)
            .key(key)
            .copy_source(copy_source(bucket, key, None))
            .metadata_directive(MetadataDirective::Replace)
            .set_content_type(opt(&p.content_type))
            .set_cache_control(opt(&p.cache_control))
            .set_content_disposition(opt(&p.content_disposition))
            .set_content_encoding(opt(&p.content_encoding))
            .set_metadata(Some(meta))
            .send()
            .await
            .s3()?;
        Ok(())
    }

    pub async fn get_acl(&self, bucket: &str, key: &str) -> Result<(String, Vec<GrantInfo>)> {
        let client = self.client(bucket).await;
        let acl = client.get_object_acl().bucket(bucket).key(key).send().await.s3()?;
        let owner = acl
            .owner()
            .map(|o| {
                o.display_name()
                    .or(o.id())
                    .unwrap_or_default()
                    .to_string()
            })
            .unwrap_or_default();
        let grants = acl
            .grants()
            .iter()
            .map(|g| {
                let grantee = g
                    .grantee()
                    .map(|ge| {
                        if let Some(uri) = ge.uri() {
                            match uri.rsplit('/').next().unwrap_or(uri) {
                                "AllUsers" => "Todos (público)".to_string(),
                                "AuthenticatedUsers" => "Usuários autenticados da AWS".to_string(),
                                other => other.to_string(),
                            }
                        } else {
                            ge.display_name()
                                .or(ge.id())
                                .or(ge.email_address())
                                .unwrap_or_default()
                                .to_string()
                        }
                    })
                    .unwrap_or_default();
                GrantInfo {
                    grantee,
                    permission: g
                        .permission()
                        .map(|p| p.as_str().to_string())
                        .unwrap_or_default(),
                }
            })
            .collect();
        Ok((owner, grants))
    }

    pub async fn set_canned_acl(&self, bucket: &str, key: &str, public: bool) -> Result<()> {
        self.ensure_writable()?;
        let client = self.client(bucket).await;
        let acl = if public {
            ObjectCannedAcl::PublicRead
        } else {
            ObjectCannedAcl::Private
        };
        client
            .put_object_acl()
            .bucket(bucket)
            .key(key)
            .acl(acl)
            .send()
            .await
            .s3()?;
        Ok(())
    }

    pub async fn presign(&self, bucket: &str, key: &str, expires: Duration) -> Result<String> {
        let client = self.client(bucket).await;
        let req = client
            .get_object()
            .bucket(bucket)
            .key(key)
            .presigned(PresigningConfig::expires_in(expires).s3()?)
            .await
            .s3()?;
        Ok(req.uri().to_string())
    }

    pub async fn versioning(&self, bucket: &str) -> Result<String> {
        let client = self.client(bucket).await;
        let v = client.get_bucket_versioning().bucket(bucket).send().await.s3()?;
        Ok(v.status()
            .map(|s| s.as_str().to_string())
            .unwrap_or_else(|| "Desativado".into()))
    }

    pub async fn set_versioning(&self, bucket: &str, enabled: bool) -> Result<()> {
        self.ensure_writable()?;
        let client = self.client(bucket).await;
        let status = if enabled {
            BucketVersioningStatus::Enabled
        } else {
            BucketVersioningStatus::Suspended
        };
        client
            .put_bucket_versioning()
            .bucket(bucket)
            .versioning_configuration(VersioningConfiguration::builder().status(status).build())
            .send()
            .await
            .s3()?;
        Ok(())
    }

    pub async fn versions(&self, bucket: &str, key: &str) -> Result<Vec<VersionInfo>> {
        let client = self.client(bucket).await;
        let mut out = Vec::new();
        let mut key_marker: Option<String> = None;
        let mut version_marker: Option<String> = None;
        loop {
            let resp = client
                .list_object_versions()
                .bucket(bucket)
                .prefix(key)
                .set_key_marker(key_marker.take())
                .set_version_id_marker(version_marker.take())
                .send()
                .await
                .s3()?;
            for v in resp.versions() {
                if v.key() != Some(key) {
                    continue;
                }
                out.push(VersionInfo {
                    version_id: v.version_id().unwrap_or("null").to_string(),
                    is_latest: v.is_latest().unwrap_or(false),
                    is_delete_marker: false,
                    size: v.size().unwrap_or(0).max(0) as u64,
                    modified: to_chrono(v.last_modified()),
                });
            }
            for d in resp.delete_markers() {
                if d.key() != Some(key) {
                    continue;
                }
                out.push(VersionInfo {
                    version_id: d.version_id().unwrap_or("null").to_string(),
                    is_latest: d.is_latest().unwrap_or(false),
                    is_delete_marker: true,
                    size: 0,
                    modified: to_chrono(d.last_modified()),
                });
            }
            if resp.is_truncated().unwrap_or(false) {
                key_marker = resp.next_key_marker().map(str::to_string);
                version_marker = resp.next_version_id_marker().map(str::to_string);
                if key_marker.is_none() {
                    break;
                }
            } else {
                break;
            }
        }
        out.sort_by(|a, b| b.modified.cmp(&a.modified));
        Ok(out)
    }

    /// The first `max` bytes of an object (for previews).
    pub async fn get_bytes(&self, bucket: &str, key: &str, max: u64) -> Result<(Vec<u8>, u64)> {
        let client = self.client(bucket).await;
        let resp = client
            .get_object()
            .bucket(bucket)
            .key(key)
            .range(format!("bytes=0-{}", max.saturating_sub(1)))
            .send()
            .await
            .s3()?;
        let total = resp
            .content_range()
            .and_then(|r| r.rsplit('/').next())
            .and_then(|t| t.parse().ok())
            .or(resp.content_length().map(|l| l.max(0) as u64))
            .unwrap_or(0);
        let data = resp.body.collect().await.map_err(|e| anyhow!("{e}"))?.into_bytes().to_vec();
        Ok((data, total))
    }

    pub async fn delete_version(&self, bucket: &str, key: &str, version: &str) -> Result<()> {
        self.ensure_writable()?;
        let client = self.client(bucket).await;
        client
            .delete_object()
            .bucket(bucket)
            .key(key)
            .version_id(version)
            .send()
            .await
            .s3()?;
        Ok(())
    }

    /// Makes an old version the current one again by copying it over the key.
    pub async fn restore_version(&self, bucket: &str, key: &str, version: &str) -> Result<()> {
        self.ensure_writable()?;
        let client = self.client(bucket).await;
        client
            .copy_object()
            .bucket(bucket)
            .key(key)
            .copy_source(copy_source(bucket, key, Some(version)))
            .send()
            .await
            .s3()?;
        Ok(())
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

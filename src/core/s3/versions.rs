//! Bucket versioning and the old versions of objects.

use super::{S3Ctx, Session, VersionInfo, copy_source, to_chrono};
use anyhow::Result;
use aws_sdk_s3::types::{BucketVersioningStatus, VersioningConfiguration};
use tokio::io::AsyncWriteExt;

impl Session {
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
        out.sort_by_key(|v| std::cmp::Reverse(v.modified));
        Ok(out)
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

pub async fn download_version_to(session: &Session, bucket: &str, key: &str, version: &str, path: &std::path::Path) -> Result<()> {
    let client = session.client(bucket).await;
    let mut resp = client.get_object().bucket(bucket).key(key).version_id(version).send().await.s3()?;
    let mut file = tokio::fs::File::create(path).await?;
    while let Some(chunk) = resp.body.next().await {
        let chunk = chunk.map_err(|e| anyhow::anyhow!("{e}"))?;
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    Ok(())
}

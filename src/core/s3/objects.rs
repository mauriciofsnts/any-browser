//! Reading, copying and deleting objects, and their metadata and links.

use super::{ObjectProps, S3Ctx, Session, copy_source, to_chrono};
use anyhow::{Result, anyhow};
use aws_sdk_s3::presigning::PresigningConfig;
use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::types::{Delete, MetadataDirective, ObjectIdentifier};
use std::collections::HashMap;
use std::time::Duration;

impl Session {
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
                .collect::<std::result::Result<Vec<_>, _>>()?;
            let delete = Delete::builder()
                .set_objects(Some(objects))
                .quiet(true)
                .build()?;
            let resp = client
                .delete_objects()
                .bucket(bucket)
                .delete(delete)
                .send()
                .await
                .s3()?;
            if let Some(e) = resp.errors().first() {
                return Err(anyhow!(trf!(
                    "could not delete {}: {}", "não foi possível apagar {}: {}",
                    e.key().unwrap_or_default(),
                    e.message().unwrap_or_default()
                )));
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
                return Err(anyhow!(tr!("a folder cannot be copied into itself", "não dá para copiar uma pasta para dentro dela mesma")));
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

    pub async fn presign(&self, bucket: &str, key: &str, expires: Duration) -> Result<String> {
        let client = self.client(bucket).await;
        let req = client
            .get_object()
            .bucket(bucket)
            .key(key)
            .presigned(PresigningConfig::expires_in(expires)?)
            .await
            .s3()?;
        Ok(req.uri().to_string())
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
}

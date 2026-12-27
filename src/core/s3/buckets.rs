//! Listing, creating and deleting buckets.

use super::{BucketInfo, S3Ctx, Session, to_chrono};
use crate::core::accounts::AccountKind;
use anyhow::Result;
use aws_sdk_s3::types::{BucketLocationConstraint, CreateBucketConfiguration};

impl Session {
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
}

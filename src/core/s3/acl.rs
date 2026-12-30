//! Who can access an object.

use super::{GrantInfo, S3Ctx, Session};
use anyhow::Result;
use aws_sdk_s3::types::ObjectCannedAcl;

impl Session {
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
                                "AllUsers" => tr!("Everyone (public)", "Todos (público)").to_string(),
                                "AuthenticatedUsers" => tr!("Authenticated AWS users", "Usuários autenticados da AWS").to_string(),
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
                let public = g.grantee().and_then(|ge| ge.uri()).is_some_and(|uri| uri.ends_with("/AllUsers"));
                GrantInfo {
                    public,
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
}

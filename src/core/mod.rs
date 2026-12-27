//! Everything that is not interface: accounts, S3 and transfers. Nothing here
//! may use egui, `crate::ui` or `crate::app`.

pub mod accounts;
pub mod local_files;
pub mod s3;
pub mod sync;
pub mod transfer;
pub mod trash;

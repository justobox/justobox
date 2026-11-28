use crate::configuration::S3;
use object_store::aws::{AmazonS3, AmazonS3Builder};
use object_store::list::{PaginatedListOptions, PaginatedListStore};
use std::io;

pub fn connect() -> io::Result<AmazonS3> {
    let settings = S3::load()?;
    AmazonS3Builder::new()
        .with_bucket_name(settings.bucket)
        .with_endpoint(settings.endpoint)
        .with_region(settings.region)
        .with_access_key_id(settings.access_key)
        .with_secret_access_key(settings.secret_key)
        .with_allow_http(settings.local)
        .build()
        .map_err(|_| io::Error::other("Invalid Justobox S3 configuration"))
}

pub fn check() -> io::Result<()> {
    let storage = connect()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let options = PaginatedListOptions {
            max_keys: Some(1),
            ..Default::default()
        };
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            storage.list_paginated(None, options),
        )
        .await
        .map_err(|_| io::Error::other("S3 bucket check timed out"))?
        .map_err(|_| {
            io::Error::other("Cannot list S3 bucket. Check endpoint, bucket and credentials.")
        })?;
        Ok(())
    })
}

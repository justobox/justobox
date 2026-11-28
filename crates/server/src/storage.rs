use object_store::aws::{AmazonS3, AmazonS3Builder};
use object_store::list::{PaginatedListOptions, PaginatedListStore};
use std::env;
use std::io;

pub fn connect() -> io::Result<AmazonS3> {
    let bucket = required("JUSTOBOX_S3_BUCKET")?;
    let endpoint = required("JUSTOBOX_S3_ENDPOINT")?;
    let region = required("JUSTOBOX_S3_REGION")?;
    let access_key = required("JUSTOBOX_S3_ACCESS_KEY")?;
    let secret_key = required("JUSTOBOX_S3_SECRET_KEY")?;
    let local = endpoint == "http://rustfs:9000"
        || endpoint
            .strip_prefix("http://127.0.0.1:")
            .is_some_and(|port| port.parse::<u16>().is_ok());
    if !local && !endpoint.starts_with("https://") {
        return Err(io::Error::other(
            "JUSTOBOX_S3_ENDPOINT must use HTTPS for external storage",
        ));
    }
    AmazonS3Builder::new()
        .with_bucket_name(bucket)
        .with_endpoint(endpoint)
        .with_region(region)
        .with_access_key_id(access_key)
        .with_secret_access_key(secret_key)
        .with_allow_http(local)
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

fn required(name: &str) -> io::Result<String> {
    env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| io::Error::other(format!("Set {name} to configure S3 storage")))
}

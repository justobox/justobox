use object_store::aws::AmazonS3;
use object_store::path::Path;
use object_store::{ObjectStore, PutMode, PutOptions};
use std::time::Duration;

mod rustfs_support;
use rustfs_support::RustFs;

#[test]
#[ignore = "requires Docker Compose and the pinned RustFS image"]
fn scoped_credentials_can_create_read_replace_and_delete_objects() {
    let token = justobox_server::browser_auth::random_token().unwrap();
    let mut fixture = RustFs::new(&format!("justobox-rustfs-{}", &token[..32]));
    fixture.start_and_provision();
    assert!(fixture.check_bucket("attachments").status.success());

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(30), async {
            object_lifecycle(fixture.store("attachments")).await;
            assert_cross_bucket_write_denied(fixture.store("other-bucket")).await;
        })
        .await
        .expect("object lifecycle timed out");
    });
}

async fn object_lifecycle(store: AmazonS3) {
    let key = Path::from("tenant/attachment.bin");
    assert_missing(&store, &key).await;
    create_without_overwriting(&store, &key).await;
    assert_bytes(&store, &key, b"original\x00\xff").await;
    store.put(&key, "replacement".into()).await.unwrap();
    assert_bytes(&store, &key, b"replacement").await;
    store.delete(&key).await.unwrap();
    assert_missing(&store, &key).await;
}

async fn create_without_overwriting(store: &AmazonS3, key: &Path) {
    let create_only = PutOptions::from(PutMode::Create);
    store
        .put_opts(key, (&b"original\x00\xff"[..]).into(), create_only.clone())
        .await
        .unwrap();
    assert!(matches!(
        store.put_opts(key, "duplicate".into(), create_only).await,
        Err(object_store::Error::AlreadyExists { .. })
    ));
}

async fn assert_bytes(store: &AmazonS3, key: &Path, expected: &[u8]) {
    let bytes = store.get(key).await.unwrap().bytes().await.unwrap();
    assert_eq!(bytes.as_ref(), expected);
}

async fn assert_missing(store: &AmazonS3, key: &Path) {
    assert!(matches!(
        store.get(key).await,
        Err(object_store::Error::NotFound { .. })
    ));
}

async fn assert_cross_bucket_write_denied(store: AmazonS3) {
    assert!(matches!(
        store
            .put(&Path::from("forbidden.bin"), "denied".into())
            .await,
        Err(object_store::Error::PermissionDenied { .. })
    ));
}

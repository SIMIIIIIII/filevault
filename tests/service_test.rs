use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use file_vault::{
    app_state::AppState, cli_helpers::RuntimeMode, db::FilevaultDB,
    files_vault_errors::FileVaultError, kafka::producer::KafkaProducer, service,
};
use sha2::{Digest, Sha256};
use sqlx::postgres::PgPoolOptions;
use tokio::{io::AsyncReadExt, sync::Semaphore};

fn state(storage_root: PathBuf, max_upload_bytes: u64) -> AppState {
    let pool = PgPoolOptions::new()
        .connect_lazy("postgres://nobody@127.0.0.1:1/none")
        .unwrap();
    AppState {
        filevault_db: FilevaultDB::from_pool(pool),
        jwt_secret: "test-secret".into(),
        max_upload_bytes,
        bcrypt_cost: 4,
        kafka_producer: KafkaProducer::new("127.0.0.1:1", "test-events").unwrap(),
        cache: None,
        host: "::1".to_string(),
        port: 0,
        log_root: PathBuf::from("log_root"),
        storage_root,
        permits: Arc::new(Semaphore::new(1)),
        runtime_mode: RuntimeMode::Test,
    }
}

fn entries(dir: &Path) -> usize {
    std::fs::read_dir(dir).map_or(0, |entries| entries.count())
}

#[tokio::test]
async fn store_writes_under_user_dir_with_computed_hash() {
    let root = tempfile::tempdir().unwrap();
    let app_state = state(root.path().to_path_buf(), 1024);
    let mut data: &[u8] = b"hello world";

    let stored = service::store(&app_state, 7, &mut data, Some(11))
        .await
        .unwrap();

    assert_eq!(stored.path.parent().unwrap(), root.path().join("7"));
    assert_eq!(stored.size, 11);
    assert_eq!(
        stored.sha256,
        format!("{:x}", Sha256::digest(b"hello world"))
    );
    let mut content = Vec::new();
    tokio::fs::File::open(&stored.path)
        .await
        .unwrap()
        .read_to_end(&mut content)
        .await
        .unwrap();
    assert_eq!(content, b"hello world");
}

#[tokio::test]
async fn store_removes_file_on_size_mismatch_and_limit() {
    let root = tempfile::tempdir().unwrap();
    let app_state = state(root.path().to_path_buf(), 8);

    let mut short: &[u8] = b"abc";
    let error = service::store(&app_state, 1, &mut short, Some(5))
        .await
        .err()
        .unwrap();
    assert_eq!(error, FileVaultError::MissingPayload);

    let mut long: &[u8] = b"0123456789";
    let error = service::store(&app_state, 1, &mut long, None)
        .await
        .err()
        .unwrap();
    assert_eq!(error, FileVaultError::PayloadTooLarge);

    assert_eq!(entries(&root.path().join("1")), 0);
}

#[tokio::test]
async fn upload_rejects_wrong_announced_hash_and_keeps_nothing() {
    let root = tempfile::tempdir().unwrap();
    let app_state = state(root.path().to_path_buf(), 1024);
    let mut data: &[u8] = b"payload";

    let error = service::upload(&app_state, 2, "f.txt", &mut data, None, Some("00"))
        .await
        .err()
        .unwrap();

    assert_eq!(error, FileVaultError::HashMismatch);
    assert_eq!(entries(&root.path().join("2")), 0);
}

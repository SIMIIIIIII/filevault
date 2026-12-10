#[cfg(test)]
mod tests {
    use std::{path::PathBuf, sync::Arc};

    use file_vault::{
        app_state::AppState,
        cli_helpers::RuntimeMode,
        db::{File, FilevaultDB},
        kafka::producer::KafkaProducer,
        redis::redis_cache::{get_file_for_download, matches_request, RedisCache},
    };
    use sqlx::postgres::PgPoolOptions;
    use tokio::sync::Semaphore;

    #[test]
    fn cached_file_must_match_file_and_owner() {
        let mut file = File {
            id: 12,
            name: "test".into(),
            size: 0,
            created_at: chrono::Utc::now(),
            user_id: Some(34),
            file_path: "test".into(),
            sha256: String::new(),
        };
        assert!(matches_request(&file, 12, 34));
        assert!(!matches_request(&file, 13, 34));
        assert!(!matches_request(&file, 12, 35));
        assert!(!matches_request(&file, 12, 34 + (1_i64 << 32)));
        file.user_id = None;
        assert!(!matches_request(&file, 12, 34));
    }

    #[test]
    fn legacy_cached_metadata_ignores_removed_download_count() {
        let legacy = serde_json::json!({
            "id": 12,
            "name": "test",
            "size": 0,
            "created_at": "2026-01-01T00:00:00Z",
            "user_id": 34,
            "file_path": "test",
            "sha256": "",
            "nb_downloads": 7
        });
        let file: File = serde_json::from_value(legacy).unwrap();
        assert!(matches_request(&file, 12, 34));
        assert!(serde_json::to_value(file)
            .unwrap()
            .get("nb_downloads")
            .is_none());
    }

    #[tokio::test]
    #[ignore = "requires an empty isolated FILEVAULT_TEST_DATABASE_URL"]
    async fn downloads_and_file_queries_work_after_removing_count() {
        let database_url = std::env::var("FILEVAULT_TEST_DATABASE_URL").unwrap();
        let pool = PgPoolOptions::new().connect(&database_url).await.unwrap();
        sqlx::raw_sql(include_str!(
            "../migrations/20260905143840_creation_tables_initiales.sql"
        ))
        .execute(&pool)
        .await
        .unwrap();
        let user_id: i32 = sqlx::query_scalar(
            "INSERT INTO users (username, fullname, email, password) VALUES ('u', 'u', 'u', 'x') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let file_id: i32 = sqlx::query_scalar(
            "INSERT INTO files (user_id, name, size, file_path, sha256, nb_downloads) VALUES ($1, 'old', 1, 'path', 'hash', 7) RETURNING id",
        )
        .bind(user_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::raw_sql(include_str!(
            "../migrations/20261210170000_remove_nb_downloads.sql"
        ))
        .execute(&pool)
        .await
        .unwrap();

        let filevault_db = FilevaultDB::from_pool(pool);
        let state = AppState {
            filevault_db: filevault_db.clone(),
            jwt_secret: "test-secret".into(),
            max_upload_bytes: 1024,
            salt: 4,
            kafka_producer: KafkaProducer::new("127.0.0.1:1", "test-events").unwrap(),
            cache: None,
            log_root: PathBuf::new(),
            storage_root: PathBuf::new(),
            runtime_mode: RuntimeMode::Test,
            host: "::1".to_string(),
            port: 8088,
            permits: Arc::new(Semaphore::new(1)),
        };
        assert_eq!(
            filevault_db.get_all_files(user_id, 10, 1).await.unwrap()[0].name,
            "old"
        );
        assert_eq!(
            get_file_for_download(state.clone(), i64::from(user_id), file_id)
                .await
                .unwrap()
                .name,
            "old"
        );
        assert!(
            get_file_for_download(state.clone(), i64::from(user_id + 1), file_id)
                .await
                .is_err()
        );
        let new_file = filevault_db
            .insert_file("new".into(), 1, "hash".into(), "path".into(), user_id)
            .await
            .unwrap();
        assert_eq!(new_file.name, "new");
        filevault_db.delete_file(file_id, user_id).await.unwrap();
        assert!(get_file_for_download(state, i64::from(user_id), file_id)
            .await
            .is_err());
    }

    #[tokio::test]
    #[ignore = "requires isolated FILEVAULT_TEST_DATABASE_URL and FILEVAULT_TEST_REDIS_URL"]
    async fn download_cache_checks_owner_and_database() {
        let redis_url = std::env::var("FILEVAULT_TEST_REDIS_URL").unwrap();
        let database_url = std::env::var("FILEVAULT_TEST_DATABASE_URL").unwrap();
        let pool = PgPoolOptions::new()
            .max_connections(2)
            .connect(&database_url)
            .await
            .unwrap();
        sqlx::raw_sql(include_str!(
            "../migrations/20260905143840_creation_tables_initiales.sql"
        ))
        .execute(&pool)
        .await
        .unwrap();
        sqlx::raw_sql(include_str!(
            "../migrations/20261210170000_remove_nb_downloads.sql"
        ))
        .execute(&pool)
        .await
        .unwrap();
        let user_id: i32 = sqlx::query_scalar(
            "INSERT INTO users (username, fullname, email, password) VALUES ('u', 'u', 'u', 'x') RETURNING id"
        ).fetch_one(&pool).await.unwrap();

        let filevault_db = FilevaultDB::from_pool(pool);
        let file = filevault_db
            .insert_file("database".into(), 1, "hash".into(), "path".into(), user_id)
            .await
            .unwrap();
        let mut cache = RedisCache::new(&redis_url, 60).await.unwrap();
        let state = |cache: &RedisCache| AppState {
            filevault_db: filevault_db.clone(),
            jwt_secret: "test-secret".into(),
            max_upload_bytes: 1024,
            salt: 4,
            kafka_producer: KafkaProducer::new("127.0.0.1:1", "test-events").unwrap(),
            cache: Some(cache.clone()),
            log_root: PathBuf::new(),
            storage_root: PathBuf::new(),
            runtime_mode: RuntimeMode::Test,
            host: "::1".to_string(),
            port: 8088,
            permits: Arc::new(Semaphore::new(1)),
        };

        let mut cached = file.clone();
        cached.user_id = Some(user_id + 1);
        cached.name = "wrong owner".into();
        cache.set(&cached).await.unwrap();
        let first = get_file_for_download(state(&cache), i64::from(user_id), file.id)
            .await
            .unwrap();
        assert_eq!(first.name, "database");

        cached.user_id = Some(user_id);
        cached.name = "cached".into();
        cache.set(&cached).await.unwrap();
        let second = get_file_for_download(state(&cache), i64::from(user_id), file.id)
            .await
            .unwrap();
        assert_eq!(second.name, "cached");

        assert!(
            get_file_for_download(state(&cache), i64::from(user_id) + (1_i64 << 32), file.id)
                .await
                .is_err()
        );
        filevault_db.delete_file(file.id, user_id).await.unwrap();
        assert!(
            get_file_for_download(state(&cache), i64::from(user_id), file.id)
                .await
                .is_err()
        );
    }
}

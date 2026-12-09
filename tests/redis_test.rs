#[cfg(test)]
mod tests {
    use file_vault::{
        db,
        kafka::{handlers::handlers, producer::FileEvent},
        redis::redis_cache::RedisCache,
    };

    #[tokio::test]
    #[ignore = "requires FILEVAULT_TEST_REDIS_URL pointing to an isolated Redis instance"]
    async fn downloaded_event_populates_and_refreshes_cache() {
        let url = std::env::var("FILEVAULT_TEST_REDIS_URL").expect("test Redis URL is required");
        let mut cache = RedisCache::new(&url, 60).await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        let history = dir.path().join("history.log");
        let mut file = db::File {
            id: 12,
            name: "test".into(),
            size: 3,
            created_at: chrono::Utc::now(),
            user_id: Some(34),
            file_path: "test".into(),
            sha256: String::new(),
            nb_downloads: 1,
        };
        cache.invalidate(i64::from(file.id)).await.unwrap();

        for count in [1, 2] {
            file.nb_downloads = count;
            handlers(
                history.clone(),
                FileEvent::Downloaded {
                    user_id: 34,
                    file_id: i64::from(file.id),
                    file_info: Some(file.clone()),
                    downloaded_at: "now".into(),
                },
                Some(&mut cache),
            )
            .await
            .unwrap();
            let cached = cache.get(i64::from(file.id)).await.unwrap().unwrap();
            assert_eq!(cached.nb_downloads, count);
            assert_eq!(cached.user_id, file.user_id);
            assert_eq!(cached.file_path, file.file_path);
        }

        cache.invalidate(i64::from(file.id)).await.unwrap();
        handlers(
            history,
            FileEvent::Downloaded {
                user_id: 34,
                file_id: i64::from(file.id),
                file_info: None,
                downloaded_at: "now".into(),
            },
            Some(&mut cache),
        )
        .await
        .unwrap();
        assert!(cache.get(i64::from(file.id)).await.unwrap().is_none());
    }

    #[tokio::test]
    #[ignore = "requires FILEVAULT_TEST_REDIS_URL pointing to an isolated Redis instance"]
    async fn upload_and_delete_events_update_cache() {
        let url = std::env::var("FILEVAULT_TEST_REDIS_URL").unwrap();
        let mut cache = RedisCache::new(&url, 60).await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        let history = dir.path().join("history.log");
        let file = db::File {
            id: 987,
            name: "test".into(),
            size: 3,
            created_at: chrono::Utc::now(),
            user_id: Some(34),
            file_path: "test".into(),
            sha256: "hash".into(),
            nb_downloads: 0,
        };
        handlers(
            history.clone(),
            FileEvent::Uploaded {
                file_info: file.clone(),
                user_id: 34,
                uploaded_at: "now".into(),
            },
            Some(&mut cache),
        )
        .await
        .unwrap();
        assert_eq!(cache.get(987).await.unwrap().unwrap().name, file.name);
        handlers(
            history,
            FileEvent::Deleted {
                file_id: 987,
                user_id: 34,
                deleted_at: "now".into(),
            },
            Some(&mut cache),
        )
        .await
        .unwrap();
        assert!(cache.get(987).await.unwrap().is_none());
    }
}

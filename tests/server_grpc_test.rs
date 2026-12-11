#[cfg(test)]
mod tests {
    use std::{path::PathBuf, sync::Arc};

    use file_vault::{
        app_state::AppState,
        cli_helpers::RuntimeMode,
        db::{self, FilevaultDB},
        grpc::handlers::{
            cache_matches_request,
            filevault::{file_vault_server::FileVault, HealthyRequest},
            FileVaultService,
        },
        kafka::producer::KafkaProducer,
    };
    use tokio::sync::Semaphore;
    use tonic::Request;

    fn test_state() -> AppState {
        AppState {
            filevault_db: FilevaultDB::from_pool(
                sqlx::postgres::PgPoolOptions::new()
                    .connect_lazy("postgres://localhost/filevault")
                    .unwrap(),
            ),
            jwt_secret: "test-secret".into(),
            max_upload_bytes: 1024,
            bcrypt_cost: 4,
            kafka_producer: KafkaProducer::new("127.0.0.1:1", "test-events").unwrap(),
            cache: None,
            host: "::1".to_string(),
            port: 8088,
            log_root: PathBuf::from("log_root"),
            storage_root: PathBuf::from("server_files"),
            permits: Arc::new(Semaphore::new(64)),
            runtime_mode: RuntimeMode::Test,
        }
    }

    #[test]
    fn cached_file_must_match_requested_file_and_user() {
        let mut file = db::File {
            id: 12,
            name: "test".into(),
            size: 0,
            created_at: chrono::Utc::now(),
            user_id: Some(34),
            file_path: "test".into(),
            sha256: String::new(),
        };

        assert!(cache_matches_request(&file, 12, 34));
        assert!(!cache_matches_request(&file, 13, 34));
        assert!(!cache_matches_request(&file, 12, 35));
        assert!(!cache_matches_request(&file, 12, 34 + (1_i64 << 32)));
        file.user_id = None;
        assert!(!cache_matches_request(&file, 12, 34));
    }

    #[tokio::test]
    async fn health_rpc_returns_server_status() {
        let service = FileVaultService {
            app_state: test_state(),
        };
        let response = service
            .healthy(Request::new(HealthyRequest {}))
            .await
            .unwrap();

        assert_eq!(response.get_ref().status, 2);
        assert_eq!(response.get_ref().message, "Server Healthy");
    }
}

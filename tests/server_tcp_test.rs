#[cfg(test)]
mod tests {
    use std::{
        net::SocketAddr,
        path::PathBuf,
        sync::{Arc, Mutex},
    };

    use file_vault::{
        app_state::AppState, cli_helpers::RuntimeMode, db::FilevaultDB,
        files_vault_errors::FileVaultError, grpc::handlers::filevault::RequestListTcp,
        kafka::producer::KafkaProducer, rate_limiter::RateLimitState,
        tcp::client_manager::manage_client,
    };
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        sync::Semaphore,
    };

    fn test_state() -> AppState {
        AppState {
            filevault_db: FilevaultDB::from_pool(
                sqlx::postgres::PgPoolOptions::new()
                    .connect_lazy("postgres://localhost/filevault")
                    .unwrap(),
            ),
            jwt_secret: "test-secret".into(),
            max_upload_bytes: 1024,
            salt: 4,
            kafka_producer: KafkaProducer::new("127.0.0.1:1", "test-events").unwrap(),
            cache: None,
            host: "::1".to_string(),
            port: 8088,
            log_root: PathBuf::new().join("log_root"),
            storage_root: PathBuf::new().join("server_files"),
            permits: Arc::new(Semaphore::new(64)),
            runtime_mode: RuntimeMode::Test,
        }
    }

    #[tokio::test]
    async fn connection_accepts_multiple_requests() {
        let (mut client, server) = tokio::io::duplex(128);
        let task = tokio::spawn(manage_client(
            server,
            test_state(),
            Arc::new(Mutex::new(RateLimitState::new())),
            SocketAddr::from(([127, 0, 0, 1], 1234)),
        ));
        for _ in 0..2 {
            client
                .write_u8(RequestListTcp::Healthy as u8)
                .await
                .unwrap();
            let mut size = [0; std::mem::size_of::<usize>()];
            client.read_exact(&mut size).await.unwrap();
            let mut response = vec![0; usize::from_be_bytes(size)];
            client.read_exact(&mut response).await.unwrap();
            assert_eq!(response, b"Healthy!!!");
        }
        drop(client);
        assert!(task.await.unwrap().is_ok());
    }

    #[tokio::test]
    async fn rate_limit_applies_to_requests_on_a_persistent_connection() {
        let (mut client, server) = tokio::io::duplex(128);
        let peer_addr = SocketAddr::from(([127, 0, 0, 1], 1234));
        let task = tokio::spawn(manage_client(
            server,
            test_state(),
            Arc::new(Mutex::new(RateLimitState::new())),
            peer_addr,
        ));

        for _ in 0..100 {
            client
                .write_u8(RequestListTcp::Healthy as u8)
                .await
                .unwrap();
            let mut size = [0; std::mem::size_of::<usize>()];
            client.read_exact(&mut size).await.unwrap();
            let mut response = vec![0; usize::from_be_bytes(size)];
            client.read_exact(&mut response).await.unwrap();
            assert_eq!(response, b"Healthy!!!");
        }

        client
            .write_u8(RequestListTcp::Healthy as u8)
            .await
            .unwrap();
        let mut response = Vec::new();
        client.read_to_end(&mut response).await.unwrap();
        assert_eq!(response, b"rate limit exceeded");
        assert!(matches!(
            task.await.unwrap(),
            Err(FileVaultError::TcpSendingError(_))
        ));
    }

    #[tokio::test]
    async fn unauthenticated_file_request_returns_error() {
        let (mut client, server) = tokio::io::duplex(128);
        let task = tokio::spawn(manage_client(
            server,
            test_state(),
            Arc::new(Mutex::new(RateLimitState::new())),
            SocketAddr::from(([127, 0, 0, 1], 1234)),
        ));
        client
            .write_u8(RequestListTcp::Download as u8)
            .await
            .unwrap();
        assert!(matches!(
            task.await.unwrap(),
            Err(FileVaultError::ConnectionError(_))
        ));
    }
}

#[cfg(test)]
mod tests {
    use std::{
        net::SocketAddr,
        path::PathBuf,
        sync::{Arc, Mutex},
    };

    use file_vault::grpc::handlers::filevault::{
        DownloadResponse, HealthyResponse, RequestTypeResponse,
    };
    use file_vault::{
        app_state::AppState, cli_helpers::RuntimeMode, db::FilevaultDB,
        grpc::handlers::filevault::RequestListTcp, kafka::producer::KafkaProducer,
        rate_limiter::RateLimitState, tcp::client_manager::manage_client,
    };
    use prost::Message;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        sync::Semaphore,
    };

    async fn read_frame<R: AsyncReadExt + Unpin>(client: &mut R) -> Vec<u8> {
        let mut size = [0; std::mem::size_of::<usize>()];
        client.read_exact(&mut size).await.unwrap();
        let mut frame = vec![0; usize::from_be_bytes(size)];
        client.read_exact(&mut frame).await.unwrap();
        frame
    }

    async fn assert_healthy<R: AsyncReadExt + Unpin>(client: &mut R) {
        let ack = RequestTypeResponse::decode(read_frame(client).await.as_slice()).unwrap();
        assert_eq!(ack.status, 2);
        let health = HealthyResponse::decode(read_frame(client).await.as_slice()).unwrap();
        assert_eq!(health.status, 2);
        assert_eq!(health.message, "Server Healthy!!");
    }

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
            assert_healthy(&mut client).await;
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
            assert_healthy(&mut client).await;
        }

        client
            .write_u8(RequestListTcp::Healthy as u8)
            .await
            .unwrap();
        let rejection =
            RequestTypeResponse::decode(read_frame(&mut client).await.as_slice()).unwrap();
        assert_eq!(rejection.status, 3);
        assert_eq!(rejection.message, "rate limit exceeded");
        assert!(task.await.unwrap().is_ok());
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
        let ack = RequestTypeResponse::decode(read_frame(&mut client).await.as_slice()).unwrap();
        assert_eq!(ack.status, 2);
        let response = DownloadResponse::decode(read_frame(&mut client).await.as_slice()).unwrap();
        assert_eq!(response.status, 3);
        assert!(task.await.unwrap().is_ok());
    }
}

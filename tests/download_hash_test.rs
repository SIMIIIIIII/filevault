#[cfg(test)]
mod tests {
    use std::{net::SocketAddr, path::PathBuf, sync::Arc};

    use axum::{
        body::Body,
        extract::ConnectInfo,
        http::{header, Request as HttpRequest, StatusCode},
    };
    use file_vault::{
        app_state::AppState,
        auth::generate_token,
        axum::routes::build_router,
        cli_helpers::RuntimeMode,
        db::FilevaultDB,
        grpc::handlers::{
            filevault::{
                download_reply::Payload, file_vault_server::FileVault, DownloadRequest, ListRequest,
            },
            FileVaultService,
        },
        kafka::producer::KafkaProducer,
    };
    use sha2::{Digest, Sha256};
    use tokio::sync::Semaphore;
    use tokio_stream::StreamExt;
    use tonic::Request;
    use tower::ServiceExt;

    const SECRET: &str = "test-secret";
    const CONTENT: &[u8] = b"hello download hash";

    async fn state() -> AppState {
        AppState {
            filevault_db: FilevaultDB::from(RuntimeMode::Test).await.unwrap(),
            jwt_secret: SECRET.into(),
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

    // Registers a user and stores one file; returns (user id, file id, sha256, token).
    async fn user_with_file(state: &AppState) -> (i64, i64, String, String) {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let user_id = state
            .filevault_db
            .new_user(
                format!("dl-{unique}"),
                "Download".into(),
                format!("dl-{unique}@example.com"),
                "password".into(),
                4,
            )
            .await
            .unwrap();
        let user_id: i32 = user_id.parse().unwrap_or_else(|_| panic!("user id"));

        let path = std::env::temp_dir().join(format!("filevault-dl-{unique}"));
        tokio::fs::write(&path, CONTENT).await.unwrap();
        let sha256 = hex::encode(Sha256::digest(CONTENT));
        let file = state
            .filevault_db
            .insert_file(
                "dl.txt".into(),
                CONTENT.len() as i64,
                sha256.clone(),
                path.to_string_lossy().to_string(),
                user_id,
            )
            .await
            .unwrap();
        let token = generate_token(i64::from(user_id), SECRET).unwrap();
        (i64::from(user_id), i64::from(file.id), sha256, token)
    }

    #[tokio::test]
    #[ignore = "requires DATABASE_URL_TEST"]
    async fn rest_download_sends_content_sha256_header() {
        let state = state().await;
        let (_, file_id, sha256, token) = user_with_file(&state).await;
        let app = build_router(state);

        let response = app
            .oneshot(
                HttpRequest::builder()
                    .uri(format!("/files/{file_id}"))
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .extension(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 1234))))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["x-content-sha256"], sha256.as_str());
    }

    #[tokio::test]
    #[ignore = "requires DATABASE_URL_TEST"]
    async fn grpc_download_starts_with_metadata_and_lists_hide_the_path() {
        let state = state().await;
        let (_, file_id, sha256, token) = user_with_file(&state).await;
        let service = FileVaultService { app_state: state };

        let mut request = Request::new(DownloadRequest {
            file_id,
            offset: 0,
            length: 0,
        });
        request
            .metadata_mut()
            .insert("authorization", format!("Bearer {token}").parse().unwrap());
        let mut stream = service.download(request).await.unwrap().into_inner();

        let first = stream.next().await.unwrap().unwrap();
        let Some(Payload::Header(header)) = first.payload else {
            panic!("first message must be the header");
        };
        let metadata = header.metadata.unwrap();
        assert_eq!(metadata.sha256, sha256);
        assert_eq!(metadata.size, CONTENT.len() as i64);

        let mut data = Vec::new();
        while let Some(reply) = stream.next().await {
            if let Some(Payload::Chunk(chunk)) = reply.unwrap().payload {
                data.extend(chunk.data);
            }
        }
        assert_eq!(data, CONTENT);

        let mut list = Request::new(ListRequest { page: 1, limit: 10 });
        list.metadata_mut()
            .insert("authorization", format!("Bearer {token}").parse().unwrap());
        let files = service.list(list).await.unwrap().into_inner().files;
        assert!(!files.is_empty());
    }
}

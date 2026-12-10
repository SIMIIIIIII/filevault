#[cfg(test)]
mod tests {
    use std::{net::SocketAddr, path::PathBuf, sync::Arc};

    use axum::{
        body::Body,
        extract::ConnectInfo,
        http::{Request, StatusCode},
        response::IntoResponse,
        Json,
    };
    use file_vault::{
        app_state::AppState,
        axum::routes::build_router,
        cli_helpers::RuntimeMode,
        db::FilevaultDB,
        grpc::handlers::filevault::File,
        grpc::handlers::filevault::{
            ListRequest, ListResponse, LoginRequest, LoginResponse, RegisterRequest,
            RegisterResponse,
        },
        kafka::producer::KafkaProducer,
    };
    use serde_json::json;
    use tokio::sync::Semaphore;
    use tower::ServiceExt;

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

    fn request_with_peer(uri: &str) -> Request<Body> {
        Request::builder()
            .uri(uri)
            .extension(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 1234))))
            .body(Body::empty())
            .unwrap()
    }

    #[tokio::test]
    async fn health_route_returns_server_status() {
        let response = build_router(test_state())
            .oneshot(request_with_peer("/health"))
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
            json!({"status": 2, "message": "Server healthy"})
        );
    }

    #[tokio::test]
    async fn protected_route_rejects_missing_bearer_token() {
        let request = Request::builder()
            .method("GET")
            .uri("/list")
            .extension(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 1234))))
            .body(Body::empty())
            .unwrap();
        let response = build_router(test_state()).oneshot(request).await.unwrap();

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[test]
    fn json_requests_deserialize() {
        let list: ListRequest = serde_json::from_value(json!({"page": 2, "limit": 10})).unwrap();
        assert_eq!((list.page, list.limit), (2, 10));

        let login: LoginRequest =
            serde_json::from_value(json!({"email": "a@example.com", "password": "pw"})).unwrap();
        assert_eq!(login.email, "a@example.com");

        let register: RegisterRequest = serde_json::from_value(json!({
            "fullname": "Example User", "username": "example",
            "email": "a@example.com", "password": "pw"
        }))
        .unwrap();
        assert_eq!(register.username, "example");
    }

    #[tokio::test]
    async fn json_responses_have_expected_shape() {
        let response = (
            StatusCode::CREATED,
            Json(LoginResponse {
                token: "token".into(),
                ..Default::default()
            }),
        )
            .into_response();
        assert_eq!(response.status(), StatusCode::CREATED);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
            json!({"token": "token", "status": 0, "message": ""})
        );

        let response = (
            StatusCode::CREATED,
            Json(RegisterResponse {
                token: "token".into(),
                status: 2,
                message: "User registered successfully".into(),
            }),
        )
            .into_response();
        assert_eq!(response.status(), StatusCode::CREATED);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
            json!({"token": "token", "status": 2, "message": "User registered successfully"})
        );

        let list = ListResponse {
            files: vec![File {
                id: 1,
                name: "test.txt".into(),
                ..Default::default()
            }],
            total: 1,
            ..Default::default()
        };
        let body = serde_json::to_value(list).unwrap();
        assert_eq!(body["total"], 1);
        assert_eq!(body["files"][0]["name"], "test.txt");
    }
}

#[cfg(test)]
mod tests {
    use std::{
        net::SocketAddr,
        path::PathBuf,
        sync::{Arc, Mutex},
    };

    use axum::{
        body::Body,
        extract::ConnectInfo,
        http::{header, Request as HttpRequest, StatusCode},
    };
    use file_vault::{
        app_state::AppState,
        axum::routes::build_router,
        cli_helpers::RuntimeMode,
        db::FilevaultDB,
        grpc::handlers::{
            filevault::{
                file_vault_server::FileVault, LoginRequest, LoginResponse, RegisterRequest,
                RegisterResponse, RequestListTcp, RequestTypeResponse,
            },
            FileVaultService,
        },
        kafka::producer::KafkaProducer,
        rate_limiter::RateLimitState,
        tcp::client_manager::manage_client,
    };
    use prost::Message;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        sync::Semaphore,
    };
    use tonic::Request;
    use tower::ServiceExt;

    const PASSWORD: &str = "correct horse battery staple";

    async fn test_state() -> AppState {
        AppState {
            filevault_db: FilevaultDB::from(RuntimeMode::Test).await.unwrap(),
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

    fn register_request(transport: &str) -> RegisterRequest {
        let unique = format!(
            "{transport}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        RegisterRequest {
            username: unique.clone(),
            fullname: "Round Trip".into(),
            email: format!("{unique}@example.com"),
            password: PASSWORD.into(),
        }
    }

    fn login_request(register: &RegisterRequest, password: &str) -> LoginRequest {
        LoginRequest {
            email: register.email.clone(),
            password: password.into(),
        }
    }

    async fn read_frame<R: AsyncReadExt + Unpin>(client: &mut R) -> Vec<u8> {
        let mut size = [0; std::mem::size_of::<usize>()];
        client.read_exact(&mut size).await.unwrap();
        let mut frame = vec![0; usize::from_be_bytes(size)];
        client.read_exact(&mut frame).await.unwrap();
        frame
    }

    async fn tcp_exchange<M: Message, R: Message + Default>(
        client: &mut tokio::io::DuplexStream,
        request_type: RequestListTcp,
        payload: &M,
    ) -> R {
        client.write_u8(request_type as u8).await.unwrap();
        let bytes = payload.encode_to_vec();
        client.write_u32(bytes.len() as u32).await.unwrap();
        client.write_all(&bytes).await.unwrap();
        let ack = RequestTypeResponse::decode(read_frame(client).await.as_slice()).unwrap();
        assert_eq!(ack.status, 2);
        R::decode(read_frame(client).await.as_slice()).unwrap()
    }

    #[tokio::test]
    #[ignore = "requires DATABASE_URL_TEST"]
    async fn grpc_register_then_login() {
        let service = FileVaultService {
            app_state: test_state().await,
        };
        let register = register_request("grpc");

        let registered = service
            .register(Request::new(register.clone()))
            .await
            .unwrap()
            .into_inner();
        assert_eq!(registered.status, 2);

        let logged = service
            .login(Request::new(login_request(&register, PASSWORD)))
            .await
            .unwrap()
            .into_inner();
        assert_eq!(logged.status, 2);
        assert!(!logged.token.is_empty());

        assert!(service
            .login(Request::new(login_request(&register, "wrong password")))
            .await
            .is_err());
    }

    #[tokio::test]
    #[ignore = "requires DATABASE_URL_TEST"]
    async fn rest_register_then_login() {
        let app = build_router(test_state().await);
        let register = register_request("rest");

        let post = |uri: &str, body: serde_json::Value| {
            HttpRequest::builder()
                .method("POST")
                .uri(uri)
                .header(header::CONTENT_TYPE, "application/json")
                .extension(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 1234))))
                .body(Body::from(body.to_string()))
                .unwrap()
        };

        let response = app
            .clone()
            .oneshot(post(
                "/auth/register",
                serde_json::json!({
                    "username": register.username,
                    "fullname": register.fullname,
                    "email": register.email,
                    "password": register.password,
                }),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);

        let response = app
            .clone()
            .oneshot(post(
                "/auth/login",
                serde_json::json!({"email": register.email, "password": PASSWORD}),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let logged: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(logged["status"], 2);

        let response = app
            .oneshot(post(
                "/auth/login",
                serde_json::json!({"email": register.email, "password": "wrong password"}),
            ))
            .await
            .unwrap();
        assert_ne!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    #[ignore = "requires DATABASE_URL_TEST"]
    async fn tcp_register_then_login() {
        let (mut client, server) = tokio::io::duplex(4096);
        let task = tokio::spawn(manage_client(
            server,
            test_state().await,
            Arc::new(Mutex::new(RateLimitState::new())),
            SocketAddr::from(([127, 0, 0, 1], 1234)),
        ));
        let register = register_request("tcp");

        let registered: RegisterResponse =
            tcp_exchange(&mut client, RequestListTcp::Register, &register).await;
        assert_eq!(registered.status, 2);

        let logged: LoginResponse = tcp_exchange(
            &mut client,
            RequestListTcp::Login,
            &login_request(&register, PASSWORD),
        )
        .await;
        assert_eq!(logged.status, 2);
        assert!(!logged.token.is_empty());

        drop(client);
        let _ = task.await;
    }
}

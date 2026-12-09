#[cfg(test)]
mod tests {
    use axum::{http::StatusCode, response::IntoResponse, Json};
    use file_vault::{
        grpc::handlers::filevault::File,
        grpc::handlers::filevault::{
            ListRequest, ListResponse, LoginRequest, LoginResponse, RegisterRequest,
            RegisterResponse,
        },
    };
    use serde_json::json;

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

use crate::files_vault_errors::FileVaultError;
use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
impl IntoResponse for FileVaultError {
    fn into_response(self) -> Response {
        let (status, message) = match &self {
            FileVaultError::HashMismatch => (StatusCode::UNPROCESSABLE_ENTITY, self.to_string()),
            FileVaultError::MissingPayload | FileVaultError::PacketCorrupted => {
                (StatusCode::BAD_REQUEST, self.to_string())
            }
            FileVaultError::PayloadTooLarge => (StatusCode::PAYLOAD_TOO_LARGE, self.to_string()),
            FileVaultError::FileOpeningError(_) => (StatusCode::NOT_FOUND, self.to_string()),
            FileVaultError::ConnectionError(_) | FileVaultError::TcpSendingError(_) => {
                (StatusCode::UNAUTHORIZED, self.to_string())
            }
            _ => (StatusCode::INTERNAL_SERVER_ERROR, self.to_string()),
        };
        (status, Json(json!({ "error": message }))).into_response()
    }
}

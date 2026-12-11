use axum::{
    body::Body,
    extract::{Multipart, Path as Path_axum, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Extension, Json,
};
use std::io::SeekFrom;
use tokio::{
    fs::File as File_tokio,
    io::{AsyncReadExt, AsyncSeekExt},
};
use tokio_stream::StreamExt;
use tokio_util::io::{ReaderStream, StreamReader};

use crate::{
    app_state::AppState,
    auth::Claims,
    files_vault_errors::FileVaultError,
    grpc::handlers::filevault::{
        DeleteResponse, HealthyResponse, ListRequest, ListResponse, LogWithTokenRequest,
        LoginRequest, LoginResponse, RegisterRequest, RegisterResponse, UploadResponse,
    },
    service::{self, Registration},
};

pub async fn healthy() -> Json<HealthyResponse> {
    Json(HealthyResponse {
        status: 2,
        message: "Server healthy".to_string(),
    })
}

pub async fn lists(
    State(app_state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Json(payload): Json<ListRequest>,
) -> Result<Json<ListResponse>, FileVaultError> {
    let files = service::list(
        &app_state,
        claims.sub,
        payload.limit as i64,
        payload.page as i64,
    )
    .await?;
    let total = i32::try_from(files.len())
        .map_err(|_| FileVaultError::DatabaseError("To many files".to_string()))?;

    Ok(Json(ListResponse {
        files,
        total,
        status: 2,
        message: "succes".to_string(),
    }))
}

pub async fn upload(
    State(app_state): State<AppState>,
    Extension(claims): Extension<Claims>,
    mut multipart: Multipart,
) -> Result<(StatusCode, Json<UploadResponse>), FileVaultError> {
    let field = multipart
        .next_field()
        .await
        .map_err(|e| FileVaultError::TcpSendingError(e.to_string()))?
        .ok_or(FileVaultError::MissingPayload)?;
    let name = field
        .file_name()
        .ok_or(FileVaultError::MissingPayload)?
        .to_string();

    let mut reader = StreamReader::new(Box::pin(
        field.map(|chunk| chunk.map_err(std::io::Error::other)),
    ));
    let new_file = service::upload(&app_state, claims.sub, &name, &mut reader, None, None).await?;

    Ok((
        StatusCode::CREATED,
        Json(UploadResponse {
            id: i64::from(new_file.id),
            sha256: new_file.sha256,
            status: 2,
            message: "File uploaded!!!".to_string(),
            name: new_file.name,
        }),
    ))
}

pub async fn register(
    State(app_state): State<AppState>,
    Json(payload): Json<RegisterRequest>,
) -> Result<(StatusCode, Json<RegisterResponse>), FileVaultError> {
    let (_, token) = service::register(
        &app_state,
        Registration {
            username: payload.username,
            fullname: payload.fullname,
            email: payload.email,
            password: payload.password,
        },
    )
    .await?;

    Ok((
        StatusCode::CREATED,
        Json(RegisterResponse {
            token,
            status: 2,
            message: "User registered successfully".to_string(),
        }),
    ))
}

pub async fn log_with_token(
    State(app_state): State<AppState>,
    Json(payload): Json<LogWithTokenRequest>,
) -> Result<Json<LoginResponse>, FileVaultError> {
    service::login_with_token(&app_state, &payload.token)?;

    Ok(Json(LoginResponse {
        token: payload.token,
        message: "user Logged in".to_string(),
        status: 2,
    }))
}

pub async fn login(
    State(app_state): State<AppState>,
    Json(payload): Json<LoginRequest>,
) -> Result<Json<LoginResponse>, FileVaultError> {
    let (_, token) = service::login(&app_state, payload.email, payload.password).await?;
    Ok(Json(LoginResponse {
        token,
        message: "user Logged in".to_string(),
        status: 2,
    }))
}

pub async fn download(
    State(app_state): State<AppState>,
    Path_axum(id): Path_axum<i32>,
    headers: HeaderMap,
    Extension(claims): Extension<Claims>,
) -> Result<Response, FileVaultError> {
    let (meta, file) = service::download(&app_state, claims.sub, i64::from(id)).await?;

    let mut response = download_response(file, meta.size as u64, &headers).await?;
    if let Ok(sha256) = header::HeaderValue::from_str(&meta.sha256) {
        response.headers_mut().insert("x-content-sha256", sha256);
    }
    Ok(response)
}

pub async fn download_response(
    mut file: File_tokio,
    total_size: u64,
    headers: &HeaderMap,
) -> Result<Response, FileVaultError> {
    if let Some(range) = headers.get(header::RANGE) {
        let Some((start, end)) = range
            .to_str()
            .ok()
            .and_then(|range| parser_range(range, total_size))
        else {
            return Ok((
                StatusCode::RANGE_NOT_SATISFIABLE,
                [
                    (header::CONTENT_RANGE, format!("bytes */{total_size}")),
                    (header::ACCEPT_RANGES, "bytes".to_string()),
                ],
            )
                .into_response());
        };
        let length = end - start + 1;

        file.seek(SeekFrom::Start(start))
            .await
            .map_err(|e| FileVaultError::FileOpeningError(e.to_string()))?;

        let stream = ReaderStream::new(file.take(length));
        let body = Body::from_stream(stream);

        return Ok((
            StatusCode::PARTIAL_CONTENT,
            [
                (
                    header::CONTENT_RANGE,
                    format!("bytes {start}-{end}/{total_size}"),
                ),
                (header::ACCEPT_RANGES, "bytes".to_string()),
                (header::CONTENT_LENGTH, length.to_string()),
            ],
            body,
        )
            .into_response());
    }

    let stream = ReaderStream::new(file);
    let body = Body::from_stream(stream);
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_string()),
            (header::ACCEPT_RANGES, "bytes".to_string()),
            (header::CONTENT_LENGTH, total_size.to_string()),
        ],
        body,
    )
        .into_response())
}

pub async fn delete(
    State(app_state): State<AppState>,
    Path_axum(id): Path_axum<i32>,
    Extension(claims): Extension<Claims>,
) -> Result<Json<DeleteResponse>, FileVaultError> {
    service::delete(&app_state, claims.sub, i64::from(id)).await?;
    Ok(Json(DeleteResponse {
        status: 2,
        message: "File deleted".to_string(),
        id: i64::from(id),
    }))
}

pub fn parser_range(range: &str, total_size: u64) -> Option<(u64, u64)> {
    if total_size == 0 {
        return None;
    }

    let (start, end) = range.strip_prefix("bytes=")?.split_once('-')?;
    let parse_number = |value: &str| {
        if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        value.parse::<u64>().ok()
    };

    if start.is_empty() {
        let suffix_length = parse_number(end)?;
        return (suffix_length > 0)
            .then(|| (total_size.saturating_sub(suffix_length), total_size - 1));
    }

    let start = parse_number(start)?;
    let end = if end.is_empty() {
        total_size - 1
    } else {
        parse_number(end)?
    };
    if start >= total_size || start > end {
        return None;
    }
    Some((start, end.min(total_size - 1)))
}

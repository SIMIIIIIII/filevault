use axum::{
    body::{Body, Bytes},
    extract::{multipart::Field, Multipart, Path as Path_axum, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Extension, Json,
};
use sha2::{Digest, Sha256};
use sqlx::types::uuid;
use std::{
    io::SeekFrom,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use tokio::{
    fs::{self, File as File_tokio},
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
};

use tokio_util::io::ReaderStream;

use crate::{
    app_state::AppState,
    auth::{generate_token, verify_token, Claims},
    files_vault_errors::FileVaultError,
    grpc::handlers::filevault::{
        File, HealthyResponse, ListRequest, ListResponse, LogWithTokenRequest, LoginRequest,
        LoginResponse, RegisterRequest, RegisterResponse, UploadResponse,
    },
    kafka::{producer::FileEvent, runtime::publish},
    redis::redis_cache::get_file_for_download,
};

async fn reveive_chunk(
    field: &mut Field<'_>,
    file_path: PathBuf,
) -> Result<Option<Bytes>, FileVaultError> {
    let get_chunk = field.chunk().await;

    if let Err(e) = get_chunk {
        let _ = fs::remove_dir(file_path.to_string_lossy().to_string()).await;
        return Err(FileVaultError::DatabaseError(e.to_string()));
    }
    Ok(get_chunk.unwrap())
}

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
    let get_files = app_state
        .filevault_db
        .get_all_files(claims.sub as i32, payload.limit as i64, payload.page as i64)
        .await
        .map_err(|e| FileVaultError::DatabaseError(e.to_string()))?;

    let total = i32::try_from(get_files.len())
        .map_err(|_| FileVaultError::DatabaseError("To many files".to_string()))?;
    let files: Vec<File> = get_files
        .into_iter()
        .map(|file| File {
            id: i64::from(file.id),
            user_id: i64::from(file.user_id.unwrap_or_default()),
            name: file.name,
            size: file.size,
            sha256: file.sha256,
            file_path: file.file_path,
            created_at: file.created_at.timestamp(),
            nb_downloads: file.nb_downloads,
        })
        .collect();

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
    let user_id = claims.sub;
    if let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|e| FileVaultError::TcpSendingError(e.to_string()))?
    {
        let original_name = field
            .file_name()
            .ok_or(FileVaultError::MissingPayload)?
            .to_string();

        let safe_name = Path::new(&original_name)
            .file_name()
            .ok_or(FileVaultError::IncorrectDataType)?
            .to_string_lossy()
            .into_owned();

        let dir = Path::new(&app_state.storage_root).join(user_id.to_string());

        let _ = fs::create_dir_all(&dir)
            .await
            .map_err(|e| FileVaultError::FileWritingError(e.to_string()));

        let file_path = dir.join(uuid::Uuid::new_v4().to_string());

        let mut file_disc = fs::File::create(&file_path)
            .await
            .map_err(|e| FileVaultError::FileOpeningError(e.to_string()))?;

        let mut hasher = Sha256::new();
        let mut total_size: u64 = 0;

        let mut get_chunk = reveive_chunk(&mut field, file_path.clone()).await?;

        while let Some(chunk) = get_chunk.clone() {
            total_size += chunk.len() as u64;
            if total_size > app_state.max_upload_bytes {
                let _ = fs::remove_file(&file_path).await;
                return Err(FileVaultError::FileWritingError(
                    "quota dépassé".to_string(),
                ));
            }
            hasher.update(&chunk);

            file_disc
                .write_all(&chunk)
                .await
                .map_err(|e| FileVaultError::FileWritingError(e.to_string()))?;

            get_chunk = reveive_chunk(&mut field, file_path.clone()).await?;
        }

        let sha256 = format!("{:x}", hasher.finalize());

        let get_new_file = app_state
            .filevault_db
            .insert_file(
                safe_name,
                file_disc.metadata().await.unwrap().size() as i64,
                sha256,
                file_path.to_string_lossy().to_string(),
                user_id as i32,
            )
            .await;

        if let Err(e) = get_new_file {
            let _ = fs::remove_dir(file_path.to_string_lossy().to_string()).await;
            return Err(FileVaultError::DatabaseError(e.to_string()));
        }

        let new_file = get_new_file.unwrap();

        publish(
            app_state,
            FileEvent::Uploaded {
                file_info: new_file.clone(),
                user_id,
                uploaded_at: chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            },
            user_id as i32,
        );

        let res = UploadResponse {
            id: new_file.id as i64,
            sha256: new_file.sha256,
            status: 2,
            message: "File uploaded!!!".to_string(),
            name: new_file.name,
        };

        Ok((StatusCode::CREATED, Json(res)))
    } else {
        Err(FileVaultError::MissingPayload)
    }
}

pub async fn register(
    State(app_state): State<AppState>,
    Json(payload): Json<RegisterRequest>,
) -> Result<(StatusCode, Json<RegisterResponse>), FileVaultError> {
    let user = app_state
        .filevault_db
        .new_user(
            payload.username,
            payload.fullname,
            payload.email,
            payload.password,
            app_state.salt,
        )
        .await?;

    let user_id: i64 = user.parse().unwrap();
    let token = generate_token(user_id, &app_state.jwt_secret)?;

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
    let claim = verify_token(&payload.token, &app_state.jwt_secret)?;

    let event = FileEvent::Logged {
        user_id: claim.sub,
        logged_in_at: chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string(),
    };
    publish(app_state.clone(), event, claim.sub as i32);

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
    let user = app_state
        .filevault_db
        .check_user(payload.email, payload.password)
        .await?;

    let token = generate_token(user.id as i64, &app_state.jwt_secret)?;
    publish(
        app_state,
        FileEvent::Logged {
            user_id: i64::from(user.id),
            logged_in_at: chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        },
        user.id,
    );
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
    let user_id = claims.sub;

    let meta = get_file_for_download(app_state.clone(), user_id, id)
        .await
        .map_err(|e| FileVaultError::FileOpeningError(e.to_string()))?;

    let file = File_tokio::open(&meta.file_path)
        .await
        .map_err(|e| FileVaultError::FileOpeningError(e.to_string()))?;

    let total_size = meta.size as u64;
    let response = download_response(file, total_size, &headers).await?;

    if response.status().is_success() {
        publish(
            app_state,
            FileEvent::Downloaded {
                user_id,
                file_id: i64::from(id),
                file_info: Some(meta),
                downloaded_at: chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            },
            user_id as i32,
        );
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
) -> Result<StatusCode, FileVaultError> {
    let user_id = claims.sub;

    let file_path = app_state
        .filevault_db
        .delete_file(id, user_id as i32)
        .await
        .map_err(|e| FileVaultError::ConnectionError(format!("Not find ? {e}")))?;

    publish(
        app_state,
        FileEvent::Deleted {
            user_id,
            file_id: i64::from(id),
            deleted_at: chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        },
        user_id as i32,
    );
    if let Err(error) = fs::remove_file(file_path).await {
        tracing::warn!(%error, id, "Failed to remove deleted file");
    }

    Ok(StatusCode::OK)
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

use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::{
    fs,
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    time::timeout,
};

use crate::{
    app_state::AppState,
    auth::{generate_token, verify_token},
    db,
    files_vault_errors::FileVaultError,
    grpc::handlers::filevault,
    kafka::{producer::FileEvent, runtime::publish},
    redis::redis_cache::get_file_for_download,
};

const READ_TIMEOUT: Duration = Duration::from_secs(30);

fn now() -> String {
    chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

fn db_id(id: i64) -> Result<i32, FileVaultError> {
    i32::try_from(id).map_err(|_| FileVaultError::IncorrectDataType)
}

fn publish_login(app_state: &AppState, user_id: i64) -> Result<(), FileVaultError> {
    publish(
        app_state.clone(),
        FileEvent::Logged {
            user_id,
            logged_in_at: now(),
        },
        db_id(user_id)?,
    );
    Ok(())
}

pub struct Registration {
    pub username: String,
    pub fullname: String,
    pub email: String,
    pub password: String,
}

/// Creates the account (the only place where the password is hashed) and returns its token.
pub async fn register(
    app_state: &AppState,
    registration: Registration,
) -> Result<(i64, String), FileVaultError> {
    let user_id: i64 = app_state
        .filevault_db
        .new_user(
            registration.username,
            registration.fullname,
            registration.email,
            registration.password,
            app_state.bcrypt_cost,
        )
        .await?
        .parse()
        .map_err(|_| FileVaultError::DatabaseError("invalid user id".into()))?;
    let token = generate_token(user_id, &app_state.jwt_secret)?;
    Ok((user_id, token))
}

pub async fn login(
    app_state: &AppState,
    email: String,
    password: String,
) -> Result<(i64, String), FileVaultError> {
    let user = app_state.filevault_db.check_user(email, password).await?;
    let user_id = i64::from(user.id);
    let token = generate_token(user_id, &app_state.jwt_secret)?;
    publish_login(app_state, user_id)?;
    Ok((user_id, token))
}

pub fn login_with_token(app_state: &AppState, token: &str) -> Result<i64, FileVaultError> {
    let user_id = verify_token(token, &app_state.jwt_secret)?.sub;
    publish_login(app_state, user_id)?;
    Ok(user_id)
}

pub async fn list(
    app_state: &AppState,
    user_id: i64,
    limit: i64,
    page: i64,
) -> Result<Vec<filevault::File>, FileVaultError> {
    let files = app_state
        .filevault_db
        .get_all_files(db_id(user_id)?, limit, page)
        .await
        .map_err(|e| FileVaultError::DatabaseError(e.to_string()))?;

    Ok(files
        .into_iter()
        .map(|file| filevault::File {
            id: i64::from(file.id),
            user_id: i64::from(file.user_id.unwrap_or_default()),
            name: file.name,
            size: file.size,
            sha256: file.sha256,
            created_at: file.created_at.timestamp(),
        })
        .collect())
}

pub fn safe_name(name: &str) -> Result<String, FileVaultError> {
    Path::new(name)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or(FileVaultError::IncorrectDataType)
}

/// A file fully written under `<storage_root>/<user_id>/<uuid>` but not yet recorded in the database.
pub struct StoredFile {
    pub path: PathBuf,
    pub size: u64,
    pub sha256: String,
}

impl StoredFile {
    pub async fn discard(self) {
        let _ = fs::remove_file(&self.path).await;
    }

    /// Records the file; on failure the data is removed since it could not be found again.
    pub async fn commit(
        self,
        app_state: &AppState,
        user_id: i64,
        name: &str,
    ) -> Result<db::File, FileVaultError> {
        let result = async {
            let name = safe_name(name)?;
            app_state
                .filevault_db
                .insert_file(
                    name,
                    self.size as i64,
                    self.sha256.clone(),
                    self.path.to_string_lossy().into_owned(),
                    db_id(user_id)?,
                )
                .await
                .map_err(|e| FileVaultError::DatabaseError(e.to_string()))
        }
        .await;
        if result.is_err() {
            let _ = fs::remove_file(&self.path).await;
        }
        result
    }
}

/// Streams `reader` to disk while hashing it. The file is removed on any error.
/// `expected_size`, when given, must match exactly what was read.
pub async fn store<R>(
    app_state: &AppState,
    user_id: i64,
    reader: &mut R,
    expected_size: Option<u64>,
) -> Result<StoredFile, FileVaultError>
where
    R: AsyncRead + Unpin,
{
    let dir = app_state.storage_root.join(user_id.to_string());
    fs::create_dir_all(&dir)
        .await
        .map_err(|e| FileVaultError::FileWritingError(e.to_string()))?;
    let path = dir.join(uuid::Uuid::new_v4().to_string());

    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .await
        .map_err(|e| FileVaultError::FileOpeningError(e.to_string()))?;

    match write_stream(app_state, reader, &mut file, expected_size).await {
        Ok((size, sha256)) => Ok(StoredFile { path, size, sha256 }),
        Err(error) => {
            drop(file);
            let _ = fs::remove_file(&path).await;
            Err(error)
        }
    }
}

async fn write_stream<R>(
    app_state: &AppState,
    reader: &mut R,
    file: &mut fs::File,
    expected_size: Option<u64>,
) -> Result<(u64, String), FileVaultError>
where
    R: AsyncRead + Unpin,
{
    let mut buffer = [0u8; 16 * 1024];
    let mut hasher = Sha256::new();
    let mut total: u64 = 0;

    loop {
        let read = timeout(READ_TIMEOUT, reader.read(&mut buffer))
            .await
            .map_err(|_| FileVaultError::Timeout(READ_TIMEOUT.as_secs().to_string()))?
            .map_err(|_| FileVaultError::MissingPayload)?;
        if read == 0 {
            break;
        }
        total += read as u64;
        if total > app_state.max_upload_bytes {
            return Err(FileVaultError::PayloadTooLarge);
        }
        hasher.update(&buffer[..read]);
        file.write_all(&buffer[..read])
            .await
            .map_err(|e| FileVaultError::FileWritingError(e.to_string()))?;
    }

    if expected_size.is_some_and(|size| size != total) {
        return Err(FileVaultError::MissingPayload);
    }
    file.flush()
        .await
        .map_err(|e| FileVaultError::FileWritingError(e.to_string()))?;

    Ok((total, format!("{:x}", hasher.finalize())))
}

/// Complete upload: store, optionally verify the hash announced by the client, then record.
pub async fn upload<R>(
    app_state: &AppState,
    user_id: i64,
    name: &str,
    reader: &mut R,
    expected_size: Option<u64>,
    expected_sha256: Option<&str>,
) -> Result<db::File, FileVaultError>
where
    R: AsyncRead + Unpin,
{
    safe_name(name)?;
    let stored = store(app_state, user_id, reader, expected_size).await?;
    if expected_sha256.is_some_and(|sha| !sha.eq_ignore_ascii_case(&stored.sha256)) {
        stored.discard().await;
        return Err(FileVaultError::HashMismatch);
    }
    stored.commit(app_state, user_id, name).await
}

/// Looks the file up, opens it and publishes the download event once it is ready to be sent.
pub async fn download(
    app_state: &AppState,
    user_id: i64,
    file_id: i64,
) -> Result<(db::File, fs::File), FileVaultError> {
    let id = db_id(file_id)?;
    let meta = get_file_for_download(app_state.clone(), user_id, id)
        .await
        .map_err(|e| FileVaultError::FileOpeningError(e.to_string()))?;
    let file = fs::File::open(&meta.file_path)
        .await
        .map_err(|e| FileVaultError::FileOpeningError(e.to_string()))?;

    publish(
        app_state.clone(),
        FileEvent::Downloaded {
            user_id,
            file_id,
            file_info: Some(meta.clone()),
            downloaded_at: now(),
        },
        db_id(user_id)?,
    );
    Ok((meta, file))
}

/// Removes the row (and its outbox event) then the data; a leftover file is only logged.
pub async fn delete(
    app_state: &AppState,
    user_id: i64,
    file_id: i64,
) -> Result<(), FileVaultError> {
    let id = db_id(file_id)?;
    let path = app_state
        .filevault_db
        .delete_file(id, db_id(user_id)?)
        .await
        .map_err(|e| FileVaultError::FileOpeningError(e.to_string()))?;
    if let Err(error) = fs::remove_file(path).await {
        tracing::warn!(%error, file_id, "Failed to remove deleted file");
    }
    Ok(())
}

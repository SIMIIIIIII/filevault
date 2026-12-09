use std::path::PathBuf;

use sha2::{Digest, Sha256};
use tokio::{
    fs,
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader},
    time::{timeout, Duration},
};

use crate::{
    app_state::AppState,
    auth::{generate_token, verify_token},
    files_vault_errors::FileVaultError,
    grpc::handlers::filevault::{
        DeleteResponse, File, ListResponse, LoginResponse, RegisterResponse, RequestListTcp,
        UploadMetadata,
    },
    kafka::{producer::FileEvent, runtime::publish},
    redis::redis_cache::get_file_for_download,
    tcp::buffer_helpers::{
        get_connexion_data, get_delete_data, get_download_data, get_list_data, get_log_token,
        get_register_data, get_upload_data,
    },
};

pub struct Handlers {
    user_id: Option<i64>,
    app_state: AppState,
    token: Option<String>,
    is_connected: bool,
    pub metadata_timeout: Duration,
    pub reading_timeout: Duration,
}

pub struct DownloadedMetadata {
    pub file_id: i64,
    pub offset: i64,
    pub length: i64,
    pub file_path: String,
    pub sha256: String,
    pub size: i64,
    pub filename: String,
}

impl Handlers {
    pub fn from_token(app_state: AppState, token: String) -> Result<Self, FileVaultError> {
        match verify_token(&token, &app_state.jwt_secret) {
            Ok(claims) => Ok(Handlers {
                user_id: Some(claims.sub),
                app_state,
                token: Some(token),
                is_connected: true,
                metadata_timeout: Duration::from_secs(10),
                reading_timeout: Duration::from_secs(600),
            }),
            Err(e) => Err(e),
        }
    }

    pub fn from(app_state: AppState) -> Result<Self, FileVaultError> {
        Ok(Handlers {
            user_id: None,
            app_state,
            token: None,
            is_connected: false,
            metadata_timeout: Duration::from_secs(10),
            reading_timeout: Duration::from_secs(600),
        })
    }

    pub fn is_connected(&self) -> bool {
        self.is_connected
    }

    pub fn get_user_id(&self) -> Option<i64> {
        self.user_id
    }

    pub fn verify_token_valide(&mut self) -> Result<(), FileVaultError> {
        let token = self
            .token
            .as_deref()
            .ok_or_else(|| FileVaultError::ConnectionError("token manquant".into()))?;
        if let Err(e) = verify_token(token, &self.app_state.jwt_secret) {
            self.is_connected = false;
            self.token = None;
            self.user_id = None;
            return Err(FileVaultError::ConnectionError(e.to_string()));
        }
        Ok(())
    }

    pub async fn connexion<R>(
        &mut self,
        buffer: &mut R,
        login_method: RequestListTcp,
    ) -> Result<LoginResponse, FileVaultError>
    where
        R: AsyncReadExt + Unpin,
    {
        let user_id: i64;
        let token: String;

        if login_method == RequestListTcp::Login {
            let request_data = timeout(self.metadata_timeout, get_connexion_data(buffer))
                .await
                .map_err(|e| FileVaultError::Timeout(e.to_string()))??;

            user_id = i64::from(
                self.app_state
                    .filevault_db
                    .check_user(request_data.email, request_data.password)
                    .await?
                    .id,
            );

            token = generate_token(user_id, &self.app_state.jwt_secret)?;
        } else if login_method == RequestListTcp::LoginWithToken {
            let request_data = timeout(self.metadata_timeout, get_log_token(buffer))
                .await
                .map_err(|e| FileVaultError::Timeout(e.to_string()))??;

            user_id = verify_token(&request_data.token, &self.app_state.jwt_secret)?.sub;
            token = request_data.token;
        } else {
            return Err(FileVaultError::IncorrectDataType)?;
        };

        self.token = Some(token.clone());
        self.user_id = Some(user_id);
        self.is_connected = true;
        publish(
            self.app_state.clone(),
            FileEvent::Logged {
                user_id: i64::from(user_id),
                logged_in_at: chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            },
            self.user_id.unwrap() as i32,
        );
        Ok(LoginResponse {
            token,
            status: 2,
            message: "User connected".to_string(),
        })
    }

    pub async fn register<R>(&mut self, buffer: &mut R) -> Result<RegisterResponse, FileVaultError>
    where
        R: AsyncReadExt + Unpin,
    {
        let request_data = timeout(self.metadata_timeout, get_register_data(buffer))
            .await
            .map_err(|e| FileVaultError::Timeout(e.to_string()))??;

        let user: String = self
            .app_state
            .filevault_db
            .new_user(
                request_data.username,
                request_data.fullname,
                request_data.email,
                request_data.password,
                self.app_state.salt,
            )
            .await?;

        let user_id: i64 = user.parse().unwrap();
        let token = generate_token(user_id, &self.app_state.jwt_secret)?;
        self.token = Some(token.clone());
        self.user_id = Some(user_id);
        self.is_connected = true;
        Ok(RegisterResponse {
            status: 2,
            message: "User registered successfull".to_string(),
            token,
        })
    }

    pub async fn list<R>(&mut self, buffer: &mut R) -> Result<ListResponse, FileVaultError>
    where
        R: AsyncReadExt + Unpin,
    {
        self.verify_token_valide()?;

        let request_data = timeout(self.metadata_timeout, get_list_data(buffer))
            .await
            .map_err(|e| FileVaultError::Timeout(e.to_string()))??;

        let list_file = self
            .app_state
            .filevault_db
            .get_all_files(
                self.user_id.unwrap() as i32,
                request_data.limit as i64,
                request_data.page as i64,
            )
            .await
            .map_err(|e| FileVaultError::DatabaseError(e.to_string()))?;

        let total = i32::try_from(list_file.len())
            .map_err(|_| FileVaultError::DatabaseError("To many files".to_string()))?;
        let files = list_file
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

        Ok(ListResponse {
            files,
            total,
            status: 2,
            message: "succes".to_string(),
        })
    }

    pub async fn download<R>(
        &mut self,
        buffer: &mut R,
    ) -> Result<DownloadedMetadata, FileVaultError>
    where
        R: AsyncReadExt + Unpin,
    {
        self.verify_token_valide()?;

        let request_data = timeout(self.metadata_timeout, get_download_data(buffer))
            .await
            .map_err(|e| FileVaultError::Timeout(e.to_string()))??;

        let file_id =
            i32::try_from(request_data.file_id).map_err(|_| FileVaultError::IncorrectDataType)?;
        let get_file =
            get_file_for_download(self.app_state.clone(), self.user_id.unwrap(), file_id)
                .await
                .map_err(|e| FileVaultError::DatabaseError(e.to_string()))?;

        publish(
            self.app_state.clone(),
            FileEvent::Downloaded {
                user_id: self.user_id.unwrap(),
                file_id: i64::from(file_id),
                file_info: Some(get_file.clone()),
                downloaded_at: chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            },
            self.user_id.unwrap() as i32,
        );
        Ok(DownloadedMetadata {
            file_id: get_file.id as i64,
            offset: request_data.offset,
            file_path: get_file.file_path,
            length: request_data.length,
            sha256: get_file.sha256,
            size: get_file.size,
            filename: get_file.name,
        })
    }

    pub async fn upload<R>(&mut self, buffer: &mut R) -> Result<UploadMetadata, FileVaultError>
    where
        R: AsyncReadExt + Unpin,
    {
        self.verify_token_valide()?;
        timeout(self.metadata_timeout, get_upload_data(buffer))
            .await
            .map_err(|e| FileVaultError::Timeout(e.to_string()))?
    }

    pub async fn delete<R>(&mut self, buffer: &mut R) -> Result<DeleteResponse, FileVaultError>
    where
        R: AsyncReadExt + Unpin,
    {
        self.verify_token_valide()?;
        let id = timeout(self.metadata_timeout, get_delete_data(buffer))
            .await
            .map_err(|e| FileVaultError::Timeout(e.to_string()))??;

        Ok(DeleteResponse {
            status: 2,
            message: "File deleted".to_string(),
            id: id.id,
        })
    }

    pub async fn request<R>(&mut self, buffer: &mut R) -> Result<RequestListTcp, FileVaultError>
    where
        R: AsyncReadExt + Unpin,
    {
        let value = buffer
            .read_u8()
            .await
            .map_err(|_| FileVaultError::PacketCorrupted)?;

        RequestListTcp::try_from(i32::from(value)).map_err(|_| FileVaultError::IncorrectDataType)
    }

    pub async fn write_data<S>(
        &self,
        reader: &mut BufReader<S>,
        file: &mut fs::File,
        path: PathBuf,
        data_size: u64,
    ) -> Result<u64, FileVaultError>
    where
        S: AsyncRead + Unpin,
    {
        let mut chunk = [0u8; 1024];
        let mut hasher = Sha256::new();
        let mut remaining = data_size;
        const IO_TIMEOUT: Duration = Duration::from_secs(30);

        let mut total_size: u64 = 0;

        while remaining > 0 {
            let to_read = usize::min(remaining as usize, chunk.len());
            let read_bytes = timeout(IO_TIMEOUT, reader.read(&mut chunk[..to_read]))
                .await
                .map_err(|_| FileVaultError::Timeout(IO_TIMEOUT.as_secs().to_string()))?
                .map_err(|_| FileVaultError::MissingPayload)?;

            if read_bytes == 0 {
                return Err(FileVaultError::MissingPayload);
            }

            total_size += read_bytes as u64;

            if total_size > self.app_state.max_upload_bytes {
                fs::remove_file(path)
                    .await
                    .map_err(|_| FileVaultError::HashMismatch)?;
                return Err(FileVaultError::PacketCorrupted);
            }

            file.write_all(&chunk[..read_bytes])
                .await
                .map_err(|e| FileVaultError::FileWritingError(e.to_string()))?;
            hasher.update(&chunk[..read_bytes]);
            remaining -= read_bytes as u64;
        }

        let digest = hasher.finalize();
        let mut computed_hash = [0u8; 32];
        computed_hash.copy_from_slice(&digest);

        let mut received_hash = [0u8; 32];
        reader
            .read_exact(&mut received_hash)
            .await
            .map_err(|_| FileVaultError::MissingPayload)?;

        if received_hash != computed_hash {
            fs::remove_file(path)
                .await
                .map_err(|_| FileVaultError::HashMismatch)?;
            return Err(FileVaultError::HashMismatch);
        }

        file.flush()
            .await
            .map_err(|e| FileVaultError::FileWritingError(e.to_string()))?;

        Ok(total_size)
    }
}

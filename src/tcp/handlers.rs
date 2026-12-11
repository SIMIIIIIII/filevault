use tokio::{
    fs,
    io::{AsyncRead, AsyncReadExt},
    time::{timeout, Duration},
};

use crate::{
    app_state::AppState,
    auth::verify_token,
    db,
    files_vault_errors::FileVaultError,
    grpc::handlers::filevault::{
        DeleteResponse, ListResponse, LoginResponse, RegisterResponse, RequestListTcp,
        UploadMetadata,
    },
    service::{self, Registration},
    tcp::buffer_helpers::{
        get_connexion_data, get_delete_data, get_download_data, get_list_data, get_log_token,
        get_register_data, get_upload_data,
    },
};

const DIGEST_TIMEOUT: Duration = Duration::from_secs(30);

pub struct Handlers {
    user_id: Option<i64>,
    app_state: AppState,
    token: Option<String>,
    is_connected: bool,
    pub metadata_timeout: Duration,
    pub reading_timeout: Duration,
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
        let (user_id, token) = if login_method == RequestListTcp::Login {
            let request_data = timeout(self.metadata_timeout, get_connexion_data(buffer))
                .await
                .map_err(|e| FileVaultError::Timeout(e.to_string()))??;
            service::login(&self.app_state, request_data.email, request_data.password).await?
        } else if login_method == RequestListTcp::LoginWithToken {
            let request_data = timeout(self.metadata_timeout, get_log_token(buffer))
                .await
                .map_err(|e| FileVaultError::Timeout(e.to_string()))??;
            let user_id = service::login_with_token(&self.app_state, &request_data.token)?;
            (user_id, request_data.token)
        } else {
            return Err(FileVaultError::IncorrectDataType);
        };

        self.token = Some(token.clone());
        self.user_id = Some(user_id);
        self.is_connected = true;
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

        let (user_id, token) = service::register(
            &self.app_state,
            Registration {
                username: request_data.username,
                fullname: request_data.fullname,
                email: request_data.email,
                password: request_data.password,
            },
        )
        .await?;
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

        let files = service::list(
            &self.app_state,
            self.user_id.unwrap(),
            request_data.limit as i64,
            request_data.page as i64,
        )
        .await?;
        let total = i32::try_from(files.len())
            .map_err(|_| FileVaultError::DatabaseError("To many files".to_string()))?;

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
    ) -> Result<(db::File, fs::File), FileVaultError>
    where
        R: AsyncReadExt + Unpin,
    {
        self.verify_token_valide()?;

        let request_data = timeout(self.metadata_timeout, get_download_data(buffer))
            .await
            .map_err(|e| FileVaultError::Timeout(e.to_string()))??;

        service::download(&self.app_state, self.user_id.unwrap(), request_data.file_id).await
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
            .map_err(|e| FileVaultError::Timeout(e.to_string()))??
            .id;

        service::delete(&self.app_state, self.user_id.unwrap(), id).await?;

        Ok(DeleteResponse {
            status: 2,
            message: "File deleted".to_string(),
            id,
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

    /// Reads `metadata.size` bytes followed by their SHA-256 digest, then records the file.
    /// Nothing is kept if the data is short or the digest differs.
    pub async fn receive_upload<R>(
        &self,
        reader: &mut R,
        metadata: &UploadMetadata,
    ) -> Result<db::File, FileVaultError>
    where
        R: AsyncRead + Unpin,
    {
        let user_id = self
            .user_id
            .ok_or_else(|| FileVaultError::ConnectionError("token manquant".into()))?;
        service::safe_name(&metadata.name)?;
        let size = u64::try_from(metadata.size).map_err(|_| FileVaultError::PacketCorrupted)?;

        let mut limited = (&mut *reader).take(size);
        let stored = service::store(&self.app_state, user_id, &mut limited, Some(size)).await?;

        let mut received = [0u8; 32];
        let digest_read = timeout(DIGEST_TIMEOUT, reader.read_exact(&mut received)).await;
        if !matches!(digest_read, Ok(Ok(_))) {
            stored.discard().await;
            return Err(FileVaultError::MissingPayload);
        }
        if hex::encode(received) != stored.sha256 {
            stored.discard().await;
            return Err(FileVaultError::HashMismatch);
        }

        stored
            .commit(&self.app_state, user_id, &metadata.name)
            .await
    }
}

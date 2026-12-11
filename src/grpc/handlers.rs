use std::convert::TryFrom;
use std::pin::Pin;

use axum::body::Bytes;
use tokio::io::AsyncReadExt;
use tokio_stream::StreamExt;
use tokio_util::io::StreamReader;
use tonic::{Request, Response, Status, Streaming};

#[allow(clippy::result_large_err)]
pub mod filevault {
    tonic::include_proto!("filevault");
}

use filevault::file_vault_server::FileVault;
use filevault::*;

use crate::app_state::AppState;
use crate::files_vault_errors::FileVaultError;
use crate::grpc::auth::authenticate_request;
use crate::service::{self, Registration};

pub struct FileVaultService {
    pub app_state: AppState,
}

pub fn cache_matches_request(file: &crate::db::File, file_id: i64, user_id: i64) -> bool {
    i64::from(file.id) == file_id && file.user_id.map(i64::from) == Some(user_id)
}

fn to_status(error: FileVaultError) -> Status {
    let message = error.to_string();
    match error {
        FileVaultError::HashMismatch
        | FileVaultError::MissingPayload
        | FileVaultError::PacketCorrupted => Status::data_loss(message),
        FileVaultError::IncorrectDataType => Status::invalid_argument(message),
        FileVaultError::ConnectionError(_) => Status::unauthenticated(message),
        FileVaultError::FileOpeningError(_) => Status::not_found(message),
        FileVaultError::PayloadTooLarge => Status::out_of_range(message),
        FileVaultError::Timeout(_) => Status::deadline_exceeded(message),
        _ => Status::internal(message),
    }
}

#[tonic::async_trait]
impl FileVault for FileVaultService {
    async fn healthy(
        &self,
        _: Request<HealthyRequest>,
    ) -> Result<Response<HealthyResponse>, Status> {
        Ok(Response::new(HealthyResponse {
            status: 2,
            message: "Server Healthy".to_string(),
        }))
    }

    async fn list(&self, request: Request<ListRequest>) -> Result<Response<ListResponse>, Status> {
        let claims =
            authenticate_request(&request, &self.app_state.jwt_secret).map_err(|error| *error)?;
        let req = request.into_inner();
        tracing::info!(user_id = claims.sub, "Files listing");

        let files = service::list(
            &self.app_state,
            claims.sub,
            req.limit as i64,
            req.page as i64,
        )
        .await
        .map_err(to_status)?;
        let total =
            i32::try_from(files.len()).map_err(|_| Status::internal("too many files to return"))?;

        Ok(Response::new(ListResponse {
            files,
            total,
            message: "succes".to_string(),
            status: 2,
        }))
    }

    async fn delete(
        &self,
        request: Request<DeleteRequest>,
    ) -> Result<Response<DeleteResponse>, Status> {
        let claims =
            authenticate_request(&request, &self.app_state.jwt_secret).map_err(|error| *error)?;
        let id = request.into_inner().id;
        tracing::info!(user_id = claims.sub, "Files deleting");

        service::delete(&self.app_state, claims.sub, id)
            .await
            .map_err(to_status)?;

        Ok(Response::new(DeleteResponse {
            status: 2,
            message: "File deleted".to_string(),
            id,
        }))
    }

    async fn upload(
        &self,
        request: Request<Streaming<UploadChunk>>,
    ) -> Result<Response<UploadResponse>, Status> {
        let claims =
            authenticate_request(&request, &self.app_state.jwt_secret).map_err(|error| *error)?;
        let mut stream = request.into_inner();

        let metadata = match stream.message().await?.and_then(|chunk| chunk.payload) {
            Some(upload_chunk::Payload::Metadata(metadata)) => metadata,
            _ => return Err(Status::data_loss("Metadata manquante")),
        };
        tracing::info!(name = %metadata.name, size = metadata.size, "Upload started");
        let size = u64::try_from(metadata.size).map_err(|_| Status::invalid_argument("size"))?;

        let data = stream.map(|chunk| {
            let chunk = chunk.map_err(std::io::Error::other)?;
            match chunk.payload {
                Some(upload_chunk::Payload::Data(data)) => Ok(Bytes::from(data)),
                _ => Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "expected a data chunk",
                )),
            }
        });
        let mut reader = StreamReader::new(data);
        let sha256 = (!metadata.sha256.is_empty()).then_some(metadata.sha256.as_str());

        let file = service::upload(
            &self.app_state,
            claims.sub,
            &metadata.name,
            &mut reader,
            Some(size),
            sha256,
        )
        .await
        .map_err(to_status)?;
        tracing::info!(octets = file.size, sha256 = %file.sha256, "Upload done");

        Ok(Response::new(UploadResponse {
            id: i64::from(file.id),
            sha256: file.sha256,
            status: 2,
            message: "File uploaded!!!".to_string(),
            name: file.name,
        }))
    }

    async fn log_with_token(
        &self,
        request: Request<LogWithTokenRequest>,
    ) -> Result<Response<LoginResponse>, Status> {
        let req = request.into_inner();
        tracing::info!("Login");

        service::login_with_token(&self.app_state, &req.token).map_err(to_status)?;

        Ok(Response::new(LoginResponse {
            token: req.token,
            message: "user Logged in".to_string(),
            status: 2,
        }))
    }

    async fn login(
        &self,
        request: Request<LoginRequest>,
    ) -> Result<Response<LoginResponse>, Status> {
        let req = request.into_inner();
        tracing::info!("Login");

        let (_, token) = service::login(&self.app_state, req.email, req.password)
            .await
            .map_err(to_status)?;

        Ok(Response::new(LoginResponse {
            token,
            message: "user Logged in".to_string(),
            status: 2,
        }))
    }

    async fn register(
        &self,
        request: Request<RegisterRequest>,
    ) -> Result<Response<RegisterResponse>, Status> {
        let req = request.into_inner();
        tracing::info!("Registering");

        let (_, token) = service::register(
            &self.app_state,
            Registration {
                username: req.username,
                fullname: req.fullname,
                email: req.email,
                password: req.password,
            },
        )
        .await
        .map_err(to_status)?;

        Ok(Response::new(RegisterResponse {
            token,
            message: "user registered".to_string(),
            status: 2,
        }))
    }

    type DownloadStream =
        Pin<Box<dyn tokio_stream::Stream<Item = Result<DownloadReply, Status>> + Send>>;

    async fn download(
        &self,
        request: Request<DownloadRequest>,
    ) -> Result<Response<Self::DownloadStream>, Status> {
        let claims =
            authenticate_request(&request, &self.app_state.jwt_secret).map_err(|error| *error)?;
        let file_id = request.into_inner().file_id;
        tracing::info!(user_id = claims.sub, file_id, "Files download");

        let (file_info, mut file) = service::download(&self.app_state, claims.sub, file_id)
            .await
            .map_err(to_status)?;

        let header = DownloadReply {
            payload: Some(download_reply::Payload::Header(DownloadResponse {
                status: filevault::Status::Done as i32,
                message: String::new(),
                metadata: Some(UploadMetadata {
                    name: file_info.name,
                    size: file_info.size,
                    sha256: file_info.sha256,
                }),
            })),
        };

        let stream = async_stream::try_stream! {
            yield header;

            let mut buf = vec![0u8; 64 * 1024];
            let mut offset = 0i64;

            loop {
                let n = file.read(&mut buf).await
                    .map_err(|e| Status::internal(e.to_string()))?;

                if n == 0 { break; }
                yield DownloadReply {
                    payload: Some(download_reply::Payload::Chunk(DataChunk {
                        data: buf[..n].to_vec(),
                        offset,
                        last: false,
                    })),
                };
                offset += n as i64;
            }

            yield DownloadReply {
                payload: Some(download_reply::Payload::Chunk(DataChunk {
                    data: vec![],
                    offset,
                    last: true,
                })),
            };
        };

        Ok(Response::new(Box::pin(stream)))
    }
}

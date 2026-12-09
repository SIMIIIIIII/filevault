use tokio::{
    fs,
    io::{
        AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader, BufWriter,
    },
    time::timeout,
};
use x509_parser::nom::AsBytes;

use prost::Message;
use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use crate::{
    app_state::AppState,
    files::{add_line_in_file, open_file_append, open_file_read, open_file_write},
    files_vault_errors::FileVaultError,
    grpc::handlers::filevault::{
        DeleteResponse, DownloadResponse, HealthyResponse, ListResponse, LoginResponse,
        RegisterResponse, RequestListTcp, RequestTypeResponse, UploadMetadata, UploadResponse,
    },
    kafka::{producer::FileEvent, runtime::publish},
    rate_limiter::{tcp_rate_limiter, RateLimitState},
    tcp::handlers::Handlers,
};

use chrono::Utc;
use sha2::{Digest, Sha256};

async fn write_and_flush<S>(
    stream: &mut BufWriter<S>,
    payload: &[u8],
    size: usize,
) -> Result<(), FileVaultError>
where
    S: AsyncWrite + Unpin,
{
    stream
        .write_all(size.to_be_bytes().as_bytes())
        .await
        .map_err(|e| FileVaultError::TcpSendingError(e.to_string()))?;

    stream
        .write_all(payload)
        .await
        .map_err(|e| FileVaultError::TcpSendingError(e.to_string()))?;

    stream
        .flush()
        .await
        .map_err(|e| FileVaultError::TcpSendingError(e.to_string()))?;
    Ok(())
}

async fn delete<S>(
    reader: &mut BufReader<S>,
    handler: &mut Handlers,
    app_state: AppState,
) -> DeleteResponse
where
    S: AsyncRead + Unpin,
{
    if let Err(error) = handler.verify_token_valide() {
        return DeleteResponse {
            status: 3,
            message: error.to_string(),
            id: 0,
        };
    }

    let get_res = handler.delete(reader).await;
    if let Err(error) = get_res {
        return DeleteResponse {
            status: 3,
            message: error.to_string(),
            id: 0,
        };
    }

    let res = get_res.unwrap();

    let get_path = app_state
        .filevault_db
        .delete_file(res.id as i32, handler.get_user_id().unwrap() as i32)
        .await;

    if let Err(error) = get_path {
        return DeleteResponse {
            status: 3,
            message: error.to_string(),
            id: 0,
        };
    }

    if let Err(error) = fs::remove_file(get_path.unwrap()).await {
        return DeleteResponse {
            status: 3,
            message: error.to_string(),
            id: 0,
        };
    }

    return res;
}

async fn download<S>(
    reader: &mut BufReader<S>,
    handler: &mut Handlers,
    app_state: AppState,
) -> (DownloadResponse, Option<tokio::fs::File>)
where
    S: AsyncRead + Unpin,
{
    if let Err(error) = handler.verify_token_valide() {
        return (
            DownloadResponse {
                status: 3,
                message: error.to_string(),
                metadata: None,
            },
            None,
        );
    }

    let get_request = handler.download(reader).await;
    if let Err(error) = get_request {
        return (
            DownloadResponse {
                status: 3,
                message: error.to_string(),
                metadata: None,
            },
            None,
        );
    }

    let request = get_request.unwrap();

    if request.size > app_state.max_upload_bytes as i64 {
        return (
            DownloadResponse {
                status: 3,
                message: "File corrupted: file too long".to_string(),
                metadata: None,
            },
            None,
        );
    }

    let download_metadata = UploadMetadata {
        name: request.filename,
        size: request.size,
        sha256: request.sha256,
    };

    let get_data = open_file_read(request.file_path).await;
    if let Err(error) = get_data {
        return (
            DownloadResponse {
                status: 3,
                message: error.to_string(),
                metadata: None,
            },
            None,
        );
    }

    let data = get_data.unwrap();

    let get_data_size = data.metadata().await;

    if let Err(error) = get_data_size {
        return (
            DownloadResponse {
                status: 3,
                message: error.to_string(),
                metadata: None,
            },
            None,
        );
    }

    if get_data_size.unwrap().len() as i64 != download_metadata.size {
        return (
            DownloadResponse {
                status: 3,
                message: "Corrupted data".to_string(),
                metadata: None,
            },
            None,
        );
    }

    return (
        DownloadResponse {
            status: 1,
            message: "Downloading in progress".to_string(),
            metadata: Some(download_metadata),
        },
        Some(data),
    );
}

pub async fn manage_client<S>(
    stream: S,
    app_state: AppState,
    limiter: Arc<Mutex<RateLimitState>>,
    peer_addr: SocketAddr,
) -> Result<(), FileVaultError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let (reader_half, writer_half) = tokio::io::split(stream);
    let mut reader = BufReader::new(reader_half);
    let mut writer = BufWriter::new(writer_half);

    let mut handler = Handlers::from(app_state.clone())?;

    loop {
        let app_state_copy = app_state.clone();
        let available = timeout(handler.reading_timeout, reader.fill_buf())
            .await
            .map_err(|e| FileVaultError::Timeout(e.to_string()))?
            .map_err(|e| FileVaultError::TcpSendingError(e.to_string()))?;
        if available.is_empty() {
            return Ok(());
        }

        let mut request_status = RequestTypeResponse {
            status: 0,
            message: "".to_string(),
        };

        if let Err(error) = tcp_rate_limiter(&limiter, peer_addr) {
            request_status.message = error.to_string();
            request_status.status = 3;
            return write_and_flush(
                &mut writer,
                &request_status.encode_to_vec().as_bytes(),
                request_status.encoded_len(),
            )
            .await;
        }

        let request_type_response = timeout(handler.metadata_timeout, handler.request(&mut reader))
            .await
            .map_err(|e| FileVaultError::Timeout(e.to_string()));

        match request_type_response {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => {
                request_status.message = error.to_string();
                request_status.status = 3;
                return write_and_flush(
                    &mut writer,
                    &request_status.encode_to_vec().as_bytes(),
                    request_status.encoded_len(),
                )
                .await;
            }
            Err(_) => {
                request_status.message = "SERVER timeout".to_string();
                request_status.status = 3;
                return write_and_flush(
                    &mut writer,
                    &request_status.encode_to_vec().as_bytes(),
                    request_status.encoded_len(),
                )
                .await;
            }
        }

        let request_type = request_type_response.unwrap().unwrap();
        request_status.status = 2;
        request_status.message = "Valid request".to_string();

        writer
            .write_all(&request_status.encoded_len().to_be_bytes().as_bytes())
            .await
            .map_err(|e| FileVaultError::TcpSendingError(e.to_string()))?;

        writer
            .write_all(&request_status.encode_to_vec().as_bytes())
            .await
            .map_err(|e| FileVaultError::TcpSendingError(e.to_string()))?;


        match request_type {
            RequestListTcp::Healthy => {
                let res = HealthyResponse {
                    status: 2,
                    message: "Server Healthy!!".to_string(),
                };
                write_and_flush(
                    &mut writer,
                    res.encode_to_vec().as_bytes(),
                    res.encoded_len(),
                )
                .await?;
            }
            RequestListTcp::Upload => {
                if let Err(error) = handler.verify_token_valide() {
                    let res = UploadResponse {
                        id: 0,
                        sha256: String::new(),
                        status: 3,
                        message: error.to_string(),
                        name: String::new(),
                    };
                    return write_and_flush(
                        &mut writer,
                        res.encode_to_vec().as_bytes(),
                        res.encoded_len(),
                    )
                    .await;
                }

                let get_metadata = handler.upload(&mut reader).await;
                if let Err(error) = get_metadata {
                    let res = UploadResponse {
                        id: 0,
                        sha256: String::new(),
                        status: 3,
                        message: error.to_string(),
                        name: String::new(),
                    };
                    return write_and_flush(
                        &mut writer,
                        res.encode_to_vec().as_bytes(),
                        res.encoded_len(),
                    )
                    .await;
                }
                let metadata = get_metadata.unwrap();

                let safe_name = Path::new(&metadata.name)
                    .file_name()
                    .ok_or(FileVaultError::IncorrectDataType)?
                    .to_string_lossy()
                    .into_owned();

                let path = app_state_copy.storage_root.join(safe_name.clone());

                let get_file = open_file_write(&path.clone().to_string_lossy(), false).await;
                if let Err(error) = get_file {
                    let res = UploadResponse {
                        id: 0,
                        sha256: String::new(),
                        status: 3,
                        message: error.to_string(),
                        name: String::new(),
                    };
                    return write_and_flush(
                        &mut writer,
                        res.encode_to_vec().as_bytes(),
                        res.encoded_len(),
                    )
                    .await;
                }
                let mut file = get_file.unwrap();

                let get_total_size = handler
                    .write_data(&mut reader, &mut file, path.clone(), metadata.size as u64)
                    .await;
                if let Err(error) = get_total_size {
                    let res = UploadResponse {
                        id: 0,
                        sha256: String::new(),
                        status: 3,
                        message: error.to_string(),
                        name: String::new(),
                    };
                    return write_and_flush(
                        &mut writer,
                        res.encode_to_vec().as_bytes(),
                        res.encoded_len(),
                    )
                    .await;
                }
                let total_size = get_total_size.unwrap();
                if let Err(error) =
                    update_history(metadata.name, total_size, app_state_copy.log_root.clone()).await
                {
                    tracing::warn!(%error, "Failed to write upload history");
                }

                let get_new_file = app_state_copy
                    .filevault_db
                    .insert_file(
                        safe_name,
                        total_size as i64,
                        metadata.sha256,
                        path.to_string_lossy().to_string(),
                        handler.get_user_id().unwrap() as i32,
                    )
                    .await;
                if let Err(error) = get_new_file {
                    let res = UploadResponse {
                        id: 0,
                        sha256: String::new(),
                        status: 3,
                        message: error.to_string(),
                        name: String::new(),
                    };
                    return write_and_flush(
                        &mut writer,
                        res.encode_to_vec().as_bytes(),
                        res.encoded_len(),
                    )
                    .await;
                }
                let new_file = get_new_file.unwrap();

                publish(
                    app_state_copy,
                    FileEvent::Uploaded {
                        file_info: new_file.clone(),
                        user_id: handler.get_user_id().unwrap(),
                        uploaded_at: Utc::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                    },
                    new_file.user_id.unwrap(),
                );

                let res = UploadResponse {
                    id: new_file.id as i64,
                    name: new_file.name,
                    sha256: new_file.sha256,
                    status: 2,
                    message: "File uploaded!!!".to_string(),
                };

                write_and_flush(
                    &mut writer,
                    res.encode_to_vec().as_bytes(),
                    res.encoded_len(),
                )
                .await?;
            }

            RequestListTcp::Login | RequestListTcp::LoginWithToken => {
                let get_res = handler.connexion(&mut reader, request_type).await;

                if let Err(error) = get_res {
                    let res = LoginResponse {
                        status: 3,
                        message: error.to_string(),
                        token: "".to_string(),
                    };
                    return write_and_flush(
                        &mut writer,
                        res.encode_to_vec().as_bytes(),
                        res.encoded_len(),
                    )
                    .await;
                }

                let res = get_res.unwrap();
                write_and_flush(
                    &mut writer,
                    res.encode_to_vec().as_bytes(),
                    res.encoded_len(),
                )
                .await?;
            }

            RequestListTcp::Register => {
                let get_res = handler.register(&mut reader).await;

                if let Err(error) = get_res {
                    let res = RegisterResponse {
                        status: 3,
                        message: error.to_string(),
                        token: String::new(),
                    };
                    return write_and_flush(
                        &mut writer,
                        res.encode_to_vec().as_bytes(),
                        res.encoded_len(),
                    )
                    .await;
                }
                let res = get_res.unwrap();
                write_and_flush(
                    &mut writer,
                    res.encode_to_vec().as_bytes(),
                    res.encoded_len(),
                )
                .await?;
            }

            RequestListTcp::List => {
                if let Err(error) = handler.verify_token_valide() {
                    let res = ListResponse {
                        status: 3,
                        message: error.to_string(),
                        files: Vec::new(),
                        total: 0,
                    };
                    return write_and_flush(
                        &mut writer,
                        res.encode_to_vec().as_bytes(),
                        res.encoded_len(),
                    )
                    .await;
                }

                let get_res = handler.list(&mut reader).await;
                if let Err(error) = get_res {
                    let res = ListResponse {
                        status: 3,
                        message: error.to_string(),
                        files: Vec::new(),
                        total: 0,
                    };
                    return write_and_flush(
                        &mut writer,
                        res.encode_to_vec().as_bytes(),
                        res.encoded_len(),
                    )
                    .await;
                }
                let res = get_res.unwrap();
                write_and_flush(
                    &mut writer,
                    res.encode_to_vec().as_bytes(),
                    res.encoded_len(),
                )
                .await?;
            }

            RequestListTcp::Delete => {
                let res = delete(&mut reader, &mut handler, app_state_copy.clone()).await;
                if res.status == 3 {
                    return write_and_flush(
                        &mut writer,
                        res.encode_to_vec().as_bytes(),
                        res.encoded_len(),
                    )
                    .await;
                }
                publish(
                    app_state_copy,
                    FileEvent::Deleted {
                        user_id: handler.get_user_id().unwrap(),
                        file_id: i64::from(res.id),
                        deleted_at: Utc::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                    },
                    handler.get_user_id().unwrap() as i32,
                );

                write_and_flush(
                    &mut writer,
                    res.encode_to_vec().as_bytes(),
                    res.encoded_len(),
                )
                .await?;
            }

            RequestListTcp::Download => {
                let (res, get_data) = download(&mut reader, &mut handler, app_state_copy).await;
                if res.status == 3 {
                    return write_and_flush(
                        &mut writer,
                        res.encode_to_vec().as_bytes(),
                        res.encoded_len(),
                    )
                    .await;
                }

                let mut data = get_data.unwrap();
                let file_metadata = res.metadata.clone().unwrap();

                writer
                    .write_all(res.encoded_len().to_be_bytes().as_bytes())
                    .await
                    .map_err(|e| FileVaultError::TcpSendingError(e.to_string()))?;

                writer
                    .write_all(res.encode_to_vec().as_bytes())
                    .await
                    .map_err(|e| FileVaultError::TcpSendingError(e.to_string()))?;

                let file_hash = {
                    let mut buffer = [0_u8; 8_192];
                    let mut hasher = Sha256::new();
                    let mut total_size = 0;

                    loop {
                        let get_bytes_read = (data.read(&mut buffer)).await;

                        if let Err(error) = get_bytes_read {
                            let res_failed = DownloadResponse {
                                status: 3,
                                message: error.to_string(),
                                metadata: None,
                            };
                            return write_and_flush(
                                &mut writer,
                                res_failed.encode_to_vec().as_bytes(),
                                res_failed.encoded_len(),
                            )
                            .await;
                        }

                        let bytes_read = get_bytes_read.unwrap();
                        if bytes_read == 0 {
                            break;
                        }

                        total_size += bytes_read;
                        if total_size > file_metadata.size as usize {
                            let res_failed = DownloadResponse {
                                status: 3,
                                message: "File corrupted".to_string(),
                                metadata: None,
                            };
                            return write_and_flush(
                                &mut writer,
                                res_failed.encode_to_vec().as_bytes(),
                                res_failed.encoded_len(),
                            )
                            .await;
                        }

                        writer
                            .write_all(&buffer[..bytes_read])
                            .await
                            .map_err(|e| FileVaultError::TcpSendingError(e.to_string()))?;
                        hasher.update(&buffer[..bytes_read]);
                    }
                    println!();
                    hasher.finalize()
                };

                writer
                    .write_all(&file_hash)
                    .await
                    .map_err(|e| FileVaultError::TcpSendingError(e.to_string()))?;

                let succes = DownloadResponse {
                    status: 2,
                    message: "File sent".to_string(),
                    metadata: res.metadata,
                };

                write_and_flush(
                    &mut writer,
                    succes.encode_to_vec().as_bytes(),
                    succes.encoded_len(),
                )
                .await?;
            }
        }
    }
}

async fn update_history(
    filename: String,
    size: u64,
    history_path: PathBuf,
) -> Result<(), FileVaultError> {
    let now = Utc::now().format("%Y-%m-%d %H:%M:%S");
    let entry = format!("[SERVER]: {now} UCT  -  {filename} {size} - bytes");

    let file_exist = history_path.exists();
    let mut file = open_file_append(&history_path.to_string_lossy(), file_exist)
        .await
        .map_err(|e| FileVaultError::FileOpeningError(e.to_string()))?;

    add_line_in_file(&mut file, entry.bytes().collect())
        .await
        .map_err(|e| FileVaultError::FileWritingError(e.to_string()))?;

    Ok(())
}

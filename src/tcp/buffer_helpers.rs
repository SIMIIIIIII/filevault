use tokio::io::AsyncReadExt;

use crate::{
    files_vault_errors::FileVaultError,
    grpc::handlers::filevault::{
        DeleteRequest, DownloadRequest, ListRequest, LogWithTokenRequest, LoginRequest,
        RegisterRequest, UploadMetadata,
    },
};
use prost::Message;

const MAX_STRING_SIZE: u32 = 4096;
const MAX_LOGIN_SIZE: u32 = 16 * 1024;
const MAX_REGISTER_SIZE: u32 = (1 + 2 + 4099) * 4;
const MAX_LIST_SIZE: u32 = 22;
const MAX_DOWNLOAD_SIZE: u32 = (1 + 20) * 3;
const MAX_UPLOAD_SIZE: u32 = 11 + (1 + 2 + 4099) * 2;
const MAX_DELETE_SIZE: u32 = 21;

pub async fn get_connexion_data<R>(buffer: &mut R) -> Result<LoginRequest, FileVaultError>
where
    R: AsyncReadExt + Unpin,
{
    let size = buffer
        .read_u32()
        .await
        .map_err(|_| FileVaultError::PacketCorrupted)?;

    if size > MAX_LOGIN_SIZE {
        return Err(FileVaultError::PacketCorrupted);
    }

    let mut bytes = vec![0; size as usize];
    buffer
        .read_exact(&mut bytes)
        .await
        .map_err(|_| FileVaultError::PacketCorrupted)?;

    let request =
        LoginRequest::decode(bytes.as_slice()).map_err(|_| FileVaultError::PacketCorrupted)?;

    if request.email.len() as u32 > MAX_STRING_SIZE
        || request.password.len() as u32 > MAX_STRING_SIZE
    {
        return Err(FileVaultError::PacketCorrupted);
    }

    Ok(request)
}

pub async fn get_log_token<R>(buffer: &mut R) -> Result<LogWithTokenRequest, FileVaultError>
where
    R: AsyncReadExt + Unpin,
{
    let size = buffer
        .read_u32()
        .await
        .map_err(|_| FileVaultError::PacketCorrupted)?;

    if size > MAX_LOGIN_SIZE {
        return Err(FileVaultError::PacketCorrupted);
    }

    let mut bytes = vec![0; size as usize];
    buffer
        .read_exact(&mut bytes)
        .await
        .map_err(|_| FileVaultError::PacketCorrupted)?;

    let request = LogWithTokenRequest::decode(bytes.as_slice())
        .map_err(|_| FileVaultError::PacketCorrupted)?;

    if request.token.len() as u32 > MAX_STRING_SIZE {
        return Err(FileVaultError::PacketCorrupted);
    }

    Ok(request)
}

pub async fn get_register_data<R>(buffer: &mut R) -> Result<RegisterRequest, FileVaultError>
where
    R: AsyncReadExt + Unpin,
{
    let size = buffer
        .read_u32()
        .await
        .map_err(|_| FileVaultError::PacketCorrupted)?;

    if size > MAX_REGISTER_SIZE {
        return Err(FileVaultError::PacketCorrupted);
    }

    let mut bytes = vec![0; size as usize];
    buffer
        .read_exact(&mut bytes)
        .await
        .map_err(|_| FileVaultError::PacketCorrupted)?;

    let request =
        RegisterRequest::decode(bytes.as_slice()).map_err(|_| FileVaultError::PacketCorrupted)?;

    if request.email.len() as u32 > MAX_STRING_SIZE
        || request.password.len() as u32 > MAX_STRING_SIZE
        || request.fullname.len() as u32 > MAX_STRING_SIZE
        || request.username.len() as u32 > MAX_STRING_SIZE
    {
        return Err(FileVaultError::PacketCorrupted);
    }

    Ok(request)
}

pub async fn get_list_data<R>(buffer: &mut R) -> Result<ListRequest, FileVaultError>
where
    R: AsyncReadExt + Unpin,
{
    let size = buffer
        .read_u32()
        .await
        .map_err(|_| FileVaultError::PacketCorrupted)?;

    if size > MAX_LIST_SIZE {
        return Err(FileVaultError::PacketCorrupted);
    }

    let mut bytes = vec![0; size as usize];
    buffer
        .read_exact(&mut bytes)
        .await
        .map_err(|_| FileVaultError::PacketCorrupted)?;

    let request =
        ListRequest::decode(bytes.as_slice()).map_err(|_| FileVaultError::PacketCorrupted)?;

    Ok(request)
}

pub async fn get_download_data<R>(buffer: &mut R) -> Result<DownloadRequest, FileVaultError>
where
    R: AsyncReadExt + Unpin,
{
    let size = buffer
        .read_u32()
        .await
        .map_err(|_| FileVaultError::PacketCorrupted)?;

    if size > MAX_DOWNLOAD_SIZE {
        return Err(FileVaultError::PacketCorrupted);
    }

    let mut bytes = vec![0; size as usize];
    buffer
        .read_exact(&mut bytes)
        .await
        .map_err(|_| FileVaultError::PacketCorrupted)?;

    let request =
        DownloadRequest::decode(bytes.as_slice()).map_err(|_| FileVaultError::PacketCorrupted)?;

    Ok(request)
}

pub async fn get_upload_data<R>(buffer: &mut R) -> Result<UploadMetadata, FileVaultError>
where
    R: AsyncReadExt + Unpin,
{
    let size = buffer
        .read_u32()
        .await
        .map_err(|_| FileVaultError::PacketCorrupted)?;

    if size > MAX_UPLOAD_SIZE {
        return Err(FileVaultError::PacketCorrupted);
    }

    let mut bytes = vec![0; size as usize];
    buffer
        .read_exact(&mut bytes)
        .await
        .map_err(|_| FileVaultError::PacketCorrupted)?;

    let request =
        UploadMetadata::decode(bytes.as_slice()).map_err(|_| FileVaultError::PacketCorrupted)?;

    if request.name.len() as u32 > MAX_STRING_SIZE || request.sha256.len() as u32 > MAX_STRING_SIZE
    {
        return Err(FileVaultError::PacketCorrupted);
    }

    Ok(request)
}

pub async fn get_delete_data<R>(buffer: &mut R) -> Result<DeleteRequest, FileVaultError>
where
    R: AsyncReadExt + Unpin,
{
    let size = buffer
        .read_u32()
        .await
        .map_err(|_| FileVaultError::PacketCorrupted)?;

    if size > MAX_DELETE_SIZE {
        return Err(FileVaultError::PacketCorrupted);
    }

    let mut bytes = vec![0; size as usize];
    buffer
        .read_exact(&mut bytes)
        .await
        .map_err(|_| FileVaultError::PacketCorrupted)?;

    let request =
        DeleteRequest::decode(bytes.as_slice()).map_err(|_| FileVaultError::PacketCorrupted)?;

    Ok(request)
}

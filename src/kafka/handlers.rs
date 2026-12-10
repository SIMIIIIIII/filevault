use std::path::PathBuf;

use crate::{
    files::{add_line_in_file, open_file_append},
    kafka::producer::FileEvent,
    redis::redis_cache::RedisCache,
};

pub async fn add_to_history(history_path: PathBuf, message: String) -> anyhow::Result<()> {
    let file_exist = history_path.exists();

    let mut file = open_file_append(&history_path.to_string_lossy(), file_exist).await?;

    add_line_in_file(&mut file, message.bytes().collect()).await?;
    tracing::info!("{message}");

    Ok(())
}

pub async fn handlers(
    history_path: PathBuf,
    event: FileEvent,
    cache: Option<&mut RedisCache>,
) -> anyhow::Result<()> {
    let message = match event.clone() {
        FileEvent::Uploaded {
            file_info,
            uploaded_at,
            user_id,
        } => {
            if let Some(my_cache) = cache {
                if my_cache.set(&file_info).await.is_ok() {
                    tracing::info!(file_id = %file_info.id, "redis: added in the cache")
                } else {
                    tracing::warn!(file_id = %file_info.id, "redis: not added in the cache")
                }
            }
            format!(
                "[SERVER]: file '{} uploaded by '{}' on '{}'",
                file_info.id, user_id, uploaded_at
            )
        }

        FileEvent::Deleted {
            user_id,
            file_id,
            deleted_at,
        } => {
            if let Some(my_cache) = cache {
                if my_cache.invalidate(file_id).await.is_ok() {
                    tracing::info!(file_id = %file_id, "redis: deleted from the cache")
                } else {
                    tracing::warn!(file_id = %file_id, "redis: not deleted from the cache")
                }
            }
            format!("[SERVER]: file '{file_id} deleted by '{user_id}' on '{deleted_at}'")
        }

        FileEvent::Downloaded {
            user_id,
            file_id,
            downloaded_at,
            file_info,
        } => {
            if let Some(my_file) = file_info {
                if let Some(my_cache) = cache {
                    if my_cache.set(&my_file).await.is_ok() {
                        tracing::info!(file_id = %file_id, "redis: added in the cache")
                    } else {
                        tracing::warn!(file_id = %file_id, "redis: not added in the cache")
                    }
                }
            }
            format!("[SERVER]: file '{file_id} downloaded by '{user_id}' on '{downloaded_at}'")
        }

        FileEvent::Logged {
            user_id,
            logged_in_at,
        } => {
            format!("[SERVER]: user '{user_id}' logged in on '{logged_in_at}'")
        }

        FileEvent::QuotaAtteint {
            user_id,
            quota_mb,
            datum,
        } => {
            format!("[SERVER]: user '{user_id}' reached the quota '{quota_mb}' on '{datum}'")
        }
    };

    add_to_history(history_path, message).await?;
    Ok(())
}

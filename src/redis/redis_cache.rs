use redis::AsyncCommands;

use crate::{app_state::AppState, db::File};

pub fn matches_request(file: &File, file_id: i64, user_id: i64) -> bool {
    i64::from(file.id) == file_id && file.user_id.map(i64::from) == Some(user_id)
}

pub async fn get_file_for_download(
    app_state: AppState,
    user_id: i64,
    file_id: i32,
) -> Result<File, sqlx::Error> {
    let db_user_id = i32::try_from(user_id)
        .map_err(|_| sqlx::Error::Protocol("user id is out of range".into()))?;
    let cached = if let Some(cache) = app_state.cache {
        match cache.get(i64::from(file_id)).await {
            Ok(file) => file.filter(|file| matches_request(file, i64::from(file_id), user_id)),
            Err(error) => {
                tracing::warn!(%error, file_id, "Redis lookup failed; falling back to PostgreSQL");
                None
            }
        }
    } else {
        None
    };

    let mut file = match cached {
        Some(file) => file,
        None => app_state.filevault_db.get_file(db_user_id, file_id).await?,
    };
    file.nb_downloads = app_state
        .filevault_db
        .update_nb_download(db_user_id, file_id)
        .await?;
    Ok(file)
}

#[derive(Clone)]
pub struct RedisCache {
    conn: redis::aio::ConnectionManager,
    ttl: u64, // secondes
}

impl RedisCache {
    pub async fn new(url: &str, ttl_secs: u64) -> anyhow::Result<Self> {
        let client = redis::Client::open(url)?;
        let conn = redis::aio::ConnectionManager::new(client).await?;
        Ok(Self {
            conn,
            ttl: ttl_secs,
        })
    }

    fn cache_key(id: i64) -> String {
        format!("fichier:{id}")
    }

    pub async fn get(&self, id: i64) -> anyhow::Result<Option<File>> {
        let key = Self::cache_key(id);
        let val: Option<String> = self.conn.clone().get(&key).await?;

        match val {
            Some(json) => Ok(Some(serde_json::from_str(&json)?)),
            None => Ok(None),
        }
    }

    pub async fn set(&mut self, file: &File) -> anyhow::Result<()> {
        let key = Self::cache_key(file.id as i64);
        let json = serde_json::to_string(file)?;
        self.conn.set_ex::<_, _, ()>(&key, json, self.ttl).await?;
        Ok(())
    }

    pub fn token_key(id: i64) -> String {
        format!("token:{id}")
    }

    pub async fn set_token(&mut self, user_id: i64, token: String) -> anyhow::Result<()> {
        let key = Self::token_key(user_id);
        self.conn.set_ex::<_, _, ()>(&key, token, self.ttl).await?;
        Ok(())
    }

    pub async fn invalidate(&mut self, id: i64) -> anyhow::Result<()> {
        self.conn.del::<_, ()>(Self::cache_key(id)).await?;
        Ok(())
    }
}

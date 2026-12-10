use std::env;

use serde::{Deserialize, Serialize};
use sqlx::{postgres::PgPoolOptions, Pool, Postgres};

use crate::{
    cli_helpers::RuntimeMode,
    files_vault_errors::FileVaultError,
    kafka::producer::{FileEvent, KafkaProducer},
};

#[derive(Debug, sqlx::FromRow, Serialize, Deserialize, Clone)]
pub struct File {
    pub id: i32,
    pub name: String,
    pub size: i64,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub user_id: Option<i32>,
    pub file_path: String,
    pub sha256: String,
}

pub struct CheckUser {
    pub id: i32,
    pub password: String,
}

#[derive(Clone)]
pub struct FilevaultDB {
    pool: Pool<Postgres>,
}

impl FilevaultDB {
    pub fn from_pool(pool: Pool<Postgres>) -> Self {
        FilevaultDB { pool }
    }

    pub async fn from(runtime_mode: RuntimeMode) -> anyhow::Result<Self> {
        let database_url = match runtime_mode {
            RuntimeMode::Production => env::var("DATABASE_URL")?,
            RuntimeMode::Test => env::var("DATABASE_URL_TEST")?,
        };

        let pool = PgPoolOptions::new()
            .max_connections(10)
            .connect(database_url.as_str())
            .await?;

        Ok(FilevaultDB { pool })
    }

    pub async fn get_all_files(
        &self,
        user_id: i32,
        limit: i64,
        page: i64,
    ) -> Result<Vec<File>, sqlx::Error> {
        let new_page = if page <= 0 { 1 } else { page };
        let new_limit = if limit <= 0 { 20 } else { limit.min(100) };

        let offset = (new_page - 1) * new_limit;

        sqlx::query_as!(
            File,
            "SELECT id, user_id, name, size, file_path, sha256, created_at
            FROM files
            WHERE user_id = $1
            ORDER BY created_at DESC
            LIMIT $2 OFFSET $3
            ",
            user_id,
            new_limit,
            offset
        )
        .fetch_all(&self.pool)
        .await
    }

    pub async fn get_file(&self, user_id: i32, file_id: i32) -> Result<File, sqlx::Error> {
        sqlx::query_as!(
            File,
            "SELECT id, user_id, name, size, file_path, sha256, created_at
            FROM files
            WHERE id = $1
            AND user_id = $2
            ",
            file_id,
            user_id
        )
        .fetch_one(&self.pool)
        .await
    }

    pub async fn insert_file(
        &self,
        name: String,
        size: i64,
        sha256: String,
        file_path: String,
        user_id: i32,
    ) -> Result<File, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        let res = sqlx::query!(
            "INSERT INTO files (name, size, sha256, file_path, user_id)
            VALUES ($1, $2, $3, $4, $5)
            RETURNING id, sha256, name, size, created_at, file_path",
            name,
            size as i64,
            sha256,
            file_path,
            user_id
        )
        .fetch_one(&mut *tx)
        .await?;

        let file = File {
            id: res.id,
            name: res.name,
            size: res.size,
            created_at: res.created_at,
            user_id: Some(user_id),
            file_path: res.file_path,
            sha256: res.sha256,
        };

        let event = FileEvent::Uploaded {
            file_info: file.clone(),
            user_id: i64::from(user_id),
            uploaded_at: now_string(),
        };
        insert_outbox_event(&mut tx, &event, user_id).await?;

        tracing::info!(file_id = file.id, "file inserted");
        tx.commit().await?;

        Ok(file)
    }

    pub async fn delete_file(&self, id: i32, user_id: i32) -> Result<String, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        let file_path = sqlx::query!(
            "DELETE FROM files
            WHERE id = $1
            AND user_id = $2
            RETURNING file_path",
            id,
            user_id
        )
        .fetch_one(&mut *tx)
        .await?;
        let event = FileEvent::Deleted {
            user_id: i64::from(user_id),
            file_id: i64::from(id),
            deleted_at: now_string(),
        };
        insert_outbox_event(&mut tx, &event, user_id).await?;

        tracing::info!(file_id = id, "file deleted");
        tx.commit().await?;
        Ok(file_path.file_path)
    }

    pub async fn check_user(
        &self,
        email: String,
        password: String,
    ) -> Result<CheckUser, FileVaultError> {
        let user = sqlx::query_as!(
            CheckUser,
            "SELECT id, password
            FROM users
            WHERE email = $1
            ",
            email
        )
        .fetch_one(&self.pool)
        .await
        .map_err(|e| FileVaultError::ConnectionError(e.to_string()))?;

        let valid_password = bcrypt::verify(&password, &user.password).unwrap_or(false);

        if !valid_password {
            return Err(FileVaultError::ConnectionError(
                "identifiants invalides".into(),
            ));
        }

        Ok(user)
    }

    pub async fn new_user(
        &self,
        username: String,
        fullname: String,
        email: String,
        password: String,
        bcrypt_cost: u32,
    ) -> Result<String, FileVaultError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| FileVaultError::DatabaseError(e.to_string()))?;

        let hash_password =
            tokio::task::spawn_blocking(move || bcrypt::hash(password, bcrypt_cost))
                .await
                .map_err(|e| FileVaultError::ConnectionError(e.to_string()))?
                .map_err(|e| FileVaultError::ConnectionError(e.to_string()))?;

        let id = sqlx::query!(
            "INSERT INTO users (username, fullname, email, password)
            VALUES ($1, $2, $3, $4)
            RETURNING id",
            username,
            fullname,
            email,
            hash_password
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| FileVaultError::DatabaseError(e.to_string()))?
        .id;

        let user_id = id.to_string();

        tx.commit()
            .await
            .map_err(|e| FileVaultError::DatabaseError(e.to_string()))?;
        tracing::info!(user_id = id, "user created");
        Ok(user_id)
    }

    pub async fn insert_event(&self, event: FileEvent, user_id: i32) -> anyhow::Result<()> {
        let mut tx = self.pool.begin().await?;
        insert_outbox_event(&mut tx, &event, user_id).await?;
        tx.commit().await?;

        Ok(())
    }

    pub async fn relay_outbox(&self, producer: &KafkaProducer) -> anyhow::Result<usize> {
        let mut tx = self.pool.begin().await?;

        let locked: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock($1)")
            .bind(OUTBOX_RELAY_LOCK)
            .fetch_one(&mut *tx)
            .await?;
        if !locked {
            return Ok(0);
        }

        let rows = sqlx::query_as::<_, (i64, serde_json::Value)>(
            "SELECT id, payload
            FROM outbox_events
            WHERE published_at IS NULL
            ORDER BY id
            LIMIT 100
            FOR UPDATE SKIP LOCKED",
        )
        .fetch_all(&mut *tx)
        .await?;

        let mut done: Vec<i64> = Vec::with_capacity(rows.len());
        let mut failure = None;
        for (id, payload) in rows {
            let event: FileEvent = match serde_json::from_value(payload) {
                Ok(event) => event,
                Err(error) => {
                    failure = Some(anyhow::Error::from(error));
                    break;
                }
            };
            if let Err(error) = producer.publier(&event).await {
                failure = Some(error);
                break;
            }
            done.push(id);
        }

        if !done.is_empty() {
            sqlx::query("UPDATE outbox_events SET published_at = now() WHERE id = ANY($1)")
                .bind(&done)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;

        match failure {
            Some(error) => Err(error),
            None => Ok(done.len()),
        }
    }
}

const OUTBOX_RELAY_LOCK: i64 = 0x6669_6c65_7661_756c;

fn now_string() -> String {
    chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

async fn insert_outbox_event(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    event: &FileEvent,
    user_id: i32,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO outbox_events (key, payload) VALUES ($1, $2)")
        .bind(user_id.to_string())
        .bind(serde_json::to_value(event).map_err(|e| sqlx::Error::Encode(Box::new(e)))?)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

use std::env;

use serde::{Deserialize, Serialize};
use sqlx::{postgres::PgPoolOptions, Pool, Postgres};

use crate::{
    cli_helpers::RuntimeMode, files_vault_errors::FileVaultError, kafka::producer::FileEvent,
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
    pub nb_downloads: i64,
}

pub struct CheckUser {
    pub id: i32,
    pub password: String,
}

pub struct DBEvent {
    pub id: i64,
    pub key: String,
    pub payload: serde_json::Value,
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
            "SELECT *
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
            "SELECT *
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

    pub async fn update_nb_download(&self, user_id: i32, file_id: i32) -> Result<i64, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        let nb_downloads = sqlx::query_scalar::<_, i64>(
            "UPDATE files
            SET nb_downloads = nb_downloads + 1
            WHERE id = $1
            AND user_id = $2
            RETURNING nb_downloads",
        )
        .bind(file_id)
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await?;

        tx.commit().await?;

        Ok(nb_downloads)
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
            RETURNING id, sha256, name, size, created_at, file_path, nb_downloads",
            name,
            size as i64,
            sha256,
            file_path,
            user_id
        )
        .fetch_one(&mut *tx)
        .await?;

        println!("[SERVER] File inserted with id={}", res.id);
        tx.commit().await?;

        Ok(File {
            id: res.id,
            name: res.name,
            size: res.size,
            created_at: res.created_at,
            user_id: Some(user_id),
            file_path: res.file_path,
            nb_downloads: res.nb_downloads,
            sha256: res.sha256,
        })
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
        println!("[SERVER]: File deleted with id={id}");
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
        salt: u32,
    ) -> Result<String, FileVaultError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| FileVaultError::DatabaseError(e.to_string()))?;

        let hash_password = bcrypt::hash(password, salt)
            .map_err(|e| FileVaultError::ConnectionError(e.to_string()))
            .unwrap();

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
        println!("[SERVER]: User created with id={id}");
        Ok(user_id)
    }

    pub async fn insert_event(&self, event: FileEvent, user_id: i32) -> anyhow::Result<()> {
        let key = user_id.to_string();
        let payload = serde_json::to_value(event)?;
        let mut tx = self.pool.begin().await?;

        sqlx::query!(
            "INSERT INTO outbox_events (key, payload)
            VALUES ($1, $2)",
            key,
            payload
        )
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;

        Ok(())
    }

    pub async fn get_events(&self) -> anyhow::Result<Vec<DBEvent>> {
        let events = sqlx::query_as!(
            DBEvent,
            "SELECT id, key, payload
            FROM outbox_events
            WHERE published_at IS NULL
            ORDER BY id
            LIMIT 100
            FOR UPDATE SKIP LOCKED
            "
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(events)
    }

    pub async fn set_events_published(&self, events_ids: Vec<i64>) -> anyhow::Result<()> {
        let mut tx = self.pool.begin().await?;
        let ids = events_ids.as_slice();
        sqlx::query!(
            "UPDATE outbox_events
            SET published_at = now()
            WHERE id = ANY($1);
            ",
            ids
        )
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;

        Ok(())
    }
}

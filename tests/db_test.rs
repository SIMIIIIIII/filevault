#[cfg(test)]
mod tests {
    use file_vault::{cli_helpers::RuntimeMode, db::FilevaultDB, kafka::producer::FileEvent};
    use sqlx::postgres::PgPoolOptions;

    #[tokio::test]
    #[ignore = "requires FILEVAULT_TEST_DATABASE_URL"]
    async fn insert_event_persists_key_and_payload() {
        let file_vault_db = FilevaultDB::from(RuntimeMode::Test).await.unwrap();
        let url = std::env::var("FILEVAULT_TEST_DATABASE_URL").unwrap();
        let pool = PgPoolOptions::new()
            .max_connections(1)
            .connect(&url)
            .await
            .unwrap();
        sqlx::query("CREATE TEMP TABLE outbox_events (key TEXT NOT NULL, payload JSONB NOT NULL)")
            .execute(&pool)
            .await
            .unwrap();

        let event = FileEvent::Logged {
            user_id: 42,
            logged_in_at: "2026-12-07T12:00:00Z".into(),
        };
        file_vault_db.insert_event(event.clone(), 42).await.unwrap();

        let (key, payload): (String, serde_json::Value) =
            sqlx::query_as("SELECT key, payload FROM outbox_events")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(key, "42");
        assert_eq!(payload, serde_json::to_value(event).unwrap());
    }
}

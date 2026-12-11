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

    #[tokio::test]
    #[ignore = "requires DATABASE_URL_TEST"]
    async fn file_changes_write_their_events_in_the_same_transaction() {
        let db = FilevaultDB::from(RuntimeMode::Test).await.unwrap();
        let pool = PgPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("DATABASE_URL_TEST").unwrap())
            .await
            .unwrap();

        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let user_id: i32 = db
            .new_user(
                format!("outbox-{unique}"),
                "Outbox".into(),
                format!("outbox-{unique}@example.com"),
                "password".into(),
                4,
            )
            .await
            .unwrap()
            .parse()
            .unwrap();

        let file = db
            .insert_file("a.txt".into(), 1, "hash".into(), "path".into(), user_id)
            .await
            .unwrap();
        db.delete_file(file.id, user_id).await.unwrap();

        let events: Vec<(String, serde_json::Value)> =
            sqlx::query_as("SELECT key, payload FROM outbox_events WHERE key = $1 ORDER BY id")
                .bind(user_id.to_string())
                .fetch_all(&pool)
                .await
                .unwrap();
        let kinds: Vec<&str> = events
            .iter()
            .map(|(_, payload)| payload["event"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["uploaded", "deleted"]);
    }
}

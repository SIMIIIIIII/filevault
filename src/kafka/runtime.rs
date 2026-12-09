use crate::{
    app_state::AppState,
    cli_helpers::RuntimeMode,
    kafka::{
        consumer::KafkaConsumer,
        producer::{FileEvent, KafkaProducer},
    },
    redis::redis_cache::RedisCache,
};

pub async fn start(
    runtime_mode: RuntimeMode,
) -> anyhow::Result<(KafkaProducer, Option<RedisCache>)> {
    let brokers = std::env::var("KAFKA_BROKERS").unwrap_or_else(|_| "localhost:9094".into());
    let redis_url = std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379/".into());
    let kafka_topic = std::env::var("KAFKA_TOPIC").unwrap_or_else(|_| "file-events".into());
    let producer = KafkaProducer::new(&brokers, "file-events")?;
    let cache = match RedisCache::new(&redis_url, 3600).await {
        Ok(cache) => Some(cache),
        Err(error) => {
            tracing::warn!(%error, "Redis unavailable; cache disabled");
            None
        }
    };
    let mut consumer = KafkaConsumer::new(
        &brokers,
        "filevault-group",
        &kafka_topic,
        runtime_mode,
        cache.clone(),
    )?;

    tokio::spawn(async move {
        tracing::info!("[KAFKA]: Consumer started");
        if let Err(error) = consumer.start().await {
            tracing::error!(err = %error, "[KAFKA]: Consumer start error");
        }
        tracing::info!("[KAFKA]: Consumer stopped");
    });

    Ok((producer, cache))
}

pub fn publish(app_state: AppState, event: FileEvent, user_id: i32) {
    tokio::spawn(async move {
        if let Err(error) = app_state.filevault_db.insert_event(event, user_id).await {
            tracing::error!(err = %error, "Kafka publish error");
        }
    });
}

pub async fn publish_event(app_state: AppState) -> anyhow::Result<()> {
    let list_event = app_state.filevault_db.get_events().await?;
    let mut published: Vec<i64> = Vec::new();
    let mut all_ids: Vec<i64> = Vec::new();
    let mut threads = Vec::new();

    for db_event in list_event {
        let event: FileEvent = serde_json::from_value(db_event.payload)?;
        all_ids.push(db_event.id);
        threads.push(tokio::spawn({
            let producer = app_state.kafka_producer.clone();
            async move { producer.publier(&event).await }
        }));
    }

    while !threads.is_empty() {
        match threads.pop().unwrap().await {
            Ok(Ok(())) => {
                published.push(all_ids.pop().unwrap());
            }
            Ok(Err(e)) => {
                tracing::error!(err = %e, "[KAFKA]: {}", e.to_string());
                all_ids.pop();
            }
            Err(e) => {
                tracing::error!(err = %e, "[KAFKA]: {}", e.to_string());
                all_ids.pop();
            }
        }
    }

    if !published.is_empty() {
        app_state
            .filevault_db
            .set_events_published(published)
            .await?;
    }
    Ok(())
}

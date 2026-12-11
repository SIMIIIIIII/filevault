use crate::{
    app_state::AppState,
    cli_helpers::RuntimeMode,
    kafka::{
        consumer::KafkaConsumer,
        producer::{FileEvent, KafkaProducer},
        topics::{ensure_topics, CONSUMER_GROUP, FILE_EVENTS_TOPIC},
    },
    redis::redis_cache::RedisCache,
};

pub async fn start(
    runtime_mode: RuntimeMode,
) -> anyhow::Result<(KafkaProducer, Option<RedisCache>)> {
    let brokers = std::env::var("KAFKA_BROKERS").unwrap_or_else(|_| "localhost:9094".into());
    let redis_url = std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379/".into());
    if let Err(error) = ensure_topics(&brokers).await {
        tracing::warn!(%error, "Kafka topics not created; relying on broker defaults");
    }
    let producer = KafkaProducer::new(&brokers, FILE_EVENTS_TOPIC)?;
    let cache = match RedisCache::new(&redis_url, 3600).await {
        Ok(cache) => Some(cache),
        Err(error) => {
            tracing::warn!(%error, "Redis unavailable; cache disabled");
            None
        }
    };
    let mut consumer = KafkaConsumer::new(
        &brokers,
        CONSUMER_GROUP,
        FILE_EVENTS_TOPIC,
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

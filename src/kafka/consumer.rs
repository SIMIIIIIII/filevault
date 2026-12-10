use std::{path::PathBuf, time::Duration};

use crate::{
    cli_helpers::{get_history_test, runtime_directories, RuntimeMode},
    kafka::{
        dlq::DLQ,
        handlers::handlers,
        producer::{FileEvent, KafkaProducer},
        topics::DLQ_TOPIC,
    },
    redis::redis_cache::RedisCache,
};
use rdkafka::{
    config::ClientConfig,
    consumer::{CommitMode, Consumer, StreamConsumer},
    Message,
};

pub struct KafkaConsumer {
    consumer: StreamConsumer,
    topic: String,
    dlq_producer: KafkaProducer,
    pub history_path: PathBuf,
    pub cache: Option<RedisCache>,
}

impl KafkaConsumer {
    pub fn new(
        brokers: &str,
        group_id: &str,
        topic: &str,
        runtime_mode: RuntimeMode,
        cache: Option<RedisCache>,
    ) -> anyhow::Result<Self> {
        let consumer: StreamConsumer = ClientConfig::new()
            .set("bootstrap.servers", brokers)
            .set("group.id", group_id)
            .set("auto.offset.reset", "earliest")
            .set("enable.auto.commit", "false")
            .create()?;

        consumer.subscribe(&[topic])?;
        let dlq_producer = KafkaProducer::new(brokers, DLQ_TOPIC)?;

        Ok(Self {
            consumer,
            topic: topic.to_string(),
            dlq_producer,
            history_path: if runtime_mode == RuntimeMode::Production {
                PathBuf::from("log_files/history.log")
            } else {
                let (log_root, _) = runtime_directories(RuntimeMode::Test);
                PathBuf::from(get_history_test(log_root))
            },
            cache,
        })
    }

    pub async fn start(&mut self) -> anyhow::Result<()> {
        loop {
            tracing::info!("[KAFKA]: consumer listening");
            match self.consumer.recv().await {
                Ok(message) => {
                    let Some(payload) = message.payload() else {
                        tracing::warn!(topic = %self.topic, "Kafka message without payload");
                        continue;
                    };

                    let get_event: Result<FileEvent, serde_json::Error> =
                        serde_json::from_slice(payload);
                    if get_event.is_err() {
                        tracing::warn!(topic = %self.topic, "Invalid JSON");
                        continue;
                    }

                    let event = get_event.unwrap();
                    tracing::info!(topic = %self.topic, event = ?event, "Kafka event received");

                    let mut attempt = 0;
                    loop {
                        match handlers(
                            self.history_path.clone(),
                            event.clone(),
                            self.cache.as_mut(),
                        )
                        .await
                        {
                            Ok(_) => break,
                            Err(_) if attempt < 3 => {
                                attempt += 1;
                                tracing::warn!(attempt, "[KAFKA]: handler failed, retrying");
                                tokio::time::sleep(Duration::from_millis(100 << attempt)).await;
                            }
                            Err(e) => {
                                let dead_letter = DLQ::from(
                                    message.topic().to_owned(),
                                    message.partition(),
                                    message.offset(),
                                    message.key().map(|key| key.to_vec()),
                                    Some(payload.to_vec()),
                                    e.to_string(),
                                );
                                if let Err(error) = dead_letter.send(&self.dlq_producer).await {
                                    tracing::error!(%error, "[KAFKA]: failed to send message to DLQ");
                                }
                                break;
                            }
                        }
                    }

                    self.consumer.commit_message(&message, CommitMode::Sync)?;
                }
                Err(err) => {
                    tracing::warn!(%err, "[KAFKA]: reception error");
                    // Avoid spinning if the broker is unreachable.
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        }
    }

    pub fn stop(&self) {
        tracing::info!(topic = %self.topic, "[KAFKA]: Fermeture du consumer");
        self.consumer.unsubscribe();
    }
}

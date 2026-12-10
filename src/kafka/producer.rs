use rdkafka::{
    config::ClientConfig,
    producer::{FutureProducer, FutureRecord},
    util::Timeout,
};

use serde::{Deserialize, Serialize};
use std::time::Duration;

use crate::{app_state::AppState, db::File};

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum FileEvent {
    Uploaded {
        file_info: File,
        uploaded_at: String,
        user_id: i64,
    },

    Downloaded {
        user_id: i64,
        file_id: i64,
        file_info: Option<File>,
        downloaded_at: String,
    },

    Deleted {
        user_id: i64,
        file_id: i64,
        deleted_at: String,
    },

    Logged {
        user_id: i64,
        logged_in_at: String,
    },

    QuotaAtteint {
        user_id: i64,
        quota_mb: i64,
        datum: String,
    },
}

#[derive(Clone)]
pub struct KafkaProducer {
    producer: FutureProducer,
    topic: String,
}

impl KafkaProducer {
    pub fn new(brokers: &str, topic: &str) -> anyhow::Result<Self> {
        let producer: FutureProducer = ClientConfig::new()
            .set("bootstrap.servers", brokers)
            .set("acks", "all")
            .set("retries", "2147483647")
            .set("retry.backoff.ms", "100")
            .set("delivery.timeout.ms", "120000")
            .set("enable.idempotence", "true")
            .set("max.in.flight.requests.per.connection", "5")
            .set("compression.type", "snappy") // Compression pour les gros payloads
            .set("linger.ms", "5") // Batching pour le throughput
            .set("batch.size", "65536") // 64KB
            .create()?;
        Ok(Self {
            producer,
            topic: topic.to_string(),
        })
    }

    pub async fn publier(&self, event: &FileEvent) -> anyhow::Result<()> {
        let cle = match event {
            FileEvent::Uploaded { user_id, .. } => user_id.to_string(),
            FileEvent::Downloaded { user_id, .. } => user_id.to_string(),
            FileEvent::Deleted { user_id, .. } => user_id.to_string(),
            FileEvent::QuotaAtteint { user_id, .. } => user_id.to_string(),
            FileEvent::Logged { user_id, .. } => user_id.to_string(),
        };

        let payload = serde_json::to_string(event)?;
        self.send_raw(Some(cle.as_bytes()), &payload).await
    }

    /// Sends an already serialized payload to this producer's topic.
    pub async fn send_raw(&self, key: Option<&[u8]>, payload: &str) -> anyhow::Result<()> {
        let record = match key {
            Some(key) => FutureRecord::to(&self.topic).key(key).payload(payload),
            None => FutureRecord::to(&self.topic).payload(payload),
        };

        self.producer
            .send(record, Timeout::After(Duration::from_secs(10)))
            .await
            .map_err(|(error, _message)| error)?;

        Ok(())
    }

    pub async fn listen(&self, app_state: AppState) {
        let mut attempt = 0;

        loop {
            match app_state.filevault_db.relay_outbox(self).await {
                Ok(_) => {
                    attempt = 0;
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                Err(e) => {
                    if attempt < 3 {
                        attempt += 1;
                    }

                    tracing::error!(%e, "Erreur du listener");
                    tracing::info!(
                        "[KAFKA]: producer put in sleep {}ms after failed",
                        100 << attempt
                    );
                    tokio::time::sleep(Duration::from_millis(100 << attempt)).await;
                    tracing::info!("[KAFKA]: producer listnening");
                }
            }
        }
    }
}

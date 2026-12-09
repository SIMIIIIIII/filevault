use std::time::Duration;

use rdkafka::{
    producer::{FutureProducer, FutureRecord},
    util::Timeout,
    ClientConfig,
};

#[derive(serde::Serialize, Clone)]
pub struct DLQ {
    source_topic: String,
    partition: i32,
    offset: i64,
    key: Option<Vec<u8>>,
    payload: Option<Vec<u8>>,
    error: String,
}

impl DLQ {
    pub fn from(
        source_topic: String,
        partition: i32,
        offset: i64,
        key: Option<Vec<u8>>,
        payload: Option<Vec<u8>>,
        error: String,
    ) -> Self {
        DLQ {
            source_topic,
            partition,
            offset,
            key,
            payload,
            error,
        }
    }

    pub async fn send(&self) -> anyhow::Result<()> {
        let brokers = std::env::var("KAFKA_BROKERS").unwrap_or_else(|_| "localhost:9094".into());
        let topic = std::env::var("KAFKA_TOPIC_DLQ").unwrap_or_else(|_| "dlq-file-events".into());
        let dlq_producer: FutureProducer = ClientConfig::new()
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

        let payload = serde_json::to_string(self)?;

        let record = match self.key.as_deref() {
            Some(key) => FutureRecord::to(&topic).key(key).payload(&payload),
            None => FutureRecord::to(&topic).payload(&payload),
        };

        dlq_producer
            .send(record, Timeout::After(Duration::from_secs(10)))
            .await
            .map_err(|(error, _message)| error)?;

        Ok(())
    }
}

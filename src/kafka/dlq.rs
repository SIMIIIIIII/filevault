use crate::kafka::producer::KafkaProducer;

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

    pub async fn send(&self, producer: &KafkaProducer) -> anyhow::Result<()> {
        let payload = serde_json::to_string(self)?;
        producer.send_raw(self.key.as_deref(), &payload).await
    }
}

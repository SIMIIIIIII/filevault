use std::time::Duration;

use rdkafka::{
    admin::{AdminClient, AdminOptions, NewTopic, TopicReplication},
    client::DefaultClientContext,
    config::ClientConfig,
    error::RDKafkaErrorCode,
};

pub const FILE_EVENTS_TOPIC: &str = "file-events";
pub const DLQ_TOPIC: &str = "file-events-dlq";

pub const CONSUMER_GROUP: &str = "filevault-group";

const DEFAULT_PARTITIONS: i32 = 3;
const DEFAULT_REPLICATION: i32 = 1;

fn env_i32(name: &str, default: i32) -> i32 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|v| *v > 0)
        .unwrap_or(default)
}

/// Creates the topics with an explicit layout instead of relying on broker
pub async fn ensure_topics(brokers: &str) -> anyhow::Result<()> {
    let partitions = env_i32("KAFKA_PARTITIONS", DEFAULT_PARTITIONS);
    let replication = env_i32("KAFKA_REPLICATION", DEFAULT_REPLICATION);

    let admin: AdminClient<DefaultClientContext> = ClientConfig::new()
        .set("bootstrap.servers", brokers)
        .create()?;

    let topics = [FILE_EVENTS_TOPIC, DLQ_TOPIC]
        .map(|name| NewTopic::new(name, partitions, TopicReplication::Fixed(replication)));
    let options = AdminOptions::new().request_timeout(Some(Duration::from_secs(10)));

    for result in admin.create_topics(&topics, &options).await? {
        match result {
            Ok(name) => {
                tracing::info!(topic = %name, partitions, replication, "Kafka topic created")
            }
            Err((name, RDKafkaErrorCode::TopicAlreadyExists)) => {
                tracing::debug!(topic = %name, "Kafka topic already exists")
            }
            Err((name, code)) => anyhow::bail!("cannot create topic {name}: {code}"),
        }
    }
    Ok(())
}

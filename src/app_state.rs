use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::cli_helpers::RuntimeMode;
use crate::db::FilevaultDB;
use crate::kafka::producer::KafkaProducer;
use crate::redis::redis_cache::RedisCache;
use tokio::sync::Semaphore;

pub struct RateLimiter {
    pub requests: Mutex<(Instant, u32)>,
}

impl RateLimiter {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            requests: Mutex::new((Instant::now(), 0)),
        })
    }
}

#[derive(Clone)]
pub struct AppState {
    pub filevault_db: FilevaultDB,
    pub jwt_secret: String,
    pub max_upload_bytes: u64,
    pub bcrypt_cost: u32,
    pub kafka_producer: KafkaProducer,
    pub cache: Option<RedisCache>,
    pub log_root: PathBuf,
    pub storage_root: PathBuf,
    pub runtime_mode: RuntimeMode,
    pub host: String,
    pub port: u64,
    pub permits: Arc<Semaphore>,
}

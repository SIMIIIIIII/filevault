use std::{env, sync::Arc};

use file_vault::{
    app_state::AppState,
    axum::server::run_axum_server,
    cli_helpers::{
        ensure_runtime_directories, parse_args, runtime_directories, usage, ExecutionMode,
    },
    db::FilevaultDB,
    grpc::server::run_grpc_server,
    tcp::server::run_tcp_server,
};
use tokio::sync::Semaphore;

#[tokio::main]
async fn main() {
    init_tracing();
    if let Err(error) = run().await {
        eprintln!("[ERROR]: {error}");
        eprintln!("{}", usage());
        std::process::exit(1);
    }
}

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}

async fn run() -> Result<(), String> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let (runtime_mode, execution_mode, addres) = parse_args(args)?;
    ensure_runtime_directories(runtime_mode).await?;

    let jwt_secret = env::var("JWT_SECRET").map_err(|_| "JWT_SECRET wasn't defined".to_string())?;

    let bcrypt_cost: u32 = match env::var("BCRYPT_COST") {
        Ok(v) => v
            .parse()
            .map_err(|_| format!("BCRYPT_COST must be an integer, got {v:?}"))?,
        Err(_) => 12,
    };
    if !(4..=31).contains(&bcrypt_cost) {
        return Err(format!(
            "BCRYPT_COST must be between 4 and 31, got {bcrypt_cost}"
        ));
    }

    let permits = Arc::new(Semaphore::new(64));
    let (log_root, storage_root) = runtime_directories(runtime_mode);

    let (kafka_producer, cache) = file_vault::kafka::runtime::start(runtime_mode)
        .await
        .map_err(|e| e.to_string())?;

    let filevault_db = FilevaultDB::from(runtime_mode)
        .await
        .map_err(|e| e.to_string())?;

    let listener_producer = kafka_producer.clone();

    let app_state = AppState {
        filevault_db,
        kafka_producer,
        jwt_secret,
        bcrypt_cost,
        cache,
        log_root,
        storage_root,
        runtime_mode,
        host: addres.host,
        max_upload_bytes: 100 * 1024 * 1024,
        port: addres.port,
        permits,
    };

    let app_state_copy = app_state.clone();
    tokio::spawn(async move {
        tracing::info!("[KAFKA]: Producer started");
        listener_producer.listen(app_state_copy).await;
        tracing::info!("[KAFKA]: Consumer stopped");
    });

    match execution_mode {
        ExecutionMode::Default | ExecutionMode::Grpc => run_grpc_server(app_state).await,
        ExecutionMode::Axum => run_axum_server(app_state).await.map_err(|e| e.to_string()),
        ExecutionMode::Tcp => run_tcp_server(app_state).await.map_err(|e| e.to_string()),
    }
}

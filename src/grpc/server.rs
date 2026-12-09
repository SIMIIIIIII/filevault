use std::sync::{Arc, Mutex};

use tokio::sync::mpsc;
use tonic::transport::ServerTlsConfig;

use crate::{
    app_state::AppState,
    auth,
    grpc::handlers::{filevault::file_vault_server::FileVaultServer, FileVaultService},
    rate_limiter::{grpc_rate_limit_interceptor, RateLimitState},
};

pub async fn run_grpc_server(app_state: AppState) -> Result<(), String> {
    let addr = format!("{}:{}", app_state.host, app_state.port)
        .parse::<std::net::SocketAddr>()
        .map_err(|e| e.to_string())?;

    let service = FileVaultServer::with_interceptor(
        FileVaultService { app_state },
        grpc_rate_limit_interceptor(Arc::new(Mutex::new(RateLimitState::new()))),
    );

    let tls_config = auth::build_tonic_mtls_config()
        .await
        .map_err(|e| e.to_string())?;

    let mut server = configure_tls(tls_config)?;

    // Créer un channel pour le signal Ctrl+C
    let (tx_shutdown, rx_shutdown) = mpsc::channel::<()>(1);

    // Spawner une tâche pour écouter Ctrl+C
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        tracing::info!("[SHUTDOWN]: Ctrl+C reçu, arrêt gracieux...");
        let _ = tx_shutdown.send(()).await;
    });

    println!("[SERVER]: starting grpc on {addr}");

    // Créer une future pour le serveur avec graceful shutdown
    let server_future = server
        .add_service(service)
        .serve_with_shutdown(addr, async {
            let mut rx = rx_shutdown;
            let _ = rx.recv().await;
            tracing::info!("[SHUTDOWN]: Server gRPC arrêt demandé");
        });

    // Attendre le serveur (avec signal Ctrl+C)
    server_future.await.map_err(|e| e.to_string())?;

    tracing::info!("[SHUTDOWN]: Server arrêté, fin du programme");
    Ok(())
}

fn configure_tls(tls_config: ServerTlsConfig) -> Result<tonic::transport::Server, String> {
    if rustls::crypto::CryptoProvider::get_default().is_none()
        && rustls::crypto::ring::default_provider()
            .install_default()
            .is_err()
        && rustls::crypto::CryptoProvider::get_default().is_none()
    {
        return Err("Failed to configure the Rustls crypto provider".to_string());
    }

    tonic::transport::Server::builder()
        .tls_config(tls_config)
        .map_err(|e| e.to_string())
}

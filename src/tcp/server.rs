use std::sync::{Arc, Mutex};
use tokio::{net::TcpListener, time::Duration};

use crate::{
    app_state::AppState, files_vault_errors::FileVaultError, rate_limiter::RateLimitState,
    tcp::client_manager::manage_client,
};

pub async fn run_tcp_server(app_state: AppState) -> Result<(), FileVaultError> {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        rustls::crypto::ring::default_provider()
            .install_default()
            .map_err(|_| {
                FileVaultError::ConnectionError(
                    "unable to install the rustls crypto provider".into(),
                )
            })?;
    }

    let tls_config = crate::auth::build_mtls_config()
        .await
        .map_err(|e| FileVaultError::ConnectionError(e.to_string()))?;
    let tls_acceptor = tokio_rustls::TlsAcceptor::from(tls_config.get_inner());
    let addres = format!("{}:{}", app_state.host, app_state.port);

    let limiter = Arc::new(Mutex::new(RateLimitState::new()));

    let listener = TcpListener::bind(addres)
        .await
        .map_err(|e| FileVaultError::ConnectionError(e.to_string()))?;

    println!("[SERVER]: TCP listening on port {}", app_state.port);

    loop {
        let permit = app_state.permits.clone().acquire_owned().await.unwrap();
        tokio::select! {
            accept_result = listener.accept() => {
                match accept_result {
                    Ok((stream, peer_addr)) => {
                        let tls_acceptor = tls_acceptor.clone();
                        let _app_state = app_state.clone();
                        let limiter = limiter.clone();

                        tokio::spawn(async move {
                            let _permit = permit;
                            const TLS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
                            let tls_stream = match tokio::time::timeout(
                                TLS_HANDSHAKE_TIMEOUT,
                                tls_acceptor.accept(stream),
                            ).await

                            {
                                Ok(Ok(tls_stream)) => tls_stream,
                                Ok(Err(error)) => {
                                    eprintln!("[WARN]: TCP client TLS handshake failed: {error}");
                                    return;
                                }
                                Err(_) => {
                                    eprintln!("[WARN]: TCP client TLS handshake timed out");
                                    return;
                                }
                            };

                            match manage_client(tls_stream, _app_state, limiter, peer_addr).await
                            {
                                Ok(_) => {}
                                Err(error) => {
                                    eprintln!("[WARN]: TCP client request failed: {error}");
                                }
                            }
                        });
                    }
                    Err(e) => {
                        return Err(FileVaultError::ConnectionError(e.to_string()));
                    }
                }
            }
        }
    }
}

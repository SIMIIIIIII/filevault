use std::net::SocketAddr;
use tower_http::trace::TraceLayer;

use crate::{
    app_state::AppState,
    auth::{self, MtlsAcceptor},
    axum::routes,
};

pub async fn run_axum_server(app_state: AppState) -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter("info").init();

    rustls::crypto::ring::default_provider()
        .install_default()
        .map_err(|_| anyhow::anyhow!("Rustls crypto provider is already configured"))?;

    let tls_config = auth::build_mtls_config().await?;

    let app = routes::build_router(app_state.clone()).layer(TraceLayer::new_for_http());

    let addr: SocketAddr =
        if app_state.host.clone().contains(':') && !app_state.host.starts_with('[') {
            format!("[{}]:{}", app_state.host, app_state.port).parse()?
        } else {
            format!("{}:{}", app_state.host, app_state.port).parse()?
        };

    tracing::info!("FileVault HTTPS started on https://{addr}");

    axum_server::bind(addr)
        .acceptor(MtlsAcceptor::new(tls_config))
        .serve(app.into_make_service_with_connect_info::<SocketAddr>())
        .await?;
    Ok(())
}

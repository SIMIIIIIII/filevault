use axum::{
    extract::DefaultBodyLimit,
    middleware,
    routing::{get, post},
    Router,
};
use std::sync::{Arc, Mutex};

use crate::{
    app_state::AppState,
    auth::{middleware_auth, mtls_middleware},
    axum::handlers::{delete, download, healthy, lists, log_with_token, login, register, upload},
    rate_limiter::{rate_limit_middleware, RateLimitState},
};

pub fn build_router(state: AppState) -> Router {
    let limiter = Arc::new(Mutex::new(RateLimitState::new()));

    let protected_routes = Router::new()
        .route("/list", get(lists))
        .route("/", post(upload))
        .route("/files/:id", get(download).delete(delete))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            middleware_auth,
        ))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            mtls_middleware,
        ));

    Router::new()
        .route("/auth/register", post(register))
        .route("/auth/login", post(login))
        .route("/auth/log_with_token", post(log_with_token))
        .route("/health", get(healthy))
        .merge(protected_routes)
        .layer(DefaultBodyLimit::max(100 * 1024 * 1024))
        .layer(middleware::from_fn_with_state(
            limiter,
            rate_limit_middleware,
        ))
        .with_state(state)
}

use axum::{
    body::Body,
    extract::{ConnectInfo, State},
    http::{Request, StatusCode},
    middleware,
    response::IntoResponse,
};
use std::{
    collections::{HashMap, VecDeque},
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tonic::{service::Interceptor, transport::server::TcpConnectInfo, Status};

const RATE_LIMIT: usize = 100;
const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(60);

pub struct RateLimitState {
    pub requests: HashMap<IpAddr, VecDeque<Instant>>,
    pub last_cleanup: Instant,
}

pub async fn rate_limit_middleware(
    State(limiter): State<Arc<Mutex<RateLimitState>>>,
    request: Request<Body>,
    next: middleware::Next,
) -> axum::response::Response {
    let Some(ConnectInfo(peer)) = request.extensions().get::<ConnectInfo<SocketAddr>>() else {
        tracing::error!("Rate limiter could not determine the peer IP address");
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };

    let allowed = match limiter.lock() {
        Ok(mut state) => state.allow(peer.ip(), Instant::now()),
        Err(error) => {
            tracing::error!("Rate limiter state is unavailable: {error}");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    if !allowed {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    }
    next.run(request).await
}

pub fn grpc_rate_limit_interceptor(
    limiter: Arc<Mutex<RateLimitState>>,
) -> impl Interceptor + Clone {
    // tonic's Interceptor trait requires `Result<_, Status>`, so the error type cannot be boxed.
    #[allow(clippy::result_large_err)]
    move |request: tonic::Request<()>| {
        let Some(peer) = request
            .extensions()
            .get::<TcpConnectInfo>()
            .and_then(TcpConnectInfo::remote_addr)
        else {
            tracing::error!("gRPC rate limiter could not determine the peer IP address");
            return Err(Status::internal("unable to determine client IP address"));
        };

        let allowed = match limiter.lock() {
            Ok(mut state) => state.allow(peer.ip(), Instant::now()),
            Err(error) => {
                tracing::error!("gRPC rate limiter state is unavailable: {error}");
                return Err(Status::internal("rate limiter state is unavailable"));
            }
        };

        if !allowed {
            return Err(Status::resource_exhausted("rate limit exceeded"));
        }

        Ok(request)
    }
}

pub fn tcp_rate_limiter(
    limiter: &Arc<Mutex<RateLimitState>>,
    peer_addr: SocketAddr,
) -> Result<(), String> {
    let allowed = match limiter.lock() {
        Ok(mut state) => state.allow(peer_addr.ip(), Instant::now()),
        Err(error) => {
            tracing::error!("TCP rate limiter state is unavailable: {error}");
            return Err("rate limiter state is unavailable".to_string());
        }
    };

    if !allowed {
        return Err("rate limit exceeded".to_string());
    }
    Ok(())
}

impl Default for RateLimitState {
    fn default() -> Self {
        Self::new()
    }
}

impl RateLimitState {
    pub fn new() -> Self {
        Self {
            requests: HashMap::new(),
            last_cleanup: Instant::now(),
        }
    }

    pub fn allow(&mut self, ip: IpAddr, now: Instant) -> bool {
        if now.duration_since(self.last_cleanup) >= RATE_LIMIT_WINDOW {
            self.requests.retain(|_, requests| {
                requests.retain(|time| now.duration_since(*time) < RATE_LIMIT_WINDOW);
                !requests.is_empty()
            });
            self.last_cleanup = now;
        }

        let requests = self.requests.entry(ip).or_default();
        while requests
            .front()
            .is_some_and(|time| now.duration_since(*time) >= RATE_LIMIT_WINDOW)
        {
            requests.pop_front();
        }
        if requests.len() >= RATE_LIMIT {
            return false;
        }
        requests.push_back(now);
        true
    }
}

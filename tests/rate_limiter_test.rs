#[cfg(test)]
mod tests {
    use std::{
        net::{IpAddr, SocketAddr},
        sync::{Arc, Mutex},
        time::Duration,
    };

    use axum::{
        body::Body,
        extract::{ConnectInfo, Request},
        http::StatusCode,
        middleware,
        routing::get,
        Router,
    };
    use file_vault::rate_limiter::{rate_limit_middleware, RateLimitState};
    use tower::ServiceExt;
    const RATE_LIMIT: usize = 100;
    const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(60);

    #[tokio::test]
    async fn limits_requests_per_ip_and_ignores_the_client_port() {
        let app = Router::new()
            .route("/", get(|| async { StatusCode::OK }))
            .layer(middleware::from_fn_with_state(
                Arc::new(Mutex::new(RateLimitState::new())),
                rate_limit_middleware,
            ));

        for port in 1000..1100 {
            let mut request = Request::new(Body::empty());
            request
                .extensions_mut()
                .insert(ConnectInfo(SocketAddr::from(([192, 0, 2, 1], port))));
            assert_eq!(
                app.clone().oneshot(request).await.unwrap().status(),
                StatusCode::OK
            );
        }

        let mut request = Request::new(Body::empty());
        request
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([192, 0, 2, 1], 2000))));
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::TOO_MANY_REQUESTS
        );

        let mut request = Request::new(Body::empty());
        request
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([192, 0, 2, 2], 2000))));
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::OK
        );
        assert_eq!(
            app.oneshot(Request::new(Body::empty()))
                .await
                .unwrap()
                .status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
    }

    #[test]
    fn expires_requests_after_sixty_seconds_and_cleans_up_idle_ips() {
        let mut limiter = RateLimitState::new();
        let now = limiter.last_cleanup;
        let ip = IpAddr::from([192, 0, 2, 1]);
        let other_ip = IpAddr::from([192, 0, 2, 2]);
        for _ in 0..RATE_LIMIT {
            assert!(limiter.allow(ip, now));
        }
        assert!(limiter.allow(other_ip, now));
        assert!(!limiter.allow(ip, now + RATE_LIMIT_WINDOW - Duration::from_nanos(1)));
        assert!(limiter.allow(ip, now + RATE_LIMIT_WINDOW));
        assert!(!limiter.requests.contains_key(&other_ip));
    }

    #[test]
    fn rolling_window_only_releases_expired_requests() {
        let mut limiter = RateLimitState::new();
        let now = limiter.last_cleanup;
        let ip = IpAddr::from([192, 0, 2, 1]);
        assert!(limiter.allow(ip, now));
        for _ in 1..RATE_LIMIT {
            assert!(limiter.allow(ip, now + Duration::from_secs(30)));
        }
        assert!(!limiter.allow(ip, now + Duration::from_secs(59)));
        assert!(limiter.allow(ip, now + Duration::from_secs(60)));
        assert!(!limiter.allow(ip, now + Duration::from_secs(60)));
    }
}

#[cfg(test)]
mod grpc_tests {
    use std::{
        net::{IpAddr, SocketAddr},
        sync::{Arc, Mutex},
    };

    use file_vault::rate_limiter::{grpc_rate_limit_interceptor, RateLimitState};
    use tonic::{service::Interceptor, transport::server::TcpConnectInfo};
    const RATE_LIMIT: usize = 100;

    #[test]
    fn grpc_interceptor_limits_requests_per_remote_ip() {
        let mut interceptor =
            grpc_rate_limit_interceptor(Arc::new(Mutex::new(RateLimitState::new())));
        let make_request = |ip| {
            let mut request = tonic::Request::new(());
            request.extensions_mut().insert(TcpConnectInfo {
                local_addr: None,
                remote_addr: Some(SocketAddr::new(ip, 5000)),
            });
            request
        };
        let ip = IpAddr::from([192, 0, 2, 1]);

        for _ in 0..RATE_LIMIT {
            interceptor.call(make_request(ip)).unwrap();
        }

        assert_eq!(
            interceptor.call(make_request(ip)).unwrap_err().code(),
            tonic::Code::ResourceExhausted
        );
        assert!(interceptor
            .call(make_request(IpAddr::from([192, 0, 2, 2])))
            .is_ok());
    }
}

#[cfg(test)]
mod tcp_tests {
    use std::{
        net::{IpAddr, SocketAddr},
        sync::{Arc, Mutex},
    };

    use file_vault::rate_limiter::{tcp_rate_limiter, RateLimitState};

    #[test]
    fn tcp_limiter_limits_requests_per_remote_ip() {
        let limiter = Arc::new(Mutex::new(RateLimitState::new()));
        let ip = IpAddr::from([192, 0, 2, 1]);

        for port in 1000..1100 {
            assert!(tcp_rate_limiter(&limiter, SocketAddr::new(ip, port)).is_ok());
        }

        assert!(tcp_rate_limiter(&limiter, SocketAddr::new(ip, 2000)).is_err());
        assert!(tcp_rate_limiter(
            &limiter,
            SocketAddr::new(IpAddr::from([192, 0, 2, 2]), 2000)
        )
        .is_ok());
    }
}

#[cfg(test)]
mod range_tests {
    use axum::http::{header, HeaderMap, StatusCode};
    use file_vault::axum::handlers::{download_response, parser_range};
    use tokio::fs::{self, File};

    #[test]
    fn parses_single_byte_ranges() {
        assert_eq!(parser_range("bytes=2-4", 10), Some((2, 4)));
        assert_eq!(parser_range("bytes=7-99", 10), Some((7, 9)));
        assert_eq!(parser_range("bytes=7-", 10), Some((7, 9)));
        assert_eq!(parser_range("bytes=-3", 10), Some((7, 9)));
        assert_eq!(parser_range("bytes=-500", 10), Some((0, 9)));
        assert_eq!(parser_range("bytes=0-", u64::MAX), Some((0, u64::MAX - 1)));
    }

    #[test]
    fn rejects_unsatisfiable_and_invalid_ranges() {
        for range in [
            "bytes=10-",
            "bytes=8-3",
            "bytes=-0",
            "bytes=-",
            "bytes=1",
            "bytes=1-2,4-5",
            "bytes=+1-2",
            "bytes=18446744073709551616-",
            "items=1-2",
        ] {
            assert_eq!(parser_range(range, 10), None, "{range}");
        }
        assert_eq!(parser_range("bytes=0-", 0), None);
        assert_eq!(parser_range("bytes=-1", 0), None);
    }

    #[tokio::test]
    async fn download_range_responses() {
        let temp = tempfile::NamedTempFile::new().unwrap();
        fs::write(temp.path(), b"0123456789").await.unwrap();
        let empty = tempfile::NamedTempFile::new().unwrap();

        for (range, expected_range, expected_body) in [
            ("bytes=2-4", "bytes 2-4/10", "234"),
            ("bytes=7-", "bytes 7-9/10", "789"),
            ("bytes=-3", "bytes 7-9/10", "789"),
            ("bytes=-500", "bytes 0-9/10", "0123456789"),
        ] {
            let mut headers = HeaderMap::new();
            headers.insert(header::RANGE, range.parse().unwrap());
            let file = File::open(temp.path()).await.unwrap();
            let response = download_response(file, 10, &headers).await.unwrap();
            assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
            assert_eq!(response.headers()[header::CONTENT_RANGE], expected_range);
            assert_eq!(
                response.headers()[header::CONTENT_LENGTH],
                expected_body.len().to_string()
            );
            let body = axum::body::to_bytes(response.into_body(), 100)
                .await
                .unwrap();
            assert_eq!(body.as_ref(), expected_body.as_bytes());
        }

        for (range, size) in [
            ("bytes=10-", 10),
            ("bytes=8-3", 10),
            ("bytes=-0", 10),
            ("bytes=1-2,4-5", 10),
            ("bytes=0-", 0),
        ] {
            let mut headers = HeaderMap::new();
            headers.insert(header::RANGE, range.parse().unwrap());
            let path = if size == 0 { empty.path() } else { temp.path() };
            let file = File::open(path).await.unwrap();
            let response = download_response(file, size, &headers).await.unwrap();
            assert_eq!(response.status(), StatusCode::RANGE_NOT_SATISFIABLE);
            assert_eq!(
                response.headers()[header::CONTENT_RANGE],
                format!("bytes */{size}")
            );
        }

        let file = File::open(empty.path()).await.unwrap();
        let response = download_response(file, 0, &HeaderMap::new()).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_LENGTH], "0");
        assert!(axum::body::to_bytes(response.into_body(), 100)
            .await
            .unwrap()
            .is_empty());

        let file = File::open(temp.path()).await.unwrap();
        let response = download_response(file, 10, &HeaderMap::new())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_LENGTH], "10");
        let body = axum::body::to_bytes(response.into_body(), 100)
            .await
            .unwrap();
        assert_eq!(body.as_ref(), b"0123456789");
    }
}

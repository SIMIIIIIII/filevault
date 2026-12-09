#[cfg(test)]
mod tests {
    use file_vault::{db, grpc::handlers::cache_matches_request};

    #[test]
    fn cached_file_must_match_requested_file_and_user() {
        let mut file = db::File {
            id: 12,
            name: "test".into(),
            size: 0,
            created_at: chrono::Utc::now(),
            user_id: Some(34),
            file_path: "test".into(),
            sha256: String::new(),
            nb_downloads: 0,
        };

        assert!(cache_matches_request(&file, 12, 34));
        assert!(!cache_matches_request(&file, 13, 34));
        assert!(!cache_matches_request(&file, 12, 35));
        assert!(!cache_matches_request(&file, 12, 34 + (1_i64 << 32)));
        file.user_id = None;
        assert!(!cache_matches_request(&file, 12, 34));
    }
}

use std::fs;
use std::path::Path;

use file_vault::cli_helpers::{ensure_runtime_directories, runtime_directories, RuntimeMode};

#[tokio::test]
async fn test_ensure_runtime_directories_in_test_mode() {
    let (log_directory, server_directory) = runtime_directories(RuntimeMode::Test);

    let _ = fs::remove_dir_all(&log_directory);
    let _ = fs::remove_dir_all(&server_directory);

    assert!(ensure_runtime_directories(RuntimeMode::Test).await.is_ok());
    assert!(Path::new(&log_directory).exists());
    assert!(Path::new(&server_directory).exists());

    let _ = fs::remove_dir_all(&log_directory);
    let _ = fs::remove_dir_all(&server_directory);
}

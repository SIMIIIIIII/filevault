use tokio::process::Command;

async fn run_without_secrets(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_file_vault"))
        .args(args)
        .env_remove("JWT_SECRET")
        .env_remove("BCRYPT_COST")
        .output()
        .await
        .expect("failed to run binary")
}

#[tokio::test]
async fn startup_fails_and_prints_usage_without_jwt_secret() {
    for args in [
        &["help"][..],
        &["--test", "--host", "localhost", "--port", "8011"][..],
    ] {
        let output = run_without_secrets(args).await;
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(!output.status.success(), "{args:?}");
        assert!(
            stderr.contains("[ERROR]: JWT_SECRET wasn't defined"),
            "{stderr}"
        );
        assert!(stderr.contains("Usage:"), "{stderr}");
    }
}

#[tokio::test]
async fn usage_lists_all_execution_modes() {
    let output = run_without_secrets(&[]).await;
    let stderr = String::from_utf8(output.stderr).unwrap();
    for flag in ["--grpc", "--axum", "--tcp", "--test", "--host", "--port"] {
        assert!(stderr.contains(flag), "usage is missing {flag}");
    }
}

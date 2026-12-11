use tokio::fs;

use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeMode {
    Production,
    Test,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutionMode {
    Default,
    Grpc,
    Axum,
    Tcp,
}

pub struct Addres {
    pub host: String,
    pub port: u64,
}

pub fn parse_args(args: Vec<String>) -> Result<(RuntimeMode, ExecutionMode, Addres), String> {
    let mut execution_mode = ExecutionMode::Default;
    let mut runtime_mode = RuntimeMode::Production;
    let mut host: String = "".to_string();
    let mut port: u64 = 0;

    for i in 0..args.len() {
        let arg = args.get(i).unwrap().as_str();
        match arg {
            "--test" => runtime_mode = RuntimeMode::Test,
            "--grpc" => execution_mode = ExecutionMode::Grpc,
            "--axum" => execution_mode = ExecutionMode::Axum,
            "--tcp" => execution_mode = ExecutionMode::Tcp,
            "--host" => {
                if let Some(get_host) = args.get(i + 1) {
                    host = get_host.clone();
                    continue;
                }
                return Err("Host Missed".to_string());
            }
            "--port" => {
                if let Some(get_port) = args.get(i + 1) {
                    port = get_port.parse().unwrap();
                    continue;
                }
                return Err("Port Missed".to_string());
            }
            _ => {}
        }
    }

    Ok((runtime_mode, execution_mode, Addres { host, port }))
}

pub fn runtime_directories(runtime_mode: RuntimeMode) -> (PathBuf, PathBuf) {
    match runtime_mode {
        RuntimeMode::Production => (PathBuf::from("log_files"), PathBuf::from("server_files")),
        RuntimeMode::Test => (
            PathBuf::from("tests/log_files"),
            PathBuf::from("tests/server_files"),
        ),
    }
}

pub async fn ensure_runtime_directories(runtime_mode: RuntimeMode) -> Result<(), String> {
    let (log_directory, server_directory) = runtime_directories(runtime_mode);

    fs::create_dir_all(&log_directory)
        .await
        .map_err(|e| e.to_string())?;
    fs::create_dir_all(&server_directory)
        .await
        .map_err(|e| e.to_string())?;

    Ok(())
}

pub fn usage() -> String {
    [
        "Usage:",
        "",
        "=== Execution Modes ===",
        "  cargo run -- [OPTIONS] --host <HOST> --port <PORT>",
        "",
        "=== Options ===",
        "  --test            Run in test mode (uses tests/ directories)",
        "  --grpc            Run gRPC server (default: Default mode)",
        "  --axum            Run Axum HTTP server",
        "  --tcp             Run TCP server",
        "  --host <HOST>     Server hostname (required)",
        "  --port <PORT>     Server port (required)",
        "",
        "=== Examples ===",
        "  cargo run -- --host localhost --port 8080",
        "  cargo run -- --test --host localhost --port 8080",
        "  cargo run -- --grpc --host 0.0.0.0 --port 50051",
        "  cargo run -- --axum --host localhost --port 3000",
        "  cargo run -- --tcp --host localhost --port 9000",
        "",
    ]
    .join("\n")
}

pub fn get_history_test(log_root: PathBuf) -> String {
    log_root
        .join("history.log")
        .to_string_lossy()
        .into_owned()
        .to_string()
}

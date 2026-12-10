fn main() -> Result<(), Box<dyn std::error::Error>> {
    tonic_build::configure()
        .build_server(true)
        .build_client(true)
        .type_attribute(".filevault.DeleteResponse", "#[derive(serde::Serialize)]")
        .type_attribute(".filevault.UploadResponse", "#[derive(serde::Serialize)]")
        .type_attribute(".filevault.File", "#[derive(serde::Serialize)]")
        .type_attribute(".filevault.ListResponse", "#[derive(serde::Serialize)]")
        .type_attribute(".filevault.LoginResponse", "#[derive(serde::Serialize)]")
        .type_attribute(".filevault.RegisterResponse", "#[derive(serde::Serialize)]")
        .type_attribute(".filevault.ListRequest", "#[derive(serde::Deserialize)]")
        .type_attribute(".filevault.LoginRequest", "#[derive(serde::Deserialize)]")
        .type_attribute(
            ".filevault.LogWithTokenRequest",
            "#[derive(serde::Deserialize)]",
        )
        .type_attribute(".filevault.HealthyResponse", "#[derive(serde::Serialize)]")
        .type_attribute(
            ".filevault.RegisterRequest",
            "#[derive(serde::Deserialize)]",
        )
        .compile(&["proto/filevault.proto"], &["proto"])?;
    Ok(())
}

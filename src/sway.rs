pub async fn check() -> std::io::Result<bool> {
    Ok(tokio::process::Command::new("sway-isactive")
        .arg("1")
        .status()
        .await?
        .success())
}

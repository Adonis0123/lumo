use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};

/// Spawn the daemon as a detached background process on non-macOS platforms.
///
/// The daemon intentionally outlives the Tauri app — it must keep running to
/// receive OTLP telemetry and hook events from Claude Code sessions that
/// continue after the desktop UI is closed. This matches macOS behavior where
/// launchd keeps the daemon alive independently.
///
/// On next app launch, `DaemonManager::ensure_running()` discovers the
/// already-running daemon via health check and skips spawning.
pub async fn spawn_detached(
    binary_path: &Path,
    log_dir: &Path,
    home_dir: &Path,
) -> Result<()> {
    std::fs::create_dir_all(log_dir).context("Failed to create daemon log directory")?;

    let stdout_path = log_dir.join("daemon-stdout.log");
    let stderr_path = log_dir.join("daemon-stderr.log");

    let stdout_file = std::fs::File::create(&stdout_path)
        .with_context(|| format!("Failed to create {}", stdout_path.display()))?;
    let stderr_file = std::fs::File::create(&stderr_path)
        .with_context(|| format!("Failed to create {}", stderr_path.display()))?;

    let child = std::process::Command::new(binary_path)
        .env("HOME", home_dir)
        .stdout(stdout_file)
        .stderr(stderr_file)
        .spawn()
        .with_context(|| format!("Failed to spawn daemon: {}", binary_path.display()))?;

    log::info!("Spawned daemon process (pid={})", child.id());
    Ok(())
}

/// Kill a running daemon process. Ignores errors (process may not exist).
pub async fn kill_daemon(binary_path: &Path) -> Result<()> {
    let binary_name = binary_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("lumo-daemon");

    #[cfg(unix)]
    {
        let _ = tokio::process::Command::new("pkill")
            .args(["-f", binary_name])
            .output()
            .await;
    }

    #[cfg(windows)]
    {
        let _ = tokio::process::Command::new("taskkill")
            .args(["/F", "/IM", binary_name])
            .output()
            .await;
    }

    tokio::time::sleep(Duration::from_millis(500)).await;
    Ok(())
}

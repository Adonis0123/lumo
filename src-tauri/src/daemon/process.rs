use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use anyhow::{Context, Result};
use tokio::sync::Mutex;

/// Manages the daemon as a child process on non-macOS platforms.
///
/// On Linux, uses `PR_SET_PDEATHSIG` so the kernel automatically sends
/// SIGKILL to the daemon when the parent (Tauri app) process exits.
/// A `Drop` impl provides a belt-and-suspenders fallback.
pub struct DaemonChild {
    child: Arc<Mutex<Option<tokio::process::Child>>>,
    /// Cached PID for synchronous cleanup in `Drop`.
    pid: Arc<AtomicU32>,
}

impl DaemonChild {
    pub fn new() -> Self {
        Self {
            child: Arc::new(Mutex::new(None)),
            pid: Arc::new(AtomicU32::new(0)),
        }
    }

    /// Spawn the daemon binary as a child process.
    /// stdout/stderr are redirected to log files under `log_dir`.
    pub async fn spawn(
        &self,
        binary_path: &Path,
        log_dir: &Path,
        home_dir: &Path,
    ) -> Result<()> {
        // Ensure log directory exists.
        std::fs::create_dir_all(log_dir).context("Failed to create daemon log directory")?;

        let stdout_path = log_dir.join("daemon-stdout.log");
        let stderr_path = log_dir.join("daemon-stderr.log");

        let stdout_file = std::fs::File::create(&stdout_path)
            .with_context(|| format!("Failed to create {}", stdout_path.display()))?;
        let stderr_file = std::fs::File::create(&stderr_path)
            .with_context(|| format!("Failed to create {}", stderr_path.display()))?;

        let mut cmd = tokio::process::Command::new(binary_path);
        cmd.env("HOME", home_dir)
            .stdout(stdout_file)
            .stderr(stderr_file)
            .kill_on_drop(true);

        // On Linux, ask the kernel to SIGKILL the child when the parent dies.
        // This is the most reliable cleanup mechanism — no Drop or signal
        // handler needed.
        #[cfg(target_os = "linux")]
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }

        let child = cmd
            .spawn()
            .with_context(|| format!("Failed to spawn daemon: {}", binary_path.display()))?;

        let pid = child.id().unwrap_or(0);
        log::info!("Spawned daemon process (pid={})", pid);

        self.pid.store(pid, Ordering::Relaxed);
        let mut guard = self.child.lock().await;
        *guard = Some(child);
        Ok(())
    }

    /// Kill the running daemon child process, if any.
    pub async fn kill(&self) -> Result<()> {
        self.pid.store(0, Ordering::Relaxed);
        let mut guard = self.child.lock().await;
        if let Some(ref mut child) = *guard {
            child.kill().await.context("Failed to kill daemon process")?;
            child
                .wait()
                .await
                .context("Failed to wait on daemon process")?;
            log::info!("Daemon child process terminated");
        }
        *guard = None;
        Ok(())
    }
}

impl Drop for DaemonChild {
    fn drop(&mut self) {
        let pid = self.pid.load(Ordering::Relaxed);
        if pid == 0 {
            return;
        }

        // Fallback: synchronous kill in case PR_SET_PDEATHSIG is not available.
        #[cfg(unix)]
        unsafe {
            libc::kill(pid as i32, libc::SIGKILL);
        }

        #[cfg(windows)]
        {
            let _ = std::process::Command::new("taskkill")
                .args(["/F", "/PID", &pid.to_string()])
                .output();
        }
    }
}

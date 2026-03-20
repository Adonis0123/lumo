mod health;
mod manager;

#[cfg(target_os = "macos")]
mod plist;

#[cfg(not(target_os = "macos"))]
mod process;

pub use health::check_daemon_health;
pub use manager::DaemonManager;

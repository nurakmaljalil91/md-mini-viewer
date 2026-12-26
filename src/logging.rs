use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use directories::ProjectDirs;

/// Return the path to the crash log file in the OS app data directory.
pub fn crash_log_path() -> Option<PathBuf> {
    let dirs = ProjectDirs::from("dev", "md-mini-viewer", "md-mini-viewer")?;
    Some(dirs.data_local_dir().join("crash.log"))
}

/// Install a panic hook that appends crash details to `crash.log` while preserving
/// the default panic output on stderr.
pub fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(path) = crash_log_path() {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
                let ts = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let location = info
                    .location()
                    .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                    .unwrap_or_else(|| "unknown".to_string());
                let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
                    (*s).to_string()
                } else if let Some(s) = info.payload().downcast_ref::<String>() {
                    s.clone()
                } else {
                    "non-string panic payload".to_string()
                };
                let _ = writeln!(
                    file,
                    "[{ts}] md-mini-viewer v{} panicked at {location}: {payload}",
                    env!("CARGO_PKG_VERSION")
                );
            }
        }
        default_hook(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_crash_log_path() {
        let path = crash_log_path();
        assert!(path.is_some());
        assert!(path.unwrap().ends_with("crash.log"));
    }
}

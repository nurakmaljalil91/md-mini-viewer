pub mod local;
pub mod ssh;

use async_trait::async_trait;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum VaultError {
    #[error("invalid vault path: {0}")]
    InvalidPath(String),

    #[error("path escapes vault root: {0}")]
    PathTraversal(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("already exists: {0}")]
    AlreadyExists(String),

    #[error("ssh error: {0}")]
    Ssh(String),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionState {
    Local,
    Disconnected,
    Connecting,
    Connected,
    Reconnecting,
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    /// Vault-relative normalized forward-slash path (e.g. `notes/daily.md`).
    pub path: String,
    /// File or directory name (e.g. `daily.md`).
    pub name: String,
    pub is_dir: bool,
    pub modified_unix: Option<i64>,
    pub size: Option<u64>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchMatch {
    pub path: String,
    pub line_number: usize,
    pub line_text: String,
}

#[allow(dead_code)]
#[async_trait]
pub trait VaultBackend: Send + Sync {
    /// Human-readable label for the status bar / vault switcher.
    fn label(&self) -> String;

    /// Current connection state (`Local` for local vaults, live state for SSH).
    fn connection_state(&self) -> ConnectionState {
        ConnectionState::Local
    }

    /// List direct children of a vault-relative directory (`""` for vault root).
    async fn list_dir(&self, path: &str) -> Result<Vec<FileEntry>, VaultError>;

    /// List all `.md` files recursively as normalized vault-relative paths.
    async fn list_all_markdown(&self) -> Result<Vec<String>, VaultError>;

    /// Read a UTF-8 file at a vault-relative path.
    async fn read_file(&self, path: &str) -> Result<String, VaultError>;

    /// Return the file's last-modified Unix timestamp in seconds (used for conflict detection).
    async fn stat_mtime(&self, path: &str) -> Result<Option<i64>, VaultError>;

    /// Write UTF-8 content to a vault-relative path, creating parent dirs if needed.
    async fn write_file(&self, path: &str, content: &str) -> Result<(), VaultError>;

    /// Create a new empty file (fails if it already exists).
    async fn create_file(&self, path: &str) -> Result<(), VaultError>;

    /// Create a new directory (and parents if needed).
    async fn create_dir(&self, path: &str) -> Result<(), VaultError>;

    /// Rename or move a file/directory within the vault.
    async fn rename(&self, from: &str, to: &str) -> Result<(), VaultError>;

    /// Delete a file or directory within the vault.
    async fn delete(&self, path: &str) -> Result<(), VaultError>;

    /// Case-insensitive substring search across all markdown files in the vault.
    async fn search(&self, query: &str) -> Result<Vec<SearchMatch>, VaultError>;
}

/// Normalize a vault-relative path to forward slashes and reject traversal or absolute paths.
///
/// An empty string or `"."` normalizes to `""` (the vault root).
pub fn normalize_vault_path(raw: &str) -> Result<String, VaultError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "." {
        return Ok(String::new());
    }

    let replaced = trimmed.replace('\\', "/");

    // Reject absolute paths (POSIX `/...` or Windows drive `C:/...`).
    if replaced.starts_with('/') {
        return Err(VaultError::InvalidPath(raw.to_string()));
    }
    if replaced.len() >= 2 && replaced.as_bytes()[1] == b':' {
        return Err(VaultError::InvalidPath(raw.to_string()));
    }

    let mut segments: Vec<&str> = Vec::new();
    for segment in replaced.split('/') {
        match segment {
            "" | "." => continue,
            ".." => return Err(VaultError::PathTraversal(raw.to_string())),
            part => segments.push(part),
        }
    }

    Ok(segments.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_valid_paths() {
        assert_eq!(normalize_vault_path("").unwrap(), "");
        assert_eq!(normalize_vault_path(".").unwrap(), "");
        assert_eq!(
            normalize_vault_path("notes/daily.md").unwrap(),
            "notes/daily.md"
        );
        assert_eq!(
            normalize_vault_path(r"notes\daily\2026.md").unwrap(),
            "notes/daily/2026.md"
        );
        assert_eq!(
            normalize_vault_path("./notes//sub/file.md/").unwrap(),
            "notes/sub/file.md"
        );
    }

    #[test]
    fn rejects_traversal_and_absolute_paths() {
        assert!(matches!(
            normalize_vault_path("../secret.md"),
            Err(VaultError::PathTraversal(_))
        ));
        assert!(matches!(
            normalize_vault_path("notes/../../secret.md"),
            Err(VaultError::PathTraversal(_))
        ));
        assert!(matches!(
            normalize_vault_path("/etc/passwd"),
            Err(VaultError::InvalidPath(_))
        ));
        assert!(matches!(
            normalize_vault_path(r"C:\Windows\System32"),
            Err(VaultError::InvalidPath(_))
        ));
    }
}

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use async_trait::async_trait;
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::fs;
use tokio::sync::mpsc;

use super::{FileEntry, SearchMatch, VaultBackend, VaultError, normalize_vault_path};

/// Local filesystem implementation of [`VaultBackend`].
#[derive(Debug, Clone)]
pub struct LocalBackend {
    root: PathBuf,
}

impl LocalBackend {
    pub fn new(root: PathBuf) -> Result<Self, VaultError> {
        if !root.exists() {
            return Err(VaultError::NotFound(root.display().to_string()));
        }
        let canonical = std::fs::canonicalize(&root).unwrap_or(root);
        Ok(Self { root: canonical })
    }

    #[allow(dead_code)]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Start watching the local vault directory for external filesystem changes.
    ///
    /// Keep the returned [`RecommendedWatcher`] alive for as long as watching is desired.
    pub fn watch(&self) -> Result<(RecommendedWatcher, mpsc::UnboundedReceiver<()>), VaultError> {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut watcher = notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
            if let Ok(event) = res {
                use notify::EventKind;
                if matches!(
                    event.kind,
                    EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(_)
                ) {
                    let _ = tx.send(());
                }
            }
        })
        .map_err(|e| VaultError::Io(std::io::Error::other(e.to_string())))?;

        watcher
            .watch(&self.root, RecursiveMode::Recursive)
            .map_err(|e| VaultError::Io(std::io::Error::other(e.to_string())))?;

        Ok((watcher, rx))
    }

    fn resolve(&self, vault_path: &str) -> Result<PathBuf, VaultError> {
        let normalized = normalize_vault_path(vault_path)?;
        if normalized.is_empty() {
            return Ok(self.root.clone());
        }
        let mut full = self.root.clone();
        for part in normalized.split('/') {
            full.push(part);
        }
        Ok(full)
    }

    fn to_vault_path(&self, full: &Path) -> Option<String> {
        let rel = full.strip_prefix(&self.root).ok()?;
        let parts: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        Some(parts.join("/"))
    }
}

fn should_skip_entry(name: &str) -> bool {
    name.starts_with('.') || name == "target" || name == "node_modules"
}

#[allow(dead_code)]
fn is_markdown_path(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown"))
}

#[async_trait]
impl VaultBackend for LocalBackend {
    fn label(&self) -> String {
        self.root
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| format!("Local: {s}"))
            .unwrap_or_else(|| format!("Local: {}", self.root.display()))
    }

    async fn list_dir(&self, path: &str) -> Result<Vec<FileEntry>, VaultError> {
        let dir_path = self.resolve(path)?;
        let mut read_dir = fs::read_dir(&dir_path).await.map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                VaultError::NotFound(path.to_string())
            } else {
                VaultError::Io(e)
            }
        })?;

        let mut entries = Vec::new();
        while let Some(entry) = read_dir.next_entry().await? {
            let name = entry.file_name().to_string_lossy().into_owned();
            if should_skip_entry(&name) {
                continue;
            }

            let entry_path = entry.path();
            let Some(vault_rel) = self.to_vault_path(&entry_path) else {
                continue;
            };

            let meta = entry.metadata().await?;
            let modified_unix = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64);

            entries.push(FileEntry {
                path: vault_rel,
                name,
                is_dir: meta.is_dir(),
                modified_unix,
                size: if meta.is_file() {
                    Some(meta.len())
                } else {
                    None
                },
            });
        }

        // Directories first, then alphabetical (case-insensitive).
        entries.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });

        Ok(entries)
    }

    async fn list_all_markdown(&self) -> Result<Vec<String>, VaultError> {
        let mut results = Vec::new();
        let mut stack = vec![String::new()];

        while let Some(dir) = stack.pop() {
            let entries = self.list_dir(&dir).await?;
            for entry in entries {
                if entry.is_dir {
                    stack.push(entry.path);
                } else if is_markdown_path(&entry.path) {
                    results.push(entry.path);
                }
            }
        }

        results.sort_by_key(|p| p.to_lowercase());
        Ok(results)
    }

    async fn read_file(&self, path: &str) -> Result<String, VaultError> {
        let full = self.resolve(path)?;
        fs::read_to_string(&full).await.map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                VaultError::NotFound(path.to_string())
            } else {
                VaultError::Io(e)
            }
        })
    }

    async fn stat_mtime(&self, path: &str) -> Result<Option<i64>, VaultError> {
        let full = self.resolve(path)?;
        match fs::metadata(&full).await {
            Ok(meta) => Ok(meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(VaultError::Io(e)),
        }
    }

    async fn write_file(&self, path: &str, content: &str) -> Result<(), VaultError> {
        let full = self.resolve(path)?;
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).await?;
        }
        fs::write(&full, content).await?;
        Ok(())
    }

    async fn create_file(&self, path: &str) -> Result<(), VaultError> {
        let full = self.resolve(path)?;
        if full.exists() {
            return Err(VaultError::AlreadyExists(path.to_string()));
        }
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).await?;
        }
        fs::write(&full, "").await?;
        Ok(())
    }

    async fn create_dir(&self, path: &str) -> Result<(), VaultError> {
        let full = self.resolve(path)?;
        fs::create_dir_all(&full).await?;
        Ok(())
    }

    async fn rename(&self, from: &str, to: &str) -> Result<(), VaultError> {
        let from_full = self.resolve(from)?;
        let to_full = self.resolve(to)?;
        if !from_full.exists() {
            return Err(VaultError::NotFound(from.to_string()));
        }
        if let Some(parent) = to_full.parent() {
            fs::create_dir_all(parent).await?;
        }
        fs::rename(&from_full, &to_full).await?;
        Ok(())
    }

    async fn delete(&self, path: &str) -> Result<(), VaultError> {
        let normalized = normalize_vault_path(path)?;
        if normalized.is_empty() {
            return Err(VaultError::InvalidPath(
                "cannot delete vault root".to_string(),
            ));
        }
        let full = self.resolve(&normalized)?;
        if !full.exists() {
            return Err(VaultError::NotFound(path.to_string()));
        }
        if full.is_dir() {
            fs::remove_dir_all(&full).await?;
        } else {
            fs::remove_file(&full).await?;
        }
        Ok(())
    }

    async fn search(&self, query: &str) -> Result<Vec<SearchMatch>, VaultError> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return Ok(Vec::new());
        }

        let files = self.list_all_markdown().await?;
        let mut matches = Vec::new();

        for path in files {
            if let Ok(content) = self.read_file(&path).await {
                for (idx, line) in content.lines().enumerate() {
                    if line.to_lowercase().contains(&needle) {
                        matches.push(SearchMatch {
                            path: path.clone(),
                            line_number: idx + 1,
                            line_text: line.trim().to_string(),
                        });
                    }
                }
            }
        }

        Ok(matches)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn local_backend_crud_and_search() {
        let dir = tempdir().unwrap();
        let backend = LocalBackend::new(dir.path().to_path_buf()).unwrap();

        backend.create_dir("notes/daily").await.unwrap();
        backend.create_file("notes/daily/today.md").await.unwrap();
        backend
            .write_file("notes/daily/today.md", "# Hello\nThis is a GPUI note.")
            .await
            .unwrap();

        let text = backend.read_file("notes/daily/today.md").await.unwrap();
        assert!(text.contains("GPUI note"));

        let root_entries = backend.list_dir("").await.unwrap();
        assert_eq!(root_entries.len(), 1);
        assert!(root_entries[0].is_dir);
        assert_eq!(root_entries[0].path, "notes");

        let all_md = backend.list_all_markdown().await.unwrap();
        assert_eq!(all_md, vec!["notes/daily/today.md"]);

        let hits = backend.search("gpui").await.unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].line_number, 2);

        backend
            .rename("notes/daily/today.md", "notes/daily/renamed.md")
            .await
            .unwrap();
        assert!(backend.read_file("notes/daily/today.md").await.is_err());
        assert!(backend.read_file("notes/daily/renamed.md").await.is_ok());

        backend.delete("notes/daily/renamed.md").await.unwrap();
        assert!(backend.list_all_markdown().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn local_backend_blocks_path_traversal() {
        let dir = tempdir().unwrap();
        let backend = LocalBackend::new(dir.path().to_path_buf()).unwrap();
        assert!(backend.read_file("../outside.md").await.is_err());
        assert!(backend.delete("").await.is_err());
    }

    #[tokio::test]
    async fn local_backend_stat_mtime_and_watcher() {
        let dir = tempdir().unwrap();
        let backend = LocalBackend::new(dir.path().to_path_buf()).unwrap();

        assert_eq!(backend.stat_mtime("missing.md").await.unwrap(), None);

        let (_watcher, mut rx) = backend.watch().unwrap();
        backend.write_file("note.md", "# Test").await.unwrap();
        assert!(backend.stat_mtime("note.md").await.unwrap().is_some());

        // Watcher should receive at least one change notification.
        let notified = tokio::time::timeout(std::time::Duration::from_secs(2), rx.recv()).await;
        assert!(notified.is_ok());
    }
}

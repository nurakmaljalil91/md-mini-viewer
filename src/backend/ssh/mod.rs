pub mod auth;
pub mod config;

use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use async_trait::async_trait;
use russh::ChannelMsg;
use russh::client::{self, Handle};
use russh::keys::known_hosts::{check_known_hosts, learn_known_hosts};
use russh::keys::{HashAlg, PublicKeyOrCertificate};
use russh_sftp::client::SftpSession;
use thiserror::Error;
use tokio::sync::Mutex;

use crate::backend::{
    ConnectionState, FileEntry, SearchMatch, VaultBackend, VaultError, normalize_vault_path,
};

#[derive(Debug, Error)]
pub enum SshError {
    #[error("unknown host key for {host}:{port} ({key_type} {fingerprint})")]
    HostKeyUnknown {
        host: String,
        port: u16,
        key_type: String,
        fingerprint: String,
    },

    #[error(
        "HOST KEY MISMATCH for {host}:{port}! Server presented {fingerprint}. Connection refused for security."
    )]
    HostKeyMismatch {
        host: String,
        port: u16,
        fingerprint: String,
    },

    #[error("authentication failed: {0}")]
    Auth(String),

    #[error("connection failed: {0}")]
    Connect(String),

    #[error("sftp error: {0}")]
    Sftp(String),
}

/// Parameters required to connect to a remote SSH/SFTP vault.
#[derive(Clone)]
pub struct SshConnectParams {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub remote_path: String,
    pub identity_file: Option<String>,
    pub password: Option<String>,
    pub passphrase: Option<String>,
    pub save_secret_to_keychain: bool,
    /// When the user approves an unknown host key in the UI, pass its SHA-256
    /// fingerprint here so `check_server_key` verifies and records it in `~/.ssh/known_hosts`.
    pub trust_fingerprint: Option<String>,
}

impl std::fmt::Debug for SshConnectParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never log passwords or passphrases.
        f.debug_struct("SshConnectParams")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("remote_path", &self.remote_path)
            .field("identity_file", &self.identity_file)
            .field("has_password", &self.password.is_some())
            .field("has_passphrase", &self.passphrase.is_some())
            .finish()
    }
}

#[derive(Debug, Clone)]
enum HostKeyCheckOutcome {
    Trusted,
    Unknown {
        key_type: String,
        fingerprint: String,
    },
    Mismatch {
        fingerprint: String,
    },
}

pub struct ClientHandler {
    host: String,
    port: u16,
    trust_fingerprint: Option<String>,
    outcome: Arc<StdMutex<HostKeyCheckOutcome>>,
}

impl client::Handler for ClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let pubkey = match server_public_key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key,
            PublicKeyOrCertificate::Certificate(cert) => {
                // Reject raw certs unless known_hosts supports them explicitly.
                if let Ok(mut guard) = self.outcome.lock() {
                    *guard = HostKeyCheckOutcome::Unknown {
                        key_type: cert.algorithm().to_string(),
                        fingerprint: cert.public_key().fingerprint(HashAlg::Sha256).to_string(),
                    };
                }
                return Ok(false);
            }
        };

        let fingerprint = pubkey.fingerprint(HashAlg::Sha256).to_string();
        let key_type = pubkey.algorithm().to_string();

        match check_known_hosts(&self.host, self.port, pubkey) {
            Ok(true) => {
                if let Ok(mut guard) = self.outcome.lock() {
                    *guard = HostKeyCheckOutcome::Trusted;
                }
                Ok(true)
            }
            Ok(false) => {
                // Unknown host: only accept if the user explicitly approved this exact fingerprint.
                if self.trust_fingerprint.as_deref() == Some(fingerprint.as_str()) {
                    let _ = learn_known_hosts(&self.host, self.port, pubkey);
                    if let Ok(mut guard) = self.outcome.lock() {
                        *guard = HostKeyCheckOutcome::Trusted;
                    }
                    Ok(true)
                } else {
                    if let Ok(mut guard) = self.outcome.lock() {
                        *guard = HostKeyCheckOutcome::Unknown {
                            key_type,
                            fingerprint,
                        };
                    }
                    Ok(false)
                }
            }
            Err(_) => {
                // KeyChanged or corrupted known_hosts entry: hard-fail for security.
                if let Ok(mut guard) = self.outcome.lock() {
                    *guard = HostKeyCheckOutcome::Mismatch { fingerprint };
                }
                Ok(false)
            }
        }
    }
}

struct ActiveSession {
    handle: Handle<ClientHandler>,
    sftp: Arc<SftpSession>,
}

/// SSH/SFTP implementation of [`VaultBackend`] using pure-Rust `russh` + `russh-sftp`.
pub struct SshBackend {
    params: SshConnectParams,
    remote_root: String,
    state: Arc<StdMutex<ConnectionState>>,
    session: Arc<Mutex<Option<ActiveSession>>>,
}

impl SshBackend {
    /// Establish a new SSH + SFTP connection and verify the remote vault root exists.
    pub async fn connect(params: SshConnectParams) -> Result<Self, SshError> {
        let remote_root = normalize_remote_root(&params.remote_path);
        let state = Arc::new(StdMutex::new(ConnectionState::Connecting));

        let active = establish_session(&params).await.inspect_err(|err| {
            if let Ok(mut s) = state.lock() {
                *s = ConnectionState::Error(err.to_string());
            }
        })?;

        // Verify remote root is reachable.
        if let Err(e) = active.sftp.metadata(&remote_root).await {
            if let Ok(mut s) = state.lock() {
                *s = ConnectionState::Error(format!("Remote path not accessible: {e}"));
            }
            return Err(SshError::Sftp(format!(
                "remote vault path '{remote_root}' is not accessible: {e}"
            )));
        }

        if let Ok(mut s) = state.lock() {
            *s = ConnectionState::Connected;
        }

        Ok(Self {
            params,
            remote_root,
            state,
            session: Arc::new(Mutex::new(Some(active))),
        })
    }

    fn set_state(&self, new_state: ConnectionState) {
        if let Ok(mut s) = self.state.lock() {
            *s = new_state;
        }
    }

    fn resolve_remote(&self, vault_path: &str) -> Result<String, VaultError> {
        resolve_remote_path(&self.remote_root, vault_path)
    }

    async fn reconnect(&self) -> Result<(), VaultError> {
        self.set_state(ConnectionState::Reconnecting);
        let mut guard = self.session.lock().await;
        *guard = None;
        match establish_session(&self.params).await {
            Ok(active) => {
                *guard = Some(active);
                self.set_state(ConnectionState::Connected);
                Ok(())
            }
            Err(err) => {
                self.set_state(ConnectionState::Error(err.to_string()));
                Err(VaultError::Ssh(err.to_string()))
            }
        }
    }

    /// Run an async SFTP operation with one automatic reconnect retry on transport failure.
    async fn with_sftp<F, Fut, T>(&self, mut op: F) -> Result<T, VaultError>
    where
        F: FnMut(Arc<SftpSession>) -> Fut,
        Fut: std::future::Future<Output = Result<T, VaultError>>,
    {
        for attempt in 0..2 {
            let sftp = {
                let guard = self.session.lock().await;
                guard.as_ref().map(|a| a.sftp.clone())
            };

            let sftp = match sftp {
                Some(s) => s,
                None => {
                    self.reconnect().await?;
                    let guard = self.session.lock().await;
                    guard
                        .as_ref()
                        .map(|a| a.sftp.clone())
                        .ok_or_else(|| VaultError::Ssh("not connected".to_string()))?
                }
            };

            match op(sftp).await {
                Ok(val) => {
                    self.set_state(ConnectionState::Connected);
                    return Ok(val);
                }
                Err(VaultError::Ssh(_)) if attempt == 0 => {
                    // Drop and reconnect once on transport/channel failure.
                    self.reconnect().await?;
                }
                Err(err) => return Err(err),
            }
        }

        Err(VaultError::Ssh("reconnect failed".to_string()))
    }
}

async fn establish_session(params: &SshConnectParams) -> Result<ActiveSession, SshError> {
    let mut config = client::Config::default();
    config.keepalive_interval = Some(Duration::from_secs(30));
    config.keepalive_max = 3;
    let config = Arc::new(config);

    let outcome = Arc::new(StdMutex::new(HostKeyCheckOutcome::Trusted));
    let handler = ClientHandler {
        host: params.host.clone(),
        port: params.port,
        trust_fingerprint: params.trust_fingerprint.clone(),
        outcome: outcome.clone(),
    };

    let addr = (params.host.as_str(), params.port);
    let mut handle = match client::connect(config, addr, handler).await {
        Ok(h) => h,
        Err(err) => {
            if let Ok(guard) = outcome.lock() {
                match &*guard {
                    HostKeyCheckOutcome::Unknown {
                        key_type,
                        fingerprint,
                    } => {
                        return Err(SshError::HostKeyUnknown {
                            host: params.host.clone(),
                            port: params.port,
                            key_type: key_type.clone(),
                            fingerprint: fingerprint.clone(),
                        });
                    }
                    HostKeyCheckOutcome::Mismatch { fingerprint } => {
                        return Err(SshError::HostKeyMismatch {
                            host: params.host.clone(),
                            port: params.port,
                            fingerprint: fingerprint.clone(),
                        });
                    }
                    HostKeyCheckOutcome::Trusted => {}
                }
            }
            return Err(SshError::Connect(err.to_string()));
        }
    };

    auth::authenticate_session(&mut handle, params).await?;

    let channel = handle
        .channel_open_session()
        .await
        .map_err(|e| SshError::Sftp(format!("failed to open SSH session channel: {e}")))?;
    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(|e| SshError::Sftp(format!("failed to start SFTP subsystem: {e}")))?;

    let sftp = SftpSession::new(channel.into_stream())
        .await
        .map_err(|e| SshError::Sftp(format!("failed to initialize SFTP session: {e}")))?;

    Ok(ActiveSession {
        handle,
        sftp: Arc::new(sftp),
    })
}

fn should_skip_entry(name: &str) -> bool {
    name == "."
        || name == ".."
        || name.starts_with('.')
        || name == "target"
        || name == "node_modules"
}

fn is_markdown_path(path: &str) -> bool {
    let lower = path.to_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown")
}

/// Normalize the remote root directory (POSIX forward slashes, no trailing slash unless `/`).
pub fn normalize_remote_root(raw: &str) -> String {
    let trimmed = raw.trim().replace('\\', "/");
    if trimmed.is_empty() || trimmed == "." {
        return ".".to_string();
    }
    if trimmed == "/" {
        return "/".to_string();
    }
    trimmed.trim_end_matches('/').to_string()
}

/// Resolve a vault-relative normalized path against a POSIX remote root.
pub fn resolve_remote_path(remote_root: &str, vault_path: &str) -> Result<String, VaultError> {
    let normalized = normalize_vault_path(vault_path)?;
    if normalized.is_empty() {
        return Ok(remote_root.to_string());
    }
    if remote_root == "/" {
        Ok(format!("/{normalized}"))
    } else {
        Ok(format!("{remote_root}/{normalized}"))
    }
}

/// Safely single-quote a string for POSIX `sh` execution over SSH `exec`.
pub fn shell_escape(arg: &str) -> String {
    let escaped = arg.replace('\'', r"'\''");
    format!("'{escaped}'")
}

#[async_trait]
impl VaultBackend for SshBackend {
    fn label(&self) -> String {
        format!(
            "SSH: {}@{}:{}",
            self.params.username, self.params.host, self.remote_root
        )
    }

    fn connection_state(&self) -> ConnectionState {
        self.state
            .lock()
            .map(|s| s.clone())
            .unwrap_or(ConnectionState::Disconnected)
    }

    async fn list_dir(&self, path: &str) -> Result<Vec<FileEntry>, VaultError> {
        let normalized_dir = normalize_vault_path(path)?;
        let remote_dir = self.resolve_remote(&normalized_dir)?;

        self.with_sftp(|sftp| {
            let remote_dir = remote_dir.clone();
            let normalized_dir = normalized_dir.clone();
            async move {
                let read_dir = sftp
                    .read_dir(&remote_dir)
                    .await
                    .map_err(|e| VaultError::Ssh(e.to_string()))?;

                let mut entries = Vec::new();
                for entry in read_dir {
                    let name = entry.file_name();
                    if should_skip_entry(&name) {
                        continue;
                    }
                    let is_dir = entry.file_type().is_dir();
                    let meta = entry.metadata();
                    let vault_rel = if normalized_dir.is_empty() {
                        name.clone()
                    } else {
                        format!("{normalized_dir}/{name}")
                    };

                    entries.push(FileEntry {
                        path: vault_rel,
                        name,
                        is_dir,
                        modified_unix: meta.mtime.map(|m| m as i64),
                        size: if is_dir { None } else { meta.size },
                    });
                }

                entries.sort_by(|a, b| {
                    b.is_dir
                        .cmp(&a.is_dir)
                        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                });

                Ok(entries)
            }
        })
        .await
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
        let remote = self.resolve_remote(path)?;
        self.with_sftp(|sftp| {
            let remote = remote.clone();
            async move {
                let bytes = sftp
                    .read(&remote)
                    .await
                    .map_err(|e| VaultError::Ssh(e.to_string()))?;
                String::from_utf8(bytes)
                    .map_err(|e| VaultError::Ssh(format!("file is not valid UTF-8: {e}")))
            }
        })
        .await
    }

    async fn stat_mtime(&self, path: &str) -> Result<Option<i64>, VaultError> {
        let remote = self.resolve_remote(path)?;
        self.with_sftp(|sftp| {
            let remote = remote.clone();
            async move {
                match sftp.metadata(&remote).await {
                    Ok(meta) => Ok(meta.mtime.map(|m| m as i64)),
                    Err(_) => Ok(None),
                }
            }
        })
        .await
    }

    async fn write_file(&self, path: &str, content: &str) -> Result<(), VaultError> {
        let remote = self.resolve_remote(path)?;
        let data = content.as_bytes().to_vec();
        self.with_sftp(|sftp| {
            let remote = remote.clone();
            let data = data.clone();
            async move {
                sftp.write(&remote, &data)
                    .await
                    .map_err(|e| VaultError::Ssh(e.to_string()))
            }
        })
        .await
    }

    async fn create_file(&self, path: &str) -> Result<(), VaultError> {
        let remote = self.resolve_remote(path)?;
        self.with_sftp(|sftp| {
            let remote = remote.clone();
            async move {
                if sftp.metadata(&remote).await.is_ok() {
                    return Err(VaultError::AlreadyExists(remote));
                }
                sftp.write(&remote, b"")
                    .await
                    .map_err(|e| VaultError::Ssh(e.to_string()))
            }
        })
        .await
    }

    async fn create_dir(&self, path: &str) -> Result<(), VaultError> {
        let remote = self.resolve_remote(path)?;
        self.with_sftp(|sftp| {
            let remote = remote.clone();
            async move {
                sftp.create_dir(&remote)
                    .await
                    .map_err(|e| VaultError::Ssh(e.to_string()))
            }
        })
        .await
    }

    async fn rename(&self, from: &str, to: &str) -> Result<(), VaultError> {
        let from_remote = self.resolve_remote(from)?;
        let to_remote = self.resolve_remote(to)?;
        self.with_sftp(|sftp| {
            let from_remote = from_remote.clone();
            let to_remote = to_remote.clone();
            async move {
                sftp.rename(&from_remote, &to_remote)
                    .await
                    .map_err(|e| VaultError::Ssh(e.to_string()))
            }
        })
        .await
    }

    async fn delete(&self, path: &str) -> Result<(), VaultError> {
        let normalized = normalize_vault_path(path)?;
        if normalized.is_empty() {
            return Err(VaultError::InvalidPath(
                "cannot delete vault root".to_string(),
            ));
        }
        let remote = self.resolve_remote(&normalized)?;
        self.with_sftp(|sftp| {
            let remote = remote.clone();
            async move {
                let meta = sftp
                    .metadata(&remote)
                    .await
                    .map_err(|e| VaultError::Ssh(e.to_string()))?;
                if meta.is_dir() {
                    sftp.remove_dir(&remote)
                        .await
                        .map_err(|e| VaultError::Ssh(e.to_string()))
                } else {
                    sftp.remove_file(&remote)
                        .await
                        .map_err(|e| VaultError::Ssh(e.to_string()))
                }
            }
        })
        .await
    }

    async fn search(&self, query: &str) -> Result<Vec<SearchMatch>, VaultError> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }

        // Fast remote search via SSH `exec` channel (rg with grep fallback).
        let q = shell_escape(trimmed);
        let root = shell_escape(&self.remote_root);
        let cmd = format!(
            "cd {root} && (rg --line-number --no-heading -i -g '*.md' -- {q} . 2>/dev/null || grep -rnI -i --include='*.md' -- {q} . 2>/dev/null)"
        );

        let guard = self.session.lock().await;
        let active = guard
            .as_ref()
            .ok_or_else(|| VaultError::Ssh("not connected".to_string()))?;

        let mut channel = active
            .handle
            .channel_open_session()
            .await
            .map_err(|e| VaultError::Ssh(e.to_string()))?;
        channel
            .exec(true, cmd)
            .await
            .map_err(|e| VaultError::Ssh(e.to_string()))?;

        let mut output = Vec::new();
        while let Some(msg) = channel.wait().await {
            if let ChannelMsg::Data { data } = msg {
                output.extend_from_slice(&data);
            }
        }

        let stdout = String::from_utf8_lossy(&output);
        let mut matches = Vec::new();
        for line in stdout.lines() {
            let mut parts = line.splitn(3, ':');
            let (Some(raw_path), Some(line_num_str), Some(text)) =
                (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let Ok(line_number) = line_num_str.parse::<usize>() else {
                continue;
            };
            let rel = raw_path.strip_prefix("./").unwrap_or(raw_path);
            if let Ok(norm) = normalize_vault_path(rel) {
                matches.push(SearchMatch {
                    path: norm,
                    line_number,
                    line_text: text.trim().to_string(),
                });
            }
        }

        Ok(matches)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_and_resolves_remote_posix_paths() {
        assert_eq!(
            normalize_remote_root("/home/alice/notes/"),
            "/home/alice/notes"
        );
        assert_eq!(normalize_remote_root("/"), "/");
        assert_eq!(normalize_remote_root(""), ".");

        assert_eq!(
            resolve_remote_path("/home/alice/notes", "daily/today.md").unwrap(),
            "/home/alice/notes/daily/today.md"
        );
        assert_eq!(
            resolve_remote_path("/home/alice/notes", "").unwrap(),
            "/home/alice/notes"
        );
        assert!(resolve_remote_path("/home/alice/notes", "../etc/passwd").is_err());
    }

    #[test]
    fn shell_escapes_single_quotes_safely() {
        assert_eq!(shell_escape("hello world"), "'hello world'");
        assert_eq!(shell_escape("it's $(rm -rf /)"), r"'it'\''s $(rm -rf /)'");
    }
}

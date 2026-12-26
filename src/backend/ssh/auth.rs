use std::path::{Path, PathBuf};
use std::sync::Arc;

use russh::client::Handle;
use russh::keys::{PrivateKeyWithHashAlg, load_secret_key};

use super::{ClientHandler, SshConnectParams, SshError};

const KEYRING_SERVICE: &str = "md-mini-viewer-ssh";

fn keyring_account(username: &str, host: &str, port: u16) -> String {
    format!("{username}@{host}:{port}")
}

/// Store a password or key passphrase in the native OS keychain.
pub fn store_secret(username: &str, host: &str, port: u16, secret: &str) -> Result<(), SshError> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, &keyring_account(username, host, port))
        .map_err(|e| SshError::Auth(format!("keychain unavailable: {e}")))?;
    entry
        .set_password(secret)
        .map_err(|e| SshError::Auth(format!("failed to save secret to keychain: {e}")))
}

/// Load a previously saved password or key passphrase from the native OS keychain.
pub fn load_secret(username: &str, host: &str, port: u16) -> Option<String> {
    let entry =
        keyring::Entry::new(KEYRING_SERVICE, &keyring_account(username, host, port)).ok()?;
    entry.get_password().ok()
}

/// Expand leading `~/` to the user's home directory.
pub fn expand_tilde(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\"))
        && let Some(home) = directories::UserDirs::new().map(|u| u.home_dir().to_path_buf())
    {
        return home.join(rest);
    }
    PathBuf::from(path)
}

fn default_identity_files() -> Vec<PathBuf> {
    let Some(home) = directories::UserDirs::new().map(|u| u.home_dir().to_path_buf()) else {
        return Vec::new();
    };
    let ssh_dir = home.join(".ssh");
    ["id_ed25519", "id_ecdsa", "id_rsa"]
        .into_iter()
        .map(|name| ssh_dir.join(name))
        .filter(|p| p.exists())
        .collect()
}

/// Authenticate an open `russh` session in standard SSH priority order:
/// 1. SSH Agent (OpenSSH named pipe on Windows, `SSH_AUTH_SOCK` on Unix)
/// 2. Private key file (configured `identity_file` or default `~/.ssh/id_*`)
/// 3. Password (provided or loaded from OS keychain)
pub async fn authenticate_session(
    session: &mut Handle<ClientHandler>,
    params: &SshConnectParams,
) -> Result<(), SshError> {
    // 1. Try SSH Agent first.
    if try_ssh_agent(session, &params.username).await {
        return Ok(());
    }

    // 2. Try configured or default private key files.
    let mut key_paths = Vec::new();
    if let Some(custom) = params
        .identity_file
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        key_paths.push(expand_tilde(custom));
    }
    key_paths.extend(default_identity_files());

    let keychain_secret = load_secret(&params.username, &params.host, params.port);
    let effective_passphrase = params
        .passphrase
        .as_deref()
        .filter(|s| !s.is_empty())
        .or(keychain_secret.as_deref());

    let best_hash = session
        .best_supported_rsa_hash()
        .await
        .ok()
        .flatten()
        .flatten();

    for key_path in key_paths {
        if try_key_file(
            session,
            &params.username,
            &key_path,
            effective_passphrase,
            best_hash,
        )
        .await
        {
            return Ok(());
        }
    }

    // 3. Try password auth (explicitly provided or OS keychain).
    let effective_password = params
        .password
        .as_deref()
        .filter(|s| !s.is_empty())
        .or(keychain_secret.as_deref());

    if let Some(password) = effective_password {
        let res = session
            .authenticate_password(&params.username, password)
            .await
            .map_err(|e| SshError::Auth(format!("password authentication error: {e}")))?;
        if res.success() {
            if params.save_secret_to_keychain {
                let _ = store_secret(&params.username, &params.host, params.port, password);
            }
            return Ok(());
        }
    }

    Err(SshError::Auth(
        "Authentication failed (tried SSH agent, local keys, and password).".to_string(),
    ))
}

async fn try_key_file(
    session: &mut Handle<ClientHandler>,
    username: &str,
    path: &Path,
    passphrase: Option<&str>,
    best_hash: Option<russh::keys::HashAlg>,
) -> bool {
    let Ok(key) = load_secret_key(path, passphrase) else {
        return false;
    };
    let hash_alg = if key.algorithm().is_rsa() {
        best_hash
    } else {
        None
    };
    let key_with_alg = PrivateKeyWithHashAlg::new(Arc::new(key), hash_alg);
    session
        .authenticate_publickey(username, key_with_alg)
        .await
        .is_ok_and(|res| res.success())
}

#[cfg(target_os = "windows")]
async fn try_ssh_agent(session: &mut Handle<ClientHandler>, username: &str) -> bool {
    use russh::keys::agent::client::AgentClient;

    let Ok(mut agent) = AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent").await else {
        return false;
    };
    authenticate_with_agent(session, username, &mut agent).await
}

#[cfg(unix)]
async fn try_ssh_agent(session: &mut Handle<ClientHandler>, username: &str) -> bool {
    use russh::keys::agent::client::AgentClient;

    let Ok(mut agent) = AgentClient::connect_env().await else {
        return false;
    };
    authenticate_with_agent(session, username, &mut agent).await
}

#[cfg(not(any(unix, target_os = "windows")))]
async fn try_ssh_agent(_session: &mut Handle<ClientHandler>, _username: &str) -> bool {
    false
}

async fn authenticate_with_agent<S>(
    session: &mut Handle<ClientHandler>,
    username: &str,
    agent: &mut russh::keys::agent::client::AgentClient<S>,
) -> bool
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let Ok(identities) = agent.request_identities().await else {
        return false;
    };
    let best_hash = session
        .best_supported_rsa_hash()
        .await
        .ok()
        .flatten()
        .flatten();

    for identity in identities {
        let russh::keys::agent::AgentIdentity::PublicKey { key, .. } = identity else {
            continue;
        };
        let hash_alg = if key.algorithm().is_rsa() {
            best_hash
        } else {
            None
        };
        if session
            .authenticate_publickey_with(username, key, hash_alg, agent)
            .await
            .is_ok_and(|res| res.success())
        {
            return true;
        }
    }
    false
}

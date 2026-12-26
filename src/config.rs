use std::path::PathBuf;

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

const MAX_RECENT_VAULTS: usize = 10;
const MAX_SSH_PROFILES: usize = 20;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecentVault {
    pub path: PathBuf,
    pub name: String,
}

/// Non-sensitive SSH remote vault profile stored in `config.json`.
/// Passwords and passphrases are NEVER stored here (they go to the OS keychain).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SshVaultProfile {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub remote_path: String,
    #[serde(default)]
    pub identity_file: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub recent_vaults: Vec<RecentVault>,
    #[serde(default)]
    pub ssh_profiles: Vec<SshVaultProfile>,
    pub last_vault: Option<PathBuf>,
    pub dark_mode: Option<bool>,
}

impl AppConfig {
    fn config_path() -> Option<PathBuf> {
        let dirs = ProjectDirs::from("dev", "md-mini-viewer", "md-mini-viewer")?;
        Some(dirs.config_dir().join("config.json"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }

    pub fn record_vault(&mut self, vault_path: PathBuf) {
        let name = vault_path
            .file_name()
            .and_then(|n| n.to_str())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| vault_path.display().to_string());

        self.recent_vaults.retain(|v| v.path != vault_path);
        self.recent_vaults.insert(
            0,
            RecentVault {
                path: vault_path.clone(),
                name,
            },
        );
        self.recent_vaults.truncate(MAX_RECENT_VAULTS);
        self.last_vault = Some(vault_path);
        self.save();
    }

    pub fn record_ssh_profile(&mut self, profile: SshVaultProfile) {
        self.ssh_profiles.retain(|p| {
            !(p.host == profile.host
                && p.port == profile.port
                && p.username == profile.username
                && p.remote_path == profile.remote_path)
        });
        self.ssh_profiles.insert(0, profile);
        self.ssh_profiles.truncate(MAX_SSH_PROFILES);
        self.save();
    }
}

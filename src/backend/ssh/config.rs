#[cfg(test)]
use std::io::BufRead;

use ssh2_config::{ParseRule, SshConfig};

/// A host discovered from `~/.ssh/config`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshHostSuggestion {
    pub alias: String,
    pub hostname: String,
    pub port: u16,
    pub username: Option<String>,
    pub identity_file: Option<String>,
}

/// Discover concrete (non-wildcard) hosts from the user's `~/.ssh/config`.
pub fn discover_ssh_hosts() -> Vec<SshHostSuggestion> {
    let Ok(config) = SshConfig::parse_default_file(ParseRule::ALLOW_UNKNOWN_FIELDS) else {
        return Vec::new();
    };
    extract_suggestions(&config)
}

/// Parse an SSH config from any `BufRead` (used in unit tests).
#[cfg(test)]
pub fn parse_ssh_hosts<R: BufRead>(reader: &mut R) -> Vec<SshHostSuggestion> {
    let Ok(config) = SshConfig::default().parse(reader, ParseRule::ALLOW_UNKNOWN_FIELDS) else {
        return Vec::new();
    };
    extract_suggestions(&config)
}

fn extract_suggestions(config: &SshConfig) -> Vec<SshHostSuggestion> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for host in config.get_hosts() {
        for clause in &host.pattern {
            if clause.negated {
                continue;
            }
            let pattern = clause.pattern.trim();
            if pattern.is_empty() || pattern.contains('*') || pattern.contains('?') {
                continue;
            }
            if !seen.insert(pattern.to_string()) {
                continue;
            }

            let params = config.query(pattern);
            let hostname = params.host_name.unwrap_or_else(|| pattern.to_string());
            let port = params.port.unwrap_or(22);
            let identity_file = params
                .identity_file
                .and_then(|files| files.into_iter().next())
                .map(|p| p.display().to_string());

            out.push(SshHostSuggestion {
                alias: pattern.to_string(),
                hostname,
                port,
                username: params.user,
                identity_file,
            });
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn parses_ssh_config_hosts_and_ignores_wildcards() {
        let sample = r#"
Host *
    ServerAliveInterval 60

Host notes-box
    HostName 10.0.0.42
    User alice
    Port 2222
    IdentityFile ~/.ssh/id_ed25519

Host dev
    HostName dev.example.com
    User bob
"#;
        let mut cursor = Cursor::new(sample.as_bytes());
        let hosts = parse_ssh_hosts(&mut cursor);

        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].alias, "notes-box");
        assert_eq!(hosts[0].hostname, "10.0.0.42");
        assert_eq!(hosts[0].port, 2222);
        assert_eq!(hosts[0].username.as_deref(), Some("alice"));
        assert!(hosts[0].identity_file.is_some());

        assert_eq!(hosts[1].alias, "dev");
        assert_eq!(hosts[1].hostname, "dev.example.com");
        assert_eq!(hosts[1].port, 22);
        assert_eq!(hosts[1].username.as_deref(), Some("bob"));
    }
}

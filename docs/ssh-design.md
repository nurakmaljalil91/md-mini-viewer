# SSH & Remote Vault Design

`md-mini-viewer` treats a remote directory on an SSH host as a first-class vault using a pure-Rust stack (`russh` + `russh-sftp`).

## Why `russh` + `russh-sftp`

- **100% Pure Rust**: No C compiler, OpenSSL, or `libssh2` native library setup required across Windows, Linux, and macOS.
- **Async-Native**: Integrates cleanly with `tokio`, supporting multiplexed channels (SFTP + `exec` search over a single TCP/SSH connection).

---

## Connection Configuration

1. **`~/.ssh/config` Discovery**:
   - Parse `~/.ssh/config` via `ssh2-config` to populate known hosts, `HostName`, `Port`, `User`, and `IdentityFile` defaults automatically.
2. **Saved Remote Vault Profiles**:
   - Store non-sensitive metadata (profile name, host, port, username, remote root path, auth method) in the OS config directory (`directories` crate).
   - Never store passwords or key passphrases in config files.

---

## Authentication Flow

Attempt authentication in standard SSH priority order:

1. **SSH Agent**:
   - Windows: OpenSSH Agent named pipe (`\\.\pipe\openssh-ssh-agent`).
   - Linux / macOS: `SSH_AUTH_SOCK` Unix domain socket.
2. **Private Key File**:
   - Configured `IdentityFile` or defaults (`~/.ssh/id_ed25519`, `~/.ssh/id_rsa`).
   - If encrypted, prompt for passphrase and optionally cache in the OS keychain (`keyring`).
3. **Password / Keyboard-Interactive**:
   - Prompt in modal dialog; optionally store in OS keychain (`keyring`).

---

## Host Key Verification (`known_hosts`)

- Read `~/.ssh/known_hosts` on connect.
- **Matched key**: Proceed automatically.
- **Unknown host**: Display the server's key type and SHA-256 fingerprint in a confirmation modal; on user approval, append to `~/.ssh/known_hosts`.
- **Mismatched key**: Hard-fail with a clear security warning (possible MITM or rebuilt host) and refuse to connect until the user resolves it.

---

## Remote Operations

| Operation | Mechanism | Notes |
| :--- | :--- | :--- |
| List directory | SFTP `read_dir` | Filter/sort directories first, then `.md` and other files. |
| Read / Write note | SFTP `open` + stream | Write to temp file + atomic rename where supported, or direct write with conflict check. |
| Create / Rename / Delete | SFTP `create` / `rename` / `remove_file` | Validate paths stay within remote vault root. |
| Full-text search | SSH `exec` channel | Run `rg --vimgrep` if available, falling back to `grep -rn`, scoped to the vault root. Properly shell-escape the query. |
| File index (`list_all_markdown`) | SSH `exec` (`find`) or recursive SFTP walk | Prefer `find <root> -name '*.md'` over `exec` for speed on large vaults; fallback to SFTP walk if shell is restricted. |

---

## Connection Lifecycle & Resilience

- **Keepalive**: Configure SSH keepalive intervals so idle sessions are not dropped by NATs/firewalls.
- **Connection States**: `Disconnected` → `Connecting` → `Connected` → `Reconnecting` → `Error`.
- **Safe Editing During Drops**:
  - Keep open editor buffers in memory if the SSH connection drops.
  - Display a non-blocking banner/status indicator (`Reconnecting...`) and queue pending saves until the session is restored.
- **Clean Shutdown**: Close SFTP subsystem and SSH session cleanly when switching vaults or exiting the app.

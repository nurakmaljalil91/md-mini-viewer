# AGENTS.md

Instructions and conventions for AI coding agents working on **md-mini-viewer**.

## Project Overview

`md-mini-viewer` is a cross-platform (Windows, Linux, macOS) Markdown editor and viewer inspired by Obsidian with built-in SSH/SFTP remote vault support. It is written in Rust using `gpui` + `gpui-component` for the UI and `russh` + `russh-sftp` for SSH/SFTP.

Before making architectural changes, read the relevant design docs in `docs/`:
- `docs/architecture.md`
- `docs/ssh-design.md`
- `docs/ui-ux.md`
- `docs/development.md`
- `docs/roadmap.md`

## Core Architectural Rules

1. **Unified Backend Abstraction**:
   - All file and vault operations MUST go through the `VaultBackend` trait.
   - UI views and editor components must never call `std::fs`, `tokio::fs`, or `russh_sftp` directly.
2. **Never Block the GPUI Main Thread**:
   - All disk I/O, network I/O, SSH handshakes, SFTP reads/writes, and large markdown indexing must run asynchronously off the UI thread.
   - Bridge `tokio` (`russh`) and GPUI cleanly via a shared background Tokio runtime and async channels; update GPUI entities via `cx.spawn(...)` and trigger redraws with `cx.notify()`.
3. **Pure-Rust Cross-Platform Dependencies**:
   - Prefer pure-Rust crates (`russh`, `russh-sftp`, `pulldown-cmark`, `nucleo-matcher`) over C FFI bindings (`ssh2`, OpenSSL) so builds remain frictionless on Windows, Linux, and macOS.
4. **Cross-Platform Path Handling**:
   - Vault-internal paths MUST use normalized forward-slash (`/`), vault-relative strings (e.g., `notes/daily/2026-12-26.md`).
   - Convert to OS-native `PathBuf` only inside `LocalBackend`, and to POSIX remote paths inside `SshBackend`.
   - Reject path traversal (`..`) escaping the vault root in both backends.
5. **Security & Credentials**:
   - Never log passwords, private keys, or passphrases.
   - Never persist secrets in plaintext config files; use the OS keychain (`keyring`).
   - Always verify SSH host keys against `~/.ssh/known_hosts` (prompting the user on unknown hosts; never silently accept all keys in production).

## Code Style & Conventions

- Follow standard `rustfmt` and `clippy` rules (`cargo fmt --check`, `cargo clippy --all-targets`).
- Use `anyhow::Result` at application/UI boundaries and typed `thiserror` errors in backend/protocol modules (`VaultError`, `SshError`).
- Keep GPUI views small and modular; separate domain state/services from `impl Render` components.
- Debounce auto-saves and markdown preview re-renders so typing remains responsive even over high-latency SSH links.

## Verification Checklist

When Rust code is present in the repository, run these before completing a task:

```bash
cargo fmt --check
cargo clippy --all-targets
cargo test
```

## Documentation Maintenance

- Keep `docs/` in sync whenever you change traits, module layout, shortcuts, or SSH behavior.
- Keep `AGENTS.md` and `CLAUDE.md` aligned; put shared rules in `AGENTS.md`.

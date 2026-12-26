# CLAUDE.md

This file provides guidance to Claude Code when working in this repository.

## Primary Instructions

Follow all project rules, architecture guidelines, and verification steps in **[AGENTS.md](AGENTS.md)**.

## Quick Reference

- **Stack**: Rust, `gpui`, `gpui-component`, `russh`, `russh-sftp`, `tokio`, `pulldown-cmark`.
- **Targets**: Windows, Linux, macOS (prefer pure-Rust dependencies; no C/OpenSSL FFI unless strictly required).
- **Key Boundary**: UI components interact exclusively with `Arc<dyn VaultBackend>` using normalized forward-slash vault-relative paths. Never block the GPUI UI thread with disk or SSH I/O.
- **Docs**:
  - [docs/architecture.md](docs/architecture.md) — Module layout, `VaultBackend` trait, GPUI/Tokio async bridge
  - [docs/ssh-design.md](docs/ssh-design.md) — SSH/SFTP auth, `known_hosts`, caching, remote search
  - [docs/ui-ux.md](docs/ui-ux.md) — Layout, Edit/Preview/Split modes, shortcuts, wikilinks
  - [docs/development.md](docs/development.md) — OS prerequisites, build/test commands, CI/packaging
  - [docs/roadmap.md](docs/roadmap.md) — Phased implementation plan

## Standard Checks

```bash
cargo fmt --check
cargo clippy --all-targets
cargo test
```

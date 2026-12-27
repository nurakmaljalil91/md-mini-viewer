# md-mini-viewer

A fast, lightweight, cross-platform Markdown editor and viewer inspired by Obsidian, with built-in **SSH/SFTP** support for editing remote vaults seamlessly. Built in Rust with **GPUI** for native GPU-accelerated performance on **Windows, Linux, and macOS**.

## Screenshots

![Dark Mode Split View over SSH](screenshots/Screenshot%202026-12-27%20172925.png)

| Dark Mode (Preview) | Light Mode (Preview) |
| --- | --- |
| ![Dark Mode Preview](screenshots/Screenshot%202026-12-27%20172837.png) | ![Light Mode Preview](screenshots/Screenshot%202026-12-27%20172815.png) |

| SSH Remote Vault Explorer |
| --- |
| ![SSH Remote Vault Explorer](screenshots/Screenshot%202026-12-27%20172712.png) |

## Features

- **Native Performance**: GPU-accelerated rendering via [GPUI](https://crates.io/crates/gpui) and [`gpui-component`](https://crates.io/crates/gpui-component) (DirectX on Windows, Vulkan on Linux, Metal on macOS).
- **Local & Remote Vaults**: Open a local directory or connect directly to a remote machine over SSH/SFTP using a unified `VaultBackend` abstraction.
- **Obsidian-Inspired Workflow**:
  - Collapsible sidebar file tree and vault/host switcher.
  - Tabbed workspace with **Edit**, **Preview**, and **Split** view modes.
  - `[[wikilink]]` navigation and quick switcher (`Ctrl/Cmd+O`).
  - Fast remote search via SSH `exec` (`rg` / `grep`) without downloading entire vaults.
- **Pure-Rust SSH Stack**: Powered by `russh` and `russh-sftp` with `~/.ssh/config` support, SSH agent/key authentication, and OS keychain integration (`keyring`).

## Tech Stack

- **Language**: Rust (Edition 2024 / stable)
- **UI**: `gpui`, `gpui-component`
- **SSH / SFTP**: `russh`, `russh-sftp`, `ssh2-config`, `keyring`
- **Markdown**: `gpui-component` Markdown view + `pulldown-cmark`
- **Async Runtime**: GPUI executor (UI) + `tokio` (SSH/network/filesystem I/O)
- **Search**: `nucleo-matcher` (fuzzy file switcher)

## Download

Prebuilt installers for **Windows**, **macOS**, and **Linux** are available on the [Download Page](https://nurakmaljalil91.github.io/md-mini-viewer/) and [GitHub Releases](https://github.com/nurakmaljalil91/md-mini-viewer/releases). Built-in auto-updates check GitHub Releases and verify SHA-256 checksums automatically.

## Quick Start

### Prerequisites

- Rust toolchain (`rustup`, stable)
- Platform graphics & windowing dependencies — see [docs/development.md](docs/development.md) for Windows, Linux, and macOS setup instructions.

### Build & Run

```bash
cargo run
```

## Project Structure

```text
md-mini-viewer/
├── README.md
├── AGENTS.md              # Guidelines for AI coding agents
├── CLAUDE.md              # Claude Code entry point
├── docs/
│   ├── architecture.md    # System architecture & GPUI/Tokio bridge
│   ├── ssh-design.md      # SSH/SFTP protocol, auth, security & caching
│   ├── ui-ux.md           # Layout, shortcuts, Markdown & wikilink specs
│   ├── development.md     # Cross-platform build, test & packaging guide
│   └── roadmap.md         # Phased implementation milestones
└── src/                   # Rust source code (planned)
```

## Documentation

- [Architecture](docs/architecture.md) — Core abstractions, `VaultBackend` trait, GPUI + Tokio async bridging, and state management.
- [SSH & Remote Vault Design](docs/ssh-design.md) — `russh`/`russh-sftp`, authentication, `known_hosts`, caching, and remote search.
- [UI & UX Specification](docs/ui-ux.md) — Workspace layout, view modes, keyboard shortcuts, and Obsidian-style features.
- [Development & Packaging](docs/development.md) — OS prerequisites, build/test commands, and cross-platform CI/packaging.
- [Release Guide](docs/release.md) — Tagging releases, `cargo-packager` usage, and crash log locations.
- [Roadmap](docs/roadmap.md) — Phased delivery plan from Local MVP to cross-platform release.

## License

TBD

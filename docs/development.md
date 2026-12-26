# Development & Packaging Guide

## Prerequisites

Install the latest stable Rust toolchain via [rustup](https://rustup.rs/).

### Windows

- Visual Studio Build Tools 2022 with **Desktop development with C++** (MSVC toolchain + Windows 10/11 SDK for DirectX).
- Target triple: `x86_64-pc-windows-msvc` (or `aarch64-pc-windows-msvc`).

### Linux

GPUI requires Wayland/X11, Vulkan, keyboard, and font libraries. On Ubuntu/Debian:

```bash
sudo apt-get update
sudo apt-get install -y \
  build-essential pkg-config \
  libvulkan-dev libxcb1-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
  libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
  libfontconfig1-dev libssl-dev
```

*(On Fedora/Arch, install the equivalent Vulkan, XCB, Wayland, `libxkbcommon`, and `fontconfig` development packages.)*

### macOS

- Xcode Command Line Tools (`xcode-select --install`) for Metal and AppKit frameworks.
- Supports both Apple Silicon (`aarch64-apple-darwin`) and Intel (`x86_64-apple-darwin`).

---

## Common Commands

```bash
# Run in debug mode
cargo run

# Run optimized release build
cargo run --release

# Format check
cargo fmt --check

# Lint check
cargo clippy --all-targets

# Run unit and integration tests
cargo test
```

---

## Testing Strategy

1. **Unit Tests**:
   - Vault path normalization and traversal rejection (`..`, absolute paths, Windows backslashes).
   - Markdown wikilink parser (`[[note]]`, `[[path/note|alias]]`).
   - `~/.ssh/config` parsing and profile resolution.
2. **Backend Integration Tests**:
   - `LocalBackend` tested against `tempfile::tempdir()`.
   - `SshBackend` tested against an embedded in-process `russh` test server (or local OpenSSH container in CI) so SFTP read/write/rename/delete and `exec` search are verified automatically.

---

## Cross-Platform CI & Packaging

### GitHub Actions Matrix

Build and test on every pull request across:
- `windows-latest`
- `ubuntu-latest`
- `macos-latest`

### Native Installers

Use **`cargo-packager`** (or **`cargo-dist`**) to produce native artifacts per OS:
- **Windows**: `.msi` / `.exe` (NSIS)
- **macOS**: `.dmg` / `.app` bundle (universal or arm64 + x64)
- **Linux**: `.AppImage` and `.deb`

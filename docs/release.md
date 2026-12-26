# Release & Packaging Guide

## Creating a Release

1. Verify everything passes locally:
   ```bash
   cargo fmt --check
   cargo clippy --all-targets -- -D warnings
   cargo test
   ```
2. Bump `version` in `Cargo.toml` and `Packager.toml`.
3. Commit the version bump, tag the release, and push:
   ```bash
   git tag v0.1.0
   git push origin main --tags
   ```
4. GitHub Actions ([.github/workflows/release.yml](../.github/workflows/release.yml)) automatically builds and attaches native installers to the GitHub Release:
   - **Windows**: NSIS installer (`.exe`)
   - **macOS**: Disk image (`.dmg`)
   - **Linux**: `.deb` package and `.AppImage`

## Local Packaging

Install `cargo-packager` and build for your host OS:

```bash
cargo install cargo-packager --locked
cargo build --release
cargo packager --release
```

Artifacts are written to `target/release/dist/`.

## Crash Logs

If the application panics unexpectedly, crash details (timestamp, version, file/line, and panic message — never credentials) are appended to `crash.log` in your OS local app data directory:

- **Windows**: `%LOCALAPPDATA%\md-mini-viewer\md-mini-viewer\data\crash.log`
- **macOS**: `~/Library/Application Support/dev.md-mini-viewer.md-mini-viewer/crash.log`
- **Linux**: `~/.local/share/md-mini-viewer/crash.log`

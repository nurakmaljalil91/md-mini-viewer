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
4. GitHub Actions ([.github/workflows/release.yml](../.github/workflows/release.yml)) automatically builds native installers, generates `SHA256SUMS.txt`, and attaches everything to the GitHub Release:
   - **Windows**: NSIS installer (`.exe`)
   - **macOS**: Disk image (`.dmg`)
   - **Linux**: `.deb` package and `.AppImage`
   - **Checksums**: `SHA256SUMS.txt` (used by the in-app updater to verify downloads)

## In-App Auto-Updates

`md-mini-viewer` checks GitHub Releases asynchronously on startup (and on demand by clicking the version badge in the bottom-right status bar). When a newer release is found:
1. A banner offers **Download Update** and **Release Notes**.
2. Downloading verifies the installer against `SHA256SUMS.txt` before saving it to a temporary folder.
3. Clicking **Install & Quit** launches the OS installer and exits the app cleanly.

## GitHub Pages Download Site

The static landing page in `site/` is deployed automatically by [.github/workflows/pages.yml](../.github/workflows/pages.yml) whenever `site/` changes on `main`. It fetches the latest GitHub Release via the GitHub API and detects the visitor's OS automatically.

To enable it once in GitHub:
1. Open **Settings → Pages** in your repository.
2. Under **Build and deployment → Source**, choose **GitHub Actions**.
3. Push to `main` (or manually run the **Deploy GitHub Pages** workflow). Your site will be live at `https://nurakmaljalil91.github.io/md-mini-viewer/`.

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

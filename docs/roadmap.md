# Roadmap

## Phase 1 — Local MVP
Goal: A fast, usable local Markdown editor and viewer in GPUI.

- [x] Scaffold Cargo workspace with `gpui`, `gpui-component`, `tokio`, and `pulldown-cmark`.
- [x] Implement the `VaultBackend` trait and `LocalBackend` (list, read, write, create, rename, delete).
- [x] Build the GPUI <-> Tokio runtime bridge.
- [x] Build the core UI shell: collapsible sidebar file tree, tab bar, status bar, dark/light theme.
- [x] Implement Edit, Preview, and Split modes with debounced live preview and `Ctrl/Cmd+S` save.
- [x] Add local folder picker and recent vaults persistence.

## Phase 2 — SSH / SFTP Remote Vaults
Goal: Open and edit remote Markdown vaults over SSH as seamlessly as local folders.

- [x] Implement `SshBackend` with `russh` and `russh-sftp`.
- [x] Parse `~/.ssh/config` and support saved remote vault profiles.
- [x] Support SSH agent, private key files, and password auth with OS keychain (`keyring`).
- [x] Implement `~/.ssh/known_hosts` verification and interactive host-key trust dialog.
- [x] Add optimistic editing with debounced remote writes and connection status indicator.
- [x] Implement automatic reconnect and offline buffer protection.

## Phase 3 — Obsidian-Style Productivity
Goal: Make navigating and editing medium-to-large vaults effortless.

- [x] In-memory vault index for `[[wikilink]]` resolution and clickable navigation.
- [x] Quick Switcher (`Ctrl/Cmd+O`) with fuzzy matching (`nucleo-matcher`).
- [x] Vault-wide full-text search (`Ctrl/Cmd+Shift+F`), using SSH `exec` (`rg`/`grep`) on remote vaults.
- [x] External change / conflict detection on save.
- [x] Live file-tree watching for local vaults (`notify`) and manual/periodic refresh for SSH vaults.

## Phase 4 — Cross-Platform Packaging & Release
Goal: Automated builds and native installers for Windows, Linux, and macOS.

- [x] Set up GitHub Actions CI matrix (`windows-latest`, `ubuntu-latest`, `macos-latest`).
- [x] Add integration and unit test suite covering local/SSH path safety, config, wikilinks, conflict detection, and logging.
- [x] Configure `cargo-packager` (`Packager.toml` + `.github/workflows/release.yml`) for `.exe`/NSIS, `.dmg`, `.AppImage`, and `.deb` releases.
- [x] Add crash logging (`src/logging.rs`) and release documentation (`docs/release.md`).

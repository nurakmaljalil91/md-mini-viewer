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

- [ ] In-memory vault index for `[[wikilink]]` resolution and clickable navigation.
- [ ] Quick Switcher (`Ctrl/Cmd+O`) with fuzzy matching (`nucleo-matcher`).
- [ ] Vault-wide full-text search (`Ctrl/Cmd+Shift+F`), using SSH `exec` (`rg`/`grep`) on remote vaults.
- [ ] External change / conflict detection on save.
- [ ] Live file-tree watching for local vaults (`notify`) and manual/periodic refresh for SSH vaults.

## Phase 4 — Cross-Platform Packaging & Release
Goal: Automated builds and native installers for Windows, Linux, and macOS.

- [ ] Set up GitHub Actions CI matrix (`windows-latest`, `ubuntu-latest`, `macos-latest`).
- [ ] Add integration test suite (including in-process `russh` SFTP test harness).
- [ ] Configure `cargo-packager` / `cargo-dist` for `.msi`, `.dmg`, `.AppImage`, and `.deb` releases.
- [ ] Add app icon, crash logging, and release documentation.

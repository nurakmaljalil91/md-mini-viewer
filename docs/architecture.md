# Architecture

## High-Level Overview

`md-mini-viewer` separates UI rendering (GPUI) from storage and transport (`LocalBackend` and `SshBackend`) through a single asynchronous `VaultBackend` trait.

```mermaid
flowchart TB
    subgraph UI["GPUI Frontend (Main Thread)"]
        AppState["AppState / Workspace Entity"]
        Sidebar["Sidebar (Vault Switcher + File Tree)"]
        Tabs["Tab Bar & Editor / Preview Split"]
        Palette["Quick Switcher & Command Palette"]
        StatusBar["Status Bar (Connection & Sync State)"]
    end

    subgraph Bridge["Async Runtime Bridge"]
        TokioRT["Dedicated Tokio Runtime"]
        Cache["In-Memory Tree & Note Cache"]
    end

    subgraph Backends["VaultBackend Trait"]
        Local["LocalBackend (tokio::fs + notify)"]
        SSH["SshBackend (russh + russh-sftp + exec)"]
    end

    UI <--> Bridge
    Bridge --> Local
    Bridge --> SSH
```

---

## Planned Module Layout

```text
src/
├── main.rs                  # Entry point, Tokio bridge init, GPUI App launch
├── app.rs                   # Root Workspace view, global keybindings, theme
├── backend/
│   ├── mod.rs               # VaultBackend trait, FileEntry, VaultError, path utils
│   ├── local.rs             # LocalBackend (tokio::fs + notify watcher)
│   └── ssh/
│       ├── mod.rs           # SshBackend implementing VaultBackend
│       ├── config.rs        # ~/.ssh/config parser & saved connection profiles
│       ├── auth.rs          # SSH agent, key files, password + OS keyring
│       └── search.rs        # Remote rg/grep via SSH exec channel
├── markdown/
│   ├── mod.rs               # Markdown parsing, wikilink [[note]] extraction
│   └── index.rs             # Vault note index (backlinks, fuzzy path lookup)
├── runtime/
│   └── mod.rs               # GPUI <-> Tokio async bridge utilities
└── ui/
    ├── sidebar.rs           # Vault selector & collapsible file tree
    ├── editor.rs            # Editor pane (gpui-component editor + debounce save)
    ├── preview.rs           # Rendered Markdown pane + clickable wikilinks
    ├── quick_switcher.rs    # Ctrl/Cmd+O fuzzy modal
    ├── ssh_dialog.rs        # Connect-to-SSH modal & host key prompt
    └── status_bar.rs        # Connection status, save state, cursor/word count
```

---

## Core Abstraction: `VaultBackend`

All vault-relative paths use normalized `/` separators without leading `/` (e.g., `projects/ideas.md`). Both implementations validate paths to prevent escaping the vault root.

```rust
#[derive(Debug, Clone)]
pub struct FileEntry {
    pub path: String,          // Vault-relative normalized path
    pub name: String,          // File or directory name
    pub is_dir: bool,
    pub modified_unix: Option<i64>,
    pub size: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct SearchMatch {
    pub path: String,
    pub line_number: usize,
    pub line_text: String,
}

#[async_trait::async_trait]
pub trait VaultBackend: Send + Sync {
    fn label(&self) -> String;
    async fn list_dir(&self, path: &str) -> Result<Vec<FileEntry>, VaultError>;
    async fn list_all_markdown(&self) -> Result<Vec<String>, VaultError>;
    async fn read_file(&self, path: &str) -> Result<String, VaultError>;
    async fn write_file(&self, path: &str, content: &str) -> Result<(), VaultError>;
    async fn create_file(&self, path: &str) -> Result<(), VaultError>;
    async fn create_dir(&self, path: &str) -> Result<(), VaultError>;
    async fn rename(&self, from: &str, to: &str) -> Result<(), VaultError>;
    async fn delete(&self, path: &str) -> Result<(), VaultError>;
    async fn search(&self, query: &str) -> Result<Vec<SearchMatch>, VaultError>;
}
```

---

## Bridging GPUI and Tokio

GPUI uses its own foreground/background executor, while `russh` and `russh-sftp` require `tokio`.

1. At startup, initialize a multi-threaded `tokio::runtime::Runtime` stored in a GPUI `Global` (e.g., `TokioRuntime`).
2. When a GPUI view needs to run an async backend operation:
   - Spawn the future onto the Tokio runtime (returning a oneshot receiver or async handle).
   - Await the result inside `cx.spawn(async move |this, cx| { ... })` on the GPUI executor.
   - Update entity state via `this.update(cx, |view, cx| { ...; cx.notify(); })`.
3. Never call `.block_on(...)` on the GPUI main thread.

---

## Responsiveness & Caching Strategy

Editing over SSH introduces network latency (20ms–300ms+ RTT). To keep typing at 60–120 FPS:

- **Optimistic Local Buffer**: Typing updates the in-memory editor buffer immediately.
- **Debounced Writes**: Auto-save triggers 500–1000ms after the last keystroke (or immediately on `Ctrl/Cmd+S`).
- **Write Coalescing**: If a save is in flight and the user keeps typing, mark the buffer dirty and schedule one follow-up write after the current write completes.
- **Metadata & Tree Cache**: Cache directory listings in memory and refresh lazily on folder expand or manual refresh (`F5` / refresh button).
- **Conflict Awareness**: Store the remote `mtime`/hash when opening a note; warn the user if the remote file changed externally before overwriting.

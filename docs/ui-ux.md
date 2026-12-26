# UI & UX Specification

`md-mini-viewer` aims for a clean, distraction-free, Obsidian-inspired interface built with `gpui` and `gpui-component`.

## Workspace Layout

```text
+-----------------------------------------------------------------------+
| [Vault: local/notes v] [Connect SSH]   [note-a.md x] [todo.md x]  [S] |
+------------------+----------------------------------------------------+
| File Tree        |  Editor (Markdown)     |  Live Preview             |
|                  |                        |                           |
| > daily/         |  # Project Plan        |  Project Plan             |
|   - 2026-12.md   |                        |                           |
| v projects/      |  See [[architecture]]  |  See architecture         |
|   * plan.md      |  - [x] Setup GPUI      |  [x] Setup GPUI           |
|   - ssh.md       |  - [ ] Add SFTP        |  [ ] Add SFTP             |
|                  |                        |                           |
+------------------+----------------------------------------------------+
| SSH: user@box:/vault (Connected)   |   Saved   |   Ln 12, Col 4 | 84w |
+-----------------------------------------------------------------------+
```

### Core Regions

1. **Top Bar / Tab Strip**:
   - Vault switcher dropdown (recent local folders & saved SSH vaults) + quick "Connect SSH" button.
   - Open note tabs with dirty indicator (`•`) and close button.
   - View mode toggle: **Edit** | **Split** | **Preview**.
2. **Left Sidebar (Collapsible)**:
   - Action icons: New Note, New Folder, Refresh Vault, Collapse All.
   - Virtualized file tree highlighting the active note.
   - Context menu: Rename, Delete, Copy Vault Path.
3. **Main Content Area**:
   - **Edit Mode**: Full-width monospace/proportional Markdown editor with syntax highlighting.
   - **Preview Mode**: Full-width rendered Markdown view.
   - **Split Mode**: Resizable side-by-side Editor and Live Preview with debounced updates.
4. **Status Bar**:
   - Left: Local path or `SSH: user@host:/path` with connection state dot (green/yellow/red).
   - Right: Sync/save state (`Saved`, `Unsaved`, `Syncing...`, `Offline`), cursor position, and word count.

---

## Obsidian-Inspired Features

- **Wikilinks (`[[Note Name]]` and `[[folder/note|Alias]]`)**:
  - Rendered as clickable links in Preview mode.
  - Clicking opens the target note in the current tab (or creates it if missing, with confirmation).
  - Resolved against the in-memory vault markdown index.
- **Quick Switcher (`Ctrl/Cmd+O`)**:
  - Fuzzy search across all `.md` paths in the active vault using `nucleo-matcher`.
- **Global Search (`Ctrl/Cmd+Shift+F`)**:
  - Searches note contents via `VaultBackend::search` (local scan or remote SSH `rg`/`grep`).
- **Theming**:
  - Dark and Light themes powered by `gpui-component`'s theme system, respecting OS preference by default.

---

## Keyboard Shortcuts

| Action | Windows / Linux | macOS |
| :--- | :--- | :--- |
| Quick Switcher | `Ctrl+O` | `Cmd+O` |
| Command Palette | `Ctrl+P` | `Cmd+P` |
| Search in Vault | `Ctrl+Shift+F` | `Cmd+Shift+F` |
| Save Note | `Ctrl+S` | `Cmd+S` |
| New Note | `Ctrl+N` | `Cmd+N` |
| Close Tab | `Ctrl+W` | `Cmd+W` |
| Toggle Sidebar | `Ctrl+B` | `Cmd+B` |
| Toggle Edit / Preview | `Ctrl+E` | `Cmd+E` |
| Toggle Split View | `Ctrl+\` | `Cmd+\` |

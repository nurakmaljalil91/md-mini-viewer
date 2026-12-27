use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Editor, EditorState, Input, InputEvent, InputState};
use gpui_kit::component::text::TextView;
use gpui_kit::component::theme::{ActiveTheme, Theme, ThemeMode};
use gpui_kit::component::{Sizable, StyledExt};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, Entity, FocusHandle, Focusable, KeyBinding, PathPromptOptions, SharedString,
    Subscription, Task, Window, actions, div, px,
};

use crate::backend::local::LocalBackend;
use crate::backend::ssh::{SshBackend, SshConnectParams, SshError};
use crate::backend::{ConnectionState, FileEntry, VaultBackend};
use crate::config::{AppConfig, SshVaultProfile};
use crate::markdown::index::VaultIndex;
use crate::markdown::{decode_wikilink_target, note_display_title, prepare_preview_markdown};
use crate::runtime::TokioRuntime;
use crate::ui::quick_switcher::{QuickSwitcherState, render_quick_switcher};
use crate::ui::search_modal::{SearchModalState, render_search_modal};
use crate::ui::ssh_dialog::{PendingHostKey, SshDialogState, render_ssh_dialog};
use crate::updater::{
    CURRENT_VERSION, RELEASES_PAGE_URL, UpdateInfo, UpdateStatus, check_for_update,
    download_update, launch_installer,
};

actions!(
    workspace,
    [
        SaveNote,
        ToggleSidebar,
        CycleViewMode,
        NewNote,
        CloseTab,
        ToggleTheme,
        OpenQuickSwitcher,
        OpenGlobalSearch,
    ]
);

pub fn bind_keys(cx: &mut App) {
    #[cfg(target_os = "macos")]
    cx.bind_keys([
        KeyBinding::new("cmd-s", SaveNote, None),
        KeyBinding::new("cmd-b", ToggleSidebar, None),
        KeyBinding::new("cmd-e", CycleViewMode, None),
        KeyBinding::new("cmd-n", NewNote, None),
        KeyBinding::new("cmd-w", CloseTab, None),
        KeyBinding::new("cmd-o", OpenQuickSwitcher, None),
        KeyBinding::new("cmd-shift-f", OpenGlobalSearch, None),
    ]);

    #[cfg(not(target_os = "macos"))]
    cx.bind_keys([
        KeyBinding::new("ctrl-s", SaveNote, None),
        KeyBinding::new("ctrl-b", ToggleSidebar, None),
        KeyBinding::new("ctrl-e", CycleViewMode, None),
        KeyBinding::new("ctrl-n", NewNote, None),
        KeyBinding::new("ctrl-w", CloseTab, None),
        KeyBinding::new("ctrl-o", OpenQuickSwitcher, None),
        KeyBinding::new("ctrl-shift-f", OpenGlobalSearch, None),
    ]);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Edit,
    Split,
    Preview,
}

impl ViewMode {
    fn next(self) -> Self {
        match self {
            Self::Edit => Self::Split,
            Self::Split => Self::Preview,
            Self::Preview => Self::Edit,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SaveState {
    Idle,
    Saved,
    Unsaved,
    Saving,
    Conflict,
    Error(String),
}

#[derive(Debug, Clone)]
struct OpenTab {
    path: String,
    title: String,
    content: String,
    dirty: bool,
    loaded_mtime: Option<i64>,
    conflict: bool,
}

struct TreeRow {
    entry: FileEntry,
    depth: usize,
    expanded: bool,
}

pub struct WorkspaceView {
    focus_handle: FocusHandle,
    config: AppConfig,
    backend: Option<Arc<dyn VaultBackend>>,
    vault_index: VaultIndex,
    dir_cache: BTreeMap<String, Vec<FileEntry>>,
    expanded_dirs: HashSet<String>,
    tabs: Vec<OpenTab>,
    active_tab: Option<usize>,
    editor_state: Entity<EditorState>,
    new_note_input: Entity<InputState>,
    ssh_dialog: SshDialogState,
    quick_switcher: QuickSwitcherState,
    search_modal: SearchModalState,
    creating_note: bool,
    preview_content: SharedString,
    view_mode: ViewMode,
    sidebar_open: bool,
    dark_mode: bool,
    save_state: SaveState,
    status_message: Option<String>,
    update_status: UpdateStatus,
    update_dismissed: bool,
    preview_debounce: Option<Task<()>>,
    autosave_debounce: Option<Task<()>>,
    _local_watcher: Option<notify::RecommendedWatcher>,
    _watcher_task: Option<Task<()>>,
    suppress_editor_change: bool,
    _subscriptions: Vec<Subscription>,
}

impl WorkspaceView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let config = AppConfig::load();
        let dark_mode = config.dark_mode.unwrap_or(true);
        Theme::change(
            if dark_mode {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            Some(window),
            cx,
        );

        let editor_state = cx.new(|cx| EditorState::new(window, cx).language("markdown"));
        let new_note_input = cx.new(|cx| InputState::new(window, cx));
        let ssh_dialog = SshDialogState::new(window, cx);
        let quick_switcher = QuickSwitcherState::new(window, cx);
        let search_modal = SearchModalState::new(window, cx);

        let editor_sub = cx.subscribe_in(
            &editor_state,
            window,
            |this, state, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.on_editor_changed(state, cx);
                }
            },
        );

        let new_note_sub = cx.subscribe_in(
            &new_note_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    let raw = state.read(cx).value().to_string();
                    this.confirm_create_note(raw, window, cx);
                }
            },
        );

        let qs_sub = cx.subscribe_in(
            &quick_switcher.query_input,
            window,
            |this, state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let q = state.read(cx).value().to_string();
                    this.quick_switcher.update_query(&q, &this.vault_index);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    if let Some(first) = this.quick_switcher.results.first().cloned() {
                        this.quick_switcher.close();
                        this.open_file(first, window, cx);
                        cx.notify();
                    }
                }
                _ => {}
            },
        );

        let search_sub = cx.subscribe_in(
            &search_modal.query_input,
            window,
            |this, _, event: &InputEvent, _window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.run_global_search(cx);
                }
            },
        );

        let mut view = Self {
            focus_handle: cx.focus_handle(),
            config: config.clone(),
            backend: None,
            vault_index: VaultIndex::default(),
            dir_cache: BTreeMap::new(),
            expanded_dirs: HashSet::new(),
            tabs: Vec::new(),
            active_tab: None,
            editor_state,
            new_note_input,
            ssh_dialog,
            quick_switcher,
            search_modal,
            creating_note: false,
            preview_content: SharedString::default(),
            view_mode: ViewMode::Split,
            sidebar_open: true,
            dark_mode,
            save_state: SaveState::Idle,
            status_message: None,
            update_status: UpdateStatus::Idle,
            update_dismissed: false,
            preview_debounce: None,
            autosave_debounce: None,
            _local_watcher: None,
            _watcher_task: None,
            suppress_editor_change: false,
            _subscriptions: vec![editor_sub, new_note_sub, qs_sub, search_sub],
        };

        if let Some(last) = config.last_vault.filter(|p| p.exists()) {
            view.open_local_vault(last, window, cx);
        }

        view.check_for_updates(true, cx);

        view
    }

    fn check_for_updates(&mut self, silent: bool, cx: &mut Context<Self>) {
        if matches!(
            self.update_status,
            UpdateStatus::Checking | UpdateStatus::Downloading { .. }
        ) {
            return;
        }

        if !silent {
            self.update_status = UpdateStatus::Checking;
            self.update_dismissed = false;
            cx.notify();
        }

        let rt = TokioRuntime::global(cx);
        cx.spawn(async move |this, cx| {
            let res = rt.spawn(check_for_update()).await;
            let _ = this.update(cx, |view, cx| {
                match res {
                    Ok(Ok(Some(info))) => {
                        view.update_status = UpdateStatus::Available(info);
                        view.update_dismissed = false;
                    }
                    Ok(Ok(None)) => {
                        if !silent {
                            view.update_status = UpdateStatus::UpToDate;
                            view.status_message =
                                Some(format!("md-mini-viewer v{CURRENT_VERSION} is up to date"));
                        }
                    }
                    Ok(Err(err)) => {
                        if !silent {
                            let msg = err.to_string();
                            view.update_status = UpdateStatus::Error(msg.clone());
                            view.status_message = Some(format!("Update check failed: {msg}"));
                        }
                    }
                    Err(err) => {
                        if !silent {
                            let msg = err.to_string();
                            view.update_status = UpdateStatus::Error(msg.clone());
                            view.status_message = Some(format!("Update check failed: {msg}"));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_download_update(&mut self, info: UpdateInfo, cx: &mut Context<Self>) {
        if matches!(self.update_status, UpdateStatus::Downloading { .. }) {
            return;
        }
        let version = info.version.clone();
        self.update_status = UpdateStatus::Downloading {
            version: version.clone(),
        };
        self.update_dismissed = false;
        cx.notify();

        let rt = TokioRuntime::global(cx);
        cx.spawn(async move |this, cx| {
            let res = rt.spawn(async move { download_update(&info).await }).await;
            let _ = this.update(cx, |view, cx| {
                match res {
                    Ok(Ok(installer_path)) => {
                        view.update_status = UpdateStatus::ReadyToInstall {
                            version,
                            installer_path,
                        };
                    }
                    Ok(Err(err)) => {
                        let msg = err.to_string();
                        view.update_status = UpdateStatus::Error(msg.clone());
                        view.status_message = Some(format!("Update download failed: {msg}"));
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        view.update_status = UpdateStatus::Error(msg.clone());
                        view.status_message = Some(format!("Update download failed: {msg}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn install_downloaded_update(&mut self, installer_path: PathBuf, cx: &mut Context<Self>) {
        match launch_installer(&installer_path) {
            Ok(()) => {
                cx.quit();
            }
            Err(err) => {
                let msg = err.to_string();
                self.update_status = UpdateStatus::Error(msg.clone());
                self.status_message = Some(format!("Failed to launch installer: {msg}"));
                cx.notify();
            }
        }
    }

    fn open_folder_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Select a Markdown Vault Folder".into()),
        });

        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await
                && let Some(dir) = paths.into_iter().next()
            {
                let _ = this.update_in(cx, |view, window, cx| {
                    view.open_local_vault(dir, window, cx);
                });
            }
        })
        .detach();
    }

    fn open_local_vault(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        match LocalBackend::new(path.clone()) {
            Ok(local) => {
                self.config.record_vault(path);
                let watcher_pair = local.watch().ok();
                self.switch_backend(Arc::new(local), window, cx);
                if let Some((watcher, mut rx)) = watcher_pair {
                    self._local_watcher = Some(watcher);
                    self._watcher_task = Some(cx.spawn(async move |this, cx| {
                        while rx.recv().await.is_some() {
                            // Drain bursty filesystem events before refreshing once.
                            cx.background_executor()
                                .timer(Duration::from_millis(350))
                                .await;
                            while rx.try_recv().is_ok() {}
                            let _ = this.update(cx, |view, cx| {
                                view.refresh_vault(cx);
                            });
                        }
                    }));
                }
            }
            Err(err) => {
                self.status_message = Some(format!("Failed to open vault: {err}"));
                cx.notify();
            }
        }
    }

    fn switch_backend(
        &mut self,
        backend: Arc<dyn VaultBackend>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self._local_watcher = None;
        self._watcher_task = None;
        self.backend = Some(backend);
        self.vault_index.clear();
        self.dir_cache.clear();
        self.expanded_dirs.clear();
        self.tabs.clear();
        self.active_tab = None;
        self.preview_content = SharedString::default();
        self.save_state = SaveState::Idle;
        self.status_message = None;
        self.set_editor_text("", window, cx);
        self.load_directory(String::new(), cx);
        self.rebuild_index(cx);
        cx.notify();
    }

    fn rebuild_index(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else {
            return;
        };
        let rt = TokioRuntime::global(cx);
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { backend.list_all_markdown().await })
                .await;
            if let Ok(Ok(paths)) = res {
                let _ = this.update(cx, |view, cx| {
                    view.vault_index.set_paths(paths);
                    if view.quick_switcher.open {
                        let q = view.quick_switcher.query_input.read(cx).value().to_string();
                        view.quick_switcher.update_query(&q, &view.vault_index);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn connect_ssh_from_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ssh_dialog.connecting {
            return;
        }
        match self.ssh_dialog.build_params(cx) {
            Ok(params) => self.connect_ssh(params, window, cx),
            Err(msg) => {
                self.ssh_dialog.error = Some(msg);
                cx.notify();
            }
        }
    }

    fn trust_pending_host_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.ssh_dialog.pending_host_key.take() else {
            return;
        };
        let mut params = pending.params;
        params.trust_fingerprint = Some(pending.fingerprint);
        self.connect_ssh(params, window, cx);
    }

    fn connect_ssh(
        &mut self,
        params: SshConnectParams,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ssh_dialog.connecting = true;
        self.ssh_dialog.error = None;
        self.ssh_dialog.pending_host_key = None;
        cx.notify();

        let rt = TokioRuntime::global(cx);
        let params_for_connect = params.clone();

        cx.spawn_in(window, async move |this, cx| {
            let res = rt
                .spawn(async move { SshBackend::connect(params_for_connect).await })
                .await;

            let _ = this.update_in(cx, |view, window, cx| {
                view.ssh_dialog.connecting = false;
                match res {
                    Ok(Ok(ssh_backend)) => {
                        let profile = SshVaultProfile {
                            name: format!("{}@{}", params.username, params.host),
                            host: params.host.clone(),
                            port: params.port,
                            username: params.username.clone(),
                            remote_path: params.remote_path.clone(),
                            identity_file: params.identity_file.clone(),
                        };
                        view.config.record_ssh_profile(profile);
                        view.ssh_dialog.close();
                        view.switch_backend(Arc::new(ssh_backend), window, cx);
                    }
                    Ok(Err(SshError::HostKeyUnknown {
                        host,
                        port,
                        key_type,
                        fingerprint,
                    })) => {
                        view.ssh_dialog.pending_host_key = Some(PendingHostKey {
                            host,
                            port,
                            key_type,
                            fingerprint,
                            params,
                        });
                    }
                    Ok(Err(err)) => {
                        view.ssh_dialog.error = Some(err.to_string());
                    }
                    Err(err) => {
                        view.ssh_dialog.error = Some(format!("I/O error: {err}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_directory(&mut self, dir_path: String, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else {
            return;
        };
        let rt = TokioRuntime::global(cx);
        let dir_clone = dir_path.clone();

        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { backend.list_dir(&dir_clone).await })
                .await;

            let _ = this.update(cx, |view, cx| {
                match res {
                    Ok(Ok(entries)) => {
                        view.dir_cache.insert(dir_path, entries);
                    }
                    Ok(Err(err)) => {
                        view.status_message = Some(format!("Error reading directory: {err}"));
                    }
                    Err(err) => {
                        view.status_message = Some(format!("I/O error: {err}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_vault(&mut self, cx: &mut Context<Self>) {
        let dirs: Vec<String> = std::iter::once(String::new())
            .chain(self.expanded_dirs.iter().cloned())
            .collect();
        for dir in dirs {
            self.load_directory(dir, cx);
        }
        self.rebuild_index(cx);
    }

    fn toggle_dir(&mut self, dir_path: String, cx: &mut Context<Self>) {
        if self.expanded_dirs.contains(&dir_path) {
            self.expanded_dirs.remove(&dir_path);
            cx.notify();
        } else {
            self.expanded_dirs.insert(dir_path.clone());
            self.load_directory(dir_path, cx);
            cx.notify();
        }
    }

    fn open_file(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        // Focus if already open.
        if let Some(idx) = self.tabs.iter().position(|t| t.path == path) {
            self.activate_tab(idx, window, cx);
            return;
        }

        let Some(backend) = self.backend.clone() else {
            return;
        };
        let rt = TokioRuntime::global(cx);
        let path_clone = path.clone();

        cx.spawn_in(window, async move |this, cx| {
            let res = rt
                .spawn(async move {
                    let content = backend.read_file(&path_clone).await?;
                    let mtime = backend.stat_mtime(&path_clone).await.ok().flatten();
                    Ok::<(String, Option<i64>), crate::backend::VaultError>((content, mtime))
                })
                .await;

            let _ = this.update_in(cx, |view, window, cx| {
                match res {
                    Ok(Ok((content, loaded_mtime))) => {
                        let title = path.rsplit('/').next().unwrap_or(&path).to_string();
                        view.tabs.push(OpenTab {
                            path,
                            title,
                            content,
                            dirty: false,
                            loaded_mtime,
                            conflict: false,
                        });
                        let idx = view.tabs.len() - 1;
                        view.activate_tab(idx, window, cx);
                    }
                    Ok(Err(err)) => {
                        view.status_message = Some(format!("Failed to read file: {err}"));
                    }
                    Err(err) => {
                        view.status_message = Some(format!("I/O error: {err}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn reload_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else {
            return;
        };
        let Some(idx) = self.active_tab else {
            return;
        };
        let Some(path) = self.tabs.get(idx).map(|t| t.path.clone()) else {
            return;
        };
        let rt = TokioRuntime::global(cx);
        let path_clone = path.clone();

        cx.spawn_in(window, async move |this, cx| {
            let res = rt
                .spawn(async move {
                    let content = backend.read_file(&path_clone).await?;
                    let mtime = backend.stat_mtime(&path_clone).await.ok().flatten();
                    Ok::<(String, Option<i64>), crate::backend::VaultError>((content, mtime))
                })
                .await;

            let _ = this.update_in(cx, |view, window, cx| {
                if let Ok(Ok((content, mtime))) = res
                    && let Some(pos) = view.tabs.iter().position(|t| t.path == path)
                {
                    view.tabs[pos].content = content;
                    view.tabs[pos].dirty = false;
                    view.tabs[pos].loaded_mtime = mtime;
                    view.tabs[pos].conflict = false;
                    if view.active_tab == Some(pos) {
                        view.activate_tab(pos, window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_wikilink(&mut self, target: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(resolved) = self.vault_index.resolve_wikilink(target) {
            self.open_file(resolved, window, cx);
            return;
        }
        let clean = target
            .split('#')
            .next()
            .unwrap_or(target)
            .trim()
            .to_string();
        if !clean.is_empty() {
            self.confirm_create_note(clean, window, cx);
        }
    }

    fn run_global_search(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else {
            self.search_modal.error = Some("Open a vault first.".to_string());
            cx.notify();
            return;
        };
        let query = self.search_modal.query_input.read(cx).value().to_string();
        if query.trim().is_empty() {
            self.search_modal.results.clear();
            cx.notify();
            return;
        }
        self.search_modal.searching = true;
        self.search_modal.error = None;
        cx.notify();

        let rt = TokioRuntime::global(cx);
        cx.spawn(async move |this, cx| {
            let res = rt.spawn(async move { backend.search(&query).await }).await;
            let _ = this.update(cx, |view, cx| {
                view.search_modal.searching = false;
                match res {
                    Ok(Ok(matches)) => {
                        view.search_modal.results = matches;
                    }
                    Ok(Err(err)) => {
                        view.search_modal.error = Some(err.to_string());
                    }
                    Err(err) => {
                        view.search_modal.error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn activate_tab(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        if idx >= self.tabs.len() {
            return;
        }
        self.active_tab = Some(idx);
        let content = self.tabs[idx].content.clone();
        let dirty = self.tabs[idx].dirty;
        let conflict = self.tabs[idx].conflict;
        self.preview_content = SharedString::from(prepare_preview_markdown(&content));
        self.save_state = if conflict {
            SaveState::Conflict
        } else if dirty {
            SaveState::Unsaved
        } else {
            SaveState::Saved
        };
        self.set_editor_text(&content, window, cx);
        cx.notify();
    }

    fn close_tab(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        if idx >= self.tabs.len() {
            return;
        }
        self.tabs.remove(idx);
        if self.tabs.is_empty() {
            self.active_tab = None;
            self.preview_content = SharedString::default();
            self.save_state = SaveState::Idle;
            self.set_editor_text("", window, cx);
        } else {
            let next_idx = idx.min(self.tabs.len() - 1);
            self.activate_tab(next_idx, window, cx);
        }
        cx.notify();
    }

    fn set_editor_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.suppress_editor_change = true;
        self.editor_state.update(cx, |state, cx| {
            state.set_value(text.to_string(), window, cx);
        });
        self.suppress_editor_change = false;
    }

    fn on_editor_changed(&mut self, state: &Entity<EditorState>, cx: &mut Context<Self>) {
        if self.suppress_editor_change {
            return;
        }
        let Some(idx) = self.active_tab else {
            return;
        };
        let new_text = state.read(cx).value().to_string();
        if let Some(tab) = self.tabs.get_mut(idx) {
            if tab.content == new_text {
                return;
            }
            tab.content = new_text.clone();
            tab.dirty = true;
        }
        self.save_state = SaveState::Unsaved;

        // Debounce markdown preview update (150ms).
        self.preview_debounce = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            let _ = this.update(cx, |view, cx| {
                if let Some(active) = view.active_tab.and_then(|i| view.tabs.get(i)) {
                    view.preview_content =
                        SharedString::from(prepare_preview_markdown(&active.content));
                    cx.notify();
                }
            });
        }));

        // Debounce auto-save (800ms).
        self.autosave_debounce = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(800))
                .await;
            let _ = this.update(cx, |view, cx| {
                view.save_active_note(false, cx);
            });
        }));

        cx.notify();
    }

    fn save_active_note(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else {
            return;
        };
        let Some(idx) = self.active_tab else {
            return;
        };
        let Some(tab) = self.tabs.get(idx) else {
            return;
        };
        if !tab.dirty && !force {
            return;
        }
        if tab.conflict && !force {
            return;
        }

        let path = tab.path.clone();
        let content = tab.content.clone();
        let loaded_mtime = tab.loaded_mtime;
        self.save_state = SaveState::Saving;
        self.preview_content = SharedString::from(prepare_preview_markdown(&content));
        cx.notify();

        let rt = TokioRuntime::global(cx);
        let path_for_write = path.clone();
        let content_for_write = content.clone();

        cx.spawn(async move |this, cx| {
            enum WriteOutcome {
                Saved(Option<i64>),
                Conflict,
                Err(String),
            }

            let res = rt
                .spawn(async move {
                    if !force
                        && let Some(expected) = loaded_mtime
                        && let Ok(Some(current)) = backend.stat_mtime(&path_for_write).await
                        && current > expected
                    {
                        return WriteOutcome::Conflict;
                    }
                    match backend
                        .write_file(&path_for_write, &content_for_write)
                        .await
                    {
                        Ok(()) => {
                            let new_mtime =
                                backend.stat_mtime(&path_for_write).await.ok().flatten();
                            WriteOutcome::Saved(new_mtime)
                        }
                        Err(err) => WriteOutcome::Err(err.to_string()),
                    }
                })
                .await;

            let _ = this.update(cx, |view, cx| {
                match res {
                    Ok(WriteOutcome::Saved(new_mtime)) => {
                        if let Some(t) = view.tabs.iter_mut().find(|t| t.path == path) {
                            t.loaded_mtime = new_mtime;
                            t.conflict = false;
                            if t.content == content {
                                t.dirty = false;
                            }
                        }
                        let still_dirty = view
                            .active_tab
                            .and_then(|i| view.tabs.get(i))
                            .is_some_and(|t| t.dirty);
                        view.save_state = if still_dirty {
                            SaveState::Unsaved
                        } else {
                            SaveState::Saved
                        };
                    }
                    Ok(WriteOutcome::Conflict) => {
                        if let Some(t) = view.tabs.iter_mut().find(|t| t.path == path) {
                            t.conflict = true;
                        }
                        view.save_state = SaveState::Conflict;
                    }
                    Ok(WriteOutcome::Err(err)) => {
                        view.save_state = SaveState::Error(err);
                    }
                    Err(err) => {
                        view.save_state = SaveState::Error(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_create_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.backend.is_none() {
            self.status_message = Some("Open a vault folder first".to_string());
            cx.notify();
            return;
        }
        self.creating_note = true;
        self.sidebar_open = true;
        self.new_note_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
        });
        cx.notify();
    }

    fn confirm_create_note(&mut self, raw: String, window: &mut Window, cx: &mut Context<Self>) {
        self.creating_note = false;
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            cx.notify();
            return;
        }
        let path = if trimmed.ends_with(".md") || trimmed.ends_with(".markdown") {
            trimmed.to_string()
        } else {
            format!("{trimmed}.md")
        };

        let Some(backend) = self.backend.clone() else {
            return;
        };
        let rt = TokioRuntime::global(cx);
        let path_for_create = path.clone();

        cx.spawn_in(window, async move |this, cx| {
            let res = rt
                .spawn(async move { backend.create_file(&path_for_create).await })
                .await;

            let _ = this.update_in(cx, |view, window, cx| {
                match res {
                    Ok(Ok(())) => {
                        view.refresh_vault(cx);
                        view.open_file(path, window, cx);
                    }
                    Ok(Err(err)) => {
                        view.status_message = Some(format!("Create failed: {err}"));
                    }
                    Err(err) => {
                        view.status_message = Some(format!("I/O error: {err}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dark_mode = !self.dark_mode;
        self.config.dark_mode = Some(self.dark_mode);
        self.config.save();
        Theme::change(
            if self.dark_mode {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            Some(window),
            cx,
        );
        cx.notify();
    }

    fn collect_tree_rows(&self, dir: &str, depth: usize, out: &mut Vec<TreeRow>) {
        let Some(entries) = self.dir_cache.get(dir) else {
            return;
        };
        for entry in entries {
            let expanded = entry.is_dir && self.expanded_dirs.contains(&entry.path);
            out.push(TreeRow {
                entry: entry.clone(),
                depth,
                expanded,
            });
            if expanded {
                self.collect_tree_rows(&entry.path, depth + 1, out);
            }
        }
    }

    fn active_word_count(&self) -> usize {
        self.active_tab
            .and_then(|i| self.tabs.get(i))
            .map(|t| t.content.split_whitespace().count())
            .unwrap_or(0)
    }

    fn render_top_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let border = theme.border;
        let bg = theme.title_bar;
        let muted_fg = theme.muted_foreground;
        let fg = theme.foreground;
        let accent = theme.secondary;

        let vault_label = self
            .backend
            .as_ref()
            .map(|b| b.label())
            .unwrap_or_else(|| "No Vault Open".to_string());

        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(40.))
            .px_3()
            .gap_2()
            .bg(bg)
            .border_b_1()
            .border_color(border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("toggle-sidebar")
                            .ghost()
                            .xsmall()
                            .label(if self.sidebar_open { "Hide" } else { "Files" })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sidebar_open = !this.sidebar_open;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("open-vault")
                            .outline()
                            .xsmall()
                            .label("Open Folder")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_folder_dialog(window, cx);
                            })),
                    )
                    .child(
                        Button::new("connect-ssh")
                            .outline()
                            .xsmall()
                            .label("Connect SSH")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.ssh_dialog.open_dialog();
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("open-quick-switcher")
                            .ghost()
                            .xsmall()
                            .label("Quick Open")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.quick_switcher
                                    .open_with_index(&this.vault_index, window, cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("open-global-search")
                            .ghost()
                            .xsmall()
                            .label("Search")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.search_modal.open_dialog(window, cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .px_1()
                            .child(vault_label),
                    ),
            )
            // Tabs strip
            .child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .gap_1()
                    .overflow_hidden()
                    .children(self.tabs.iter().enumerate().map(|(idx, tab)| {
                        let is_active = self.active_tab == Some(idx);
                        let label = if tab.dirty {
                            format!("• {}", tab.title)
                        } else {
                            tab.title.clone()
                        };
                        div()
                            .id(SharedString::from(format!("tab-{idx}")))
                            .flex()
                            .items_center()
                            .gap_1()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .text_xs()
                            .cursor_pointer()
                            .bg(if is_active {
                                accent
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .text_color(if is_active { fg } else { muted_fg })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.activate_tab(idx, window, cx);
                            }))
                            .child(label)
                            .child(
                                div()
                                    .id(SharedString::from(format!("tab-close-{idx}")))
                                    .px_1()
                                    .text_color(muted_fg)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.close_tab(idx, window, cx);
                                    }))
                                    .child("×"),
                            )
                    })),
            )
            // Right controls: View Mode + Theme
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(self.mode_button("mode-edit", "Edit", ViewMode::Edit, cx))
                    .child(self.mode_button("mode-split", "Split", ViewMode::Split, cx))
                    .child(self.mode_button("mode-preview", "Preview", ViewMode::Preview, cx))
                    .child(
                        Button::new("toggle-theme")
                            .ghost()
                            .xsmall()
                            .label(if self.dark_mode { "Light" } else { "Dark" })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_theme(window, cx);
                            })),
                    ),
            )
    }

    fn mode_button(
        &self,
        id: &'static str,
        label: &'static str,
        mode: ViewMode,
        cx: &mut Context<Self>,
    ) -> Button {
        let btn =
            Button::new(id)
                .xsmall()
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.view_mode = mode;
                    cx.notify();
                }));
        if self.view_mode == mode {
            btn.primary()
        } else {
            btn.ghost()
        }
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let border = theme.border;
        let bg = theme.sidebar;
        let fg = theme.foreground;
        let muted_fg = theme.muted_foreground;
        let active_bg = theme.list_active;

        let active_path = self
            .active_tab
            .and_then(|i| self.tabs.get(i))
            .map(|t| t.path.as_str());

        let mut rows = Vec::new();
        self.collect_tree_rows("", 0, &mut rows);

        div()
            .flex()
            .flex_col()
            .w(px(250.))
            .h_full()
            .bg(bg)
            .border_r_1()
            .border_color(border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(border)
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(muted_fg)
                            .child("EXPLORER"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("new-note-btn")
                                    .ghost()
                                    .xsmall()
                                    .label("+ Note")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.start_create_note(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("refresh-btn")
                                    .ghost()
                                    .xsmall()
                                    .label("↻")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_vault(cx);
                                    })),
                            ),
                    ),
            )
            .when(self.creating_note, |this| {
                this.child(
                    div()
                        .p_2()
                        .border_b_1()
                        .border_color(border)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted_fg)
                                .child("New note path (Enter to create):"),
                        )
                        .child(Input::new(&self.new_note_input).xsmall()),
                )
            })
            .child(
                div()
                    .id("file-tree-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_1()
                    .when(self.backend.is_none(), |this| {
                        this.child(
                            div()
                                .p_3()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(muted_fg)
                                        .child("Open a local folder to browse Markdown notes."),
                                )
                                .when(!self.config.recent_vaults.is_empty(), |col| {
                                    col.child(
                                        div()
                                            .pt_2()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(muted_fg)
                                            .child("RECENT VAULTS"),
                                    )
                                    .children(
                                        self.config.recent_vaults.iter().enumerate().map(
                                            |(idx, rv)| {
                                                let path = rv.path.clone();
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "recent-vault-{idx}"
                                                    )))
                                                    .px_2()
                                                    .py_1()
                                                    .rounded_sm()
                                                    .text_xs()
                                                    .cursor_pointer()
                                                    .text_color(fg)
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.open_local_vault(
                                                                path.clone(),
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    ))
                                                    .child(rv.name.clone())
                                            },
                                        ),
                                    )
                                }),
                        )
                    })
                    .children(rows.into_iter().enumerate().map(|(idx, row)| {
                        let is_selected = active_path == Some(row.entry.path.as_str());
                        let indent = px((row.depth as f32) * 14. + 8.);
                        let prefix = if row.entry.is_dir {
                            if row.expanded { "▾ " } else { "▸ " }
                        } else {
                            "  "
                        };
                        let entry_path = row.entry.path.clone();
                        let is_dir = row.entry.is_dir;

                        div()
                            .id(SharedString::from(format!("tree-row-{idx}")))
                            .flex()
                            .items_center()
                            .pl(indent)
                            .pr_2()
                            .py_1()
                            .rounded_sm()
                            .text_sm()
                            .cursor_pointer()
                            .bg(if is_selected {
                                active_bg
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .text_color(if is_selected { fg } else { muted_fg })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if is_dir {
                                    this.toggle_dir(entry_path.clone(), cx);
                                } else {
                                    this.open_file(entry_path.clone(), window, cx);
                                }
                            }))
                            .child(format!("{prefix}{}", row.entry.name))
                    })),
            )
    }

    fn render_main_pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let border = theme.border;
        let muted_fg = theme.muted_foreground;

        if self.active_tab.is_none() {
            return div()
                .flex_1()
                .h_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(div().text_lg().font_semibold().child("md-mini-viewer"))
                .child(
                    div()
                        .text_sm()
                        .text_color(muted_fg)
                        .child("Select a note from the sidebar or open a vault folder to begin."),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new("empty-open-folder")
                                .primary()
                                .label("Open Local Vault")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_folder_dialog(window, cx);
                                })),
                        )
                        .child(
                            Button::new("empty-connect-ssh")
                                .outline()
                                .label("Connect SSH Vault")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.ssh_dialog.open_dialog();
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element();
        }

        let show_editor = matches!(self.view_mode, ViewMode::Edit | ViewMode::Split);
        let show_preview = matches!(self.view_mode, ViewMode::Preview | ViewMode::Split);
        let has_conflict = self
            .active_tab
            .and_then(|i| self.tabs.get(i))
            .is_some_and(|t| t.conflict);
        let note_title = self
            .active_tab
            .and_then(|i| self.tabs.get(i))
            .map(|t| note_display_title(&t.path))
            .unwrap_or_default();
        let warning = theme.warning;
        let weak_self = cx.weak_entity();

        div()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .when(has_conflict, |pane| {
                pane.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px_4()
                        .py_2()
                        .border_b_1()
                        .border_color(warning)
                        .child(
                            div()
                                .text_xs()
                                .text_color(warning)
                                .child("This note was modified externally since you opened it. Auto-save is paused."),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    Button::new("conflict-reload")
                                        .outline()
                                        .xsmall()
                                        .label("Reload")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.reload_active_tab(window, cx);
                                        })),
                                )
                                .child(
                                    Button::new("conflict-overwrite")
                                        .primary()
                                        .xsmall()
                                        .label("Overwrite Anyway")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.save_active_note(true, cx);
                                        })),
                                ),
                        ),
                )
            })
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .flex()
                    .overflow_hidden()
                    .when(show_editor, |this| {
                        this.child(
                            div()
                                .flex_1()
                                .h_full()
                                .overflow_hidden()
                                .when(show_preview, |d| d.border_r_1().border_color(border))
                                .child(
                                    Editor::new(&self.editor_state)
                                        .h_full()
                                        .bordered(false)
                                        .appearance(false),
                                ),
                        )
                    })
                    .when(show_preview, |this| {
                        this.child(
                            div()
                                .id("markdown-preview-scroll")
                                .flex_1()
                                .h_full()
                                .overflow_y_scroll()
                                .p_6()
                                .flex()
                                .flex_col()
                                .when(!note_title.is_empty(), |col| {
                                    col.child(
                                        div()
                                            .text_2xl()
                                            .font_bold()
                                            .pb_3()
                                            .mb_4()
                                            .border_b_1()
                                            .border_color(border)
                                            .child(note_title.clone()),
                                    )
                                })
                                .child(
                                    TextView::markdown(
                                        "markdown-preview",
                                        self.preview_content.clone(),
                                    )
                                    .on_link_click(move |url, _, window, cx| {
                                        if let Some(target) = decode_wikilink_target(url.as_ref()) {
                                            let _ = weak_self.update(cx, |view, cx| {
                                                view.open_wikilink(&target, window, cx);
                                            });
                                        } else {
                                            cx.open_url(url.as_ref());
                                        }
                                    }),
                                ),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_update_banner(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        if self.update_dismissed {
            return None;
        }
        let theme = cx.theme();
        let border = theme.border;
        let bg = theme.secondary;
        let fg = theme.foreground;

        match &self.update_status {
            UpdateStatus::Available(info) => {
                let info_for_dl = info.clone();
                let release_url = info.release_url.clone();
                let msg = format!(
                    "Update v{} is available (current: v{CURRENT_VERSION})",
                    info.version
                );
                Some(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px_3()
                        .py_1()
                        .bg(bg)
                        .border_b_1()
                        .border_color(border)
                        .text_xs()
                        .text_color(fg)
                        .child(msg)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    Button::new("update-download-btn")
                                        .primary()
                                        .xsmall()
                                        .label("Download Update")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.start_download_update(info_for_dl.clone(), cx);
                                        })),
                                )
                                .child(
                                    Button::new("update-notes-btn")
                                        .ghost()
                                        .xsmall()
                                        .label("Release Notes")
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.open_url(&release_url);
                                        })),
                                )
                                .child(
                                    Button::new("update-dismiss-btn")
                                        .ghost()
                                        .xsmall()
                                        .label("×")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.update_dismissed = true;
                                            cx.notify();
                                        })),
                                ),
                        )
                        .into_any_element(),
                )
            }
            UpdateStatus::Downloading { version } => Some(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_1()
                    .bg(bg)
                    .border_b_1()
                    .border_color(border)
                    .text_xs()
                    .text_color(fg)
                    .child(format!(
                        "Downloading update v{version} and verifying checksum..."
                    ))
                    .into_any_element(),
            ),
            UpdateStatus::ReadyToInstall {
                version,
                installer_path,
            } => {
                let path = installer_path.clone();
                Some(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px_3()
                        .py_1()
                        .bg(bg)
                        .border_b_1()
                        .border_color(border)
                        .text_xs()
                        .text_color(fg)
                        .child(format!("Update v{version} is ready to install."))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    Button::new("update-install-btn")
                                        .primary()
                                        .xsmall()
                                        .label("Install & Quit")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.install_downloaded_update(path.clone(), cx);
                                        })),
                                )
                                .child(
                                    Button::new("update-install-dismiss-btn")
                                        .ghost()
                                        .xsmall()
                                        .label("Later")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.update_dismissed = true;
                                            cx.notify();
                                        })),
                                ),
                        )
                        .into_any_element(),
                )
            }
            UpdateStatus::Error(err) => Some(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_1()
                    .bg(bg)
                    .border_b_1()
                    .border_color(border)
                    .text_xs()
                    .text_color(theme.danger)
                    .child(format!("Update error: {err}"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("update-retry-btn")
                                    .ghost()
                                    .xsmall()
                                    .label("Retry")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.check_for_updates(false, cx);
                                    })),
                            )
                            .child(
                                Button::new("update-releases-btn")
                                    .ghost()
                                    .xsmall()
                                    .label("Open Releases")
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.open_url(RELEASES_PAGE_URL);
                                    })),
                            )
                            .child(
                                Button::new("update-err-dismiss-btn")
                                    .ghost()
                                    .xsmall()
                                    .label("×")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.update_dismissed = true;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .into_any_element(),
            ),
            UpdateStatus::Idle | UpdateStatus::Checking | UpdateStatus::UpToDate => None,
        }
    }

    fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let border = theme.border;
        let bg = theme.title_bar;
        let muted_fg = theme.muted_foreground;

        let active_path = self
            .active_tab
            .and_then(|i| self.tabs.get(i))
            .map(|t| t.path.clone())
            .unwrap_or_default();

        let save_text = match &self.save_state {
            SaveState::Idle => String::new(),
            SaveState::Saved => "Saved".to_string(),
            SaveState::Unsaved => "Unsaved".to_string(),
            SaveState::Saving => "Saving...".to_string(),
            SaveState::Conflict => "Conflict!".to_string(),
            SaveState::Error(e) => format!("Save Error: {e}"),
        };

        let left_text = if let Some(msg) = &self.status_message {
            msg.clone()
        } else if !active_path.is_empty() {
            active_path
        } else {
            "Ready".to_string()
        };

        let conn_badge = self.backend.as_ref().map(|b| match b.connection_state() {
            ConnectionState::Local => ("●", theme.muted_foreground, "Local".to_string()),
            ConnectionState::Connected => ("●", theme.success, "SSH Connected".to_string()),
            ConnectionState::Connecting => ("●", theme.warning, "SSH Connecting...".to_string()),
            ConnectionState::Reconnecting => {
                ("●", theme.warning, "SSH Reconnecting...".to_string())
            }
            ConnectionState::Disconnected => ("●", theme.danger, "SSH Disconnected".to_string()),
            ConnectionState::Error(e) => ("●", theme.danger, format!("SSH Error: {e}")),
        });

        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(26.))
            .px_3()
            .bg(bg)
            .border_t_1()
            .border_color(border)
            .text_xs()
            .text_color(muted_fg)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .when_some(conn_badge, |row, (dot, color, label)| {
                        row.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(div().text_color(color).child(dot))
                                .child(label),
                        )
                    })
                    .child(left_text),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .when(!save_text.is_empty(), |d| d.child(save_text))
                    .when(self.active_tab.is_some(), |d| {
                        d.child(format!("{} words", self.active_word_count()))
                    })
                    .child("Ctrl+O Switcher · Ctrl+Shift+F Search · Ctrl+S Save")
                    .child({
                        let label = match &self.update_status {
                            UpdateStatus::Checking => "Checking updates...".to_string(),
                            UpdateStatus::Available(info) => format!("Update v{}", info.version),
                            UpdateStatus::Downloading { version } => {
                                format!("Downloading v{version}...")
                            }
                            UpdateStatus::ReadyToInstall { version, .. } => {
                                format!("Install v{version}")
                            }
                            UpdateStatus::UpToDate => format!("v{CURRENT_VERSION} ✓"),
                            UpdateStatus::Idle | UpdateStatus::Error(_) => {
                                format!("v{CURRENT_VERSION}")
                            }
                        };
                        let highlight = matches!(
                            self.update_status,
                            UpdateStatus::Available(_) | UpdateStatus::ReadyToInstall { .. }
                        );
                        div()
                            .id("status-update-btn")
                            .cursor_pointer()
                            .px_1()
                            .rounded_sm()
                            .when(highlight, |d| d.text_color(theme.primary).font_semibold())
                            .on_click(cx.listener(|this, _, _, cx| {
                                if matches!(
                                    this.update_status,
                                    UpdateStatus::Available(_)
                                        | UpdateStatus::ReadyToInstall { .. }
                                ) {
                                    this.update_dismissed = false;
                                    cx.notify();
                                } else {
                                    this.check_for_updates(false, cx);
                                }
                            }))
                            .child(label)
                    }),
            )
    }
}

impl Focusable for WorkspaceView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for WorkspaceView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();

        div()
            .key_context("Workspace")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &SaveNote, _, cx| {
                this.save_active_note(false, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                this.sidebar_open = !this.sidebar_open;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CycleViewMode, _, cx| {
                this.view_mode = this.view_mode.next();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NewNote, window, cx| {
                this.start_create_note(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                if let Some(idx) = this.active_tab {
                    this.close_tab(idx, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleTheme, window, cx| {
                this.toggle_theme(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenQuickSwitcher, window, cx| {
                this.quick_switcher
                    .open_with_index(&this.vault_index, window, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &OpenGlobalSearch, window, cx| {
                this.search_modal.open_dialog(window, cx);
                cx.notify();
            }))
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(self.render_top_bar(cx))
            .when_some(self.render_update_banner(cx), |root, banner| {
                root.child(banner)
            })
            .child(
                div()
                    .flex()
                    .flex_1()
                    .w_full()
                    .overflow_hidden()
                    .when(self.sidebar_open, |this| {
                        this.child(self.render_sidebar(cx))
                    })
                    .child(self.render_main_pane(cx)),
            )
            .child(self.render_status_bar(cx))
            .when(self.ssh_dialog.open, |root| {
                root.child(render_ssh_dialog(
                    &self.ssh_dialog,
                    &self.config.ssh_profiles,
                    |this, _, cx| {
                        this.ssh_dialog.close();
                        cx.notify();
                    },
                    |this, window, cx| {
                        this.connect_ssh_from_dialog(window, cx);
                    },
                    |this, window, cx| {
                        this.trust_pending_host_key(window, cx);
                    },
                    |this, _, cx| {
                        this.ssh_dialog.save_to_keychain = !this.ssh_dialog.save_to_keychain;
                        cx.notify();
                    },
                    |this, profile, window, cx| {
                        this.ssh_dialog.fill_from_profile(&profile, window, cx);
                        cx.notify();
                    },
                    |this, suggestion, window, cx| {
                        this.ssh_dialog
                            .fill_from_suggestion(&suggestion, window, cx);
                        cx.notify();
                    },
                    cx,
                ))
            })
            .when(self.quick_switcher.open, |root| {
                root.child(render_quick_switcher(
                    &self.quick_switcher,
                    |this, _, cx| {
                        this.quick_switcher.close();
                        cx.notify();
                    },
                    |this, path, window, cx| {
                        this.quick_switcher.close();
                        this.open_file(path, window, cx);
                        cx.notify();
                    },
                    cx,
                ))
            })
            .when(self.search_modal.open, |root| {
                root.child(render_search_modal(
                    &self.search_modal,
                    |this, _, cx| {
                        this.search_modal.close();
                        cx.notify();
                    },
                    |this, _, cx| {
                        this.run_global_search(cx);
                    },
                    |this, path, window, cx| {
                        this.search_modal.close();
                        this.open_file(path, window, cx);
                        cx.notify();
                    },
                    cx,
                ))
            })
    }
}

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::theme::ActiveTheme;
use gpui_kit::component::{Sizable, StyledExt};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, SharedString, Window, div, px, rgba};

use crate::backend::ssh::SshConnectParams;
use crate::backend::ssh::config::{SshHostSuggestion, discover_ssh_hosts};
use crate::config::SshVaultProfile;

#[derive(Clone)]
pub struct PendingHostKey {
    pub host: String,
    pub port: u16,
    pub key_type: String,
    pub fingerprint: String,
    pub params: SshConnectParams,
}

pub struct SshDialogState {
    pub open: bool,
    pub host_input: Entity<InputState>,
    pub port_input: Entity<InputState>,
    pub user_input: Entity<InputState>,
    pub path_input: Entity<InputState>,
    pub key_input: Entity<InputState>,
    pub secret_input: Entity<InputState>,
    pub save_to_keychain: bool,
    pub connecting: bool,
    pub error: Option<String>,
    pub pending_host_key: Option<PendingHostKey>,
    pub discovered_hosts: Vec<SshHostSuggestion>,
}

impl SshDialogState {
    pub fn new<V: 'static>(window: &mut Window, cx: &mut Context<V>) -> Self {
        let host_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("e.g. 192.168.1.10 or my-server"));
        let port_input = cx.new(|cx| InputState::new(window, cx).placeholder("22"));
        port_input.update(cx, |s, cx| s.set_value("22", window, cx));
        let user_input = cx.new(|cx| InputState::new(window, cx).placeholder("e.g. ubuntu"));
        let path_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("e.g. /home/ubuntu/notes"));
        let key_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("~/.ssh/id_ed25519 (optional)"));
        let secret_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Password or key passphrase (optional)")
                .masked(true)
        });

        Self {
            open: false,
            host_input,
            port_input,
            user_input,
            path_input,
            key_input,
            secret_input,
            save_to_keychain: false,
            connecting: false,
            error: None,
            pending_host_key: None,
            discovered_hosts: Vec::new(),
        }
    }

    pub fn open_dialog(&mut self) {
        self.open = true;
        self.error = None;
        self.pending_host_key = None;
        self.connecting = false;
        self.discovered_hosts = discover_ssh_hosts();
    }

    pub fn close(&mut self) {
        self.open = false;
        self.connecting = false;
        self.pending_host_key = None;
        self.error = None;
    }

    pub fn fill_from_suggestion<V: 'static>(
        &mut self,
        s: &SshHostSuggestion,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        self.host_input
            .update(cx, |i, cx| i.set_value(s.hostname.clone(), window, cx));
        self.port_input
            .update(cx, |i, cx| i.set_value(s.port.to_string(), window, cx));
        if let Some(u) = &s.username {
            self.user_input
                .update(cx, |i, cx| i.set_value(u.clone(), window, cx));
        }
        if let Some(k) = &s.identity_file {
            self.key_input
                .update(cx, |i, cx| i.set_value(k.clone(), window, cx));
        }
        self.error = None;
    }

    pub fn fill_from_profile<V: 'static>(
        &mut self,
        p: &SshVaultProfile,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        self.host_input
            .update(cx, |i, cx| i.set_value(p.host.clone(), window, cx));
        self.port_input
            .update(cx, |i, cx| i.set_value(p.port.to_string(), window, cx));
        self.user_input
            .update(cx, |i, cx| i.set_value(p.username.clone(), window, cx));
        self.path_input
            .update(cx, |i, cx| i.set_value(p.remote_path.clone(), window, cx));
        self.key_input.update(cx, |i, cx| {
            i.set_value(p.identity_file.clone().unwrap_or_default(), window, cx)
        });
        self.error = None;
    }

    pub fn build_params<V: 'static>(&self, cx: &Context<V>) -> Result<SshConnectParams, String> {
        let host = self.host_input.read(cx).value().trim().to_string();
        if host.is_empty() {
            return Err("Host is required.".to_string());
        }
        let port_raw = self.port_input.read(cx).value().trim().to_string();
        let port = if port_raw.is_empty() {
            22
        } else {
            port_raw
                .parse::<u16>()
                .map_err(|_| "Port must be a valid number (1-65535).".to_string())?
        };
        let username = self.user_input.read(cx).value().trim().to_string();
        if username.is_empty() {
            return Err("Username is required.".to_string());
        }
        let remote_path = self.path_input.read(cx).value().trim().to_string();
        let remote_path = if remote_path.is_empty() {
            ".".to_string()
        } else {
            remote_path
        };

        let key_raw = self.key_input.read(cx).value().trim().to_string();
        let identity_file = (!key_raw.is_empty()).then_some(key_raw);

        let secret_raw = self.secret_input.read(cx).value().to_string();
        let secret = (!secret_raw.is_empty()).then_some(secret_raw);

        Ok(SshConnectParams {
            host,
            port,
            username,
            remote_path,
            identity_file,
            password: secret.clone(),
            passphrase: secret,
            save_secret_to_keychain: self.save_to_keychain,
            trust_fingerprint: None,
        })
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_ssh_dialog<V: 'static>(
    state: &SshDialogState,
    saved_profiles: &[SshVaultProfile],
    on_close: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    on_connect: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    on_trust_host_key: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    on_toggle_keychain: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    on_pick_profile: impl Fn(&mut V, SshVaultProfile, &mut Window, &mut Context<V>) + Clone + 'static,
    on_pick_suggestion: impl Fn(&mut V, SshHostSuggestion, &mut Window, &mut Context<V>)
    + Clone
    + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let theme = cx.theme();
    let bg = theme.popover;
    let border = theme.border;
    let fg = theme.foreground;
    let muted_fg = theme.muted_foreground;
    let danger = theme.danger;

    let close_cb = std::rc::Rc::new(on_close);
    let close_cb2 = close_cb.clone();

    div()
        .id("ssh-modal-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x0000_0088))
        .child(
            div()
                .id("ssh-modal-card")
                .w(px(520.))
                .max_h(px(640.))
                .overflow_y_scroll()
                .bg(bg)
                .border_1()
                .border_color(border)
                .rounded_lg()
                .p_5()
                .flex()
                .flex_col()
                .gap_3()
                .text_color(fg)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_base()
                                .font_semibold()
                                .child("Connect to Remote SSH Vault"),
                        )
                        .child(
                            Button::new("ssh-close-x")
                                .ghost()
                                .xsmall()
                                .label("×")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    close_cb(this, window, cx);
                                })),
                        ),
                )
                // Saved profiles
                .when(!saved_profiles.is_empty(), |card| {
                    card.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(muted_fg)
                                    .child("SAVED SSH VAULTS"),
                            )
                            .child(div().flex().flex_wrap().gap_1().children(
                                saved_profiles.iter().enumerate().map(|(i, p)| {
                                    let profile = p.clone();
                                    let cb = on_pick_profile.clone();
                                    Button::new(SharedString::from(format!("ssh-prof-{i}")))
                                        .outline()
                                        .xsmall()
                                        .label(p.name.clone())
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            cb(this, profile.clone(), window, cx);
                                        }))
                                }),
                            )),
                    )
                })
                // Discovered ~/.ssh/config hosts
                .when(!state.discovered_hosts.is_empty(), |card| {
                    card.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(muted_fg)
                                    .child("FROM ~/.ssh/config"),
                            )
                            .child(div().flex().flex_wrap().gap_1().children(
                                state.discovered_hosts.iter().enumerate().map(|(i, h)| {
                                    let suggestion = h.clone();
                                    let cb = on_pick_suggestion.clone();
                                    Button::new(SharedString::from(format!("ssh-cfg-{i}")))
                                        .ghost()
                                        .xsmall()
                                        .label(h.alias.clone())
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            cb(this, suggestion.clone(), window, cx);
                                        }))
                                }),
                            )),
                    )
                })
                // Host + Port row
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().text_xs().text_color(muted_fg).child("Host"))
                                .child(Input::new(&state.host_input).small()),
                        )
                        .child(
                            div()
                                .w(px(90.))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().text_xs().text_color(muted_fg).child("Port"))
                                .child(Input::new(&state.port_input).small()),
                        ),
                )
                // User + Remote Path
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            div()
                                .w(px(160.))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().text_xs().text_color(muted_fg).child("Username"))
                                .child(Input::new(&state.user_input).small()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(muted_fg)
                                        .child("Remote Vault Path"),
                                )
                                .child(Input::new(&state.path_input).small()),
                        ),
                )
                // Identity File
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div().text_xs().text_color(muted_fg).child(
                                "Private Key Path (leave blank for SSH agent / default keys)",
                            ),
                        )
                        .child(Input::new(&state.key_input).small()),
                )
                // Password / Passphrase
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted_fg)
                                .child("Password or Key Passphrase (optional)"),
                        )
                        .child(Input::new(&state.secret_input).small()),
                )
                // Keychain toggle
                .child(
                    div().flex().items_center().gap_2().child(
                        Button::new("ssh-toggle-keychain")
                            .ghost()
                            .xsmall()
                            .label(if state.save_to_keychain {
                                "[x] Save secret in OS Keychain"
                            } else {
                                "[ ] Save secret in OS Keychain"
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                on_toggle_keychain(this, window, cx);
                            })),
                    ),
                )
                // Unknown host key verification prompt
                .when_some(state.pending_host_key.as_ref(), |card, hk| {
                    card.child(
                        div()
                            .p_3()
                            .rounded_md()
                            .border_1()
                            .border_color(border)
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div().text_xs().font_semibold().child(format!(
                                    "Unknown SSH Host Key for {}:{}",
                                    hk.host, hk.port
                                )),
                            )
                            .child(div().text_xs().text_color(muted_fg).child(format!(
                                "Key type: {}\nFingerprint: {}",
                                hk.key_type, hk.fingerprint
                            )))
                            .child(div().text_xs().text_color(muted_fg).child(
                                "Verify this fingerprint matches your server before trusting.",
                            )),
                    )
                })
                // Error message
                .when_some(state.error.as_ref(), |card, err| {
                    card.child(div().text_xs().text_color(danger).child(err.clone()))
                })
                // Footer buttons
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap_2()
                        .pt_2()
                        .child(
                            Button::new("ssh-cancel")
                                .outline()
                                .small()
                                .label("Cancel")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    close_cb2(this, window, cx);
                                })),
                        )
                        .when(state.pending_host_key.is_some(), |footer| {
                            footer.child(
                                Button::new("ssh-trust-connect")
                                    .primary()
                                    .small()
                                    .label(if state.connecting {
                                        "Connecting..."
                                    } else {
                                        "Trust & Connect"
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        on_trust_host_key(this, window, cx);
                                    })),
                            )
                        })
                        .when(state.pending_host_key.is_none(), |footer| {
                            footer.child(
                                Button::new("ssh-connect")
                                    .primary()
                                    .small()
                                    .label(if state.connecting {
                                        "Connecting..."
                                    } else {
                                        "Connect"
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        on_connect(this, window, cx);
                                    })),
                            )
                        }),
                ),
        )
}

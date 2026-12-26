use gpui_kit::component::Sizable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::theme::ActiveTheme;
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, SharedString, Window, div, px, rgba};

use crate::markdown::index::VaultIndex;

const MAX_RESULTS: usize = 18;

pub struct QuickSwitcherState {
    pub open: bool,
    pub query_input: Entity<InputState>,
    pub results: Vec<String>,
}

impl QuickSwitcherState {
    pub fn new<V: 'static>(window: &mut Window, cx: &mut Context<V>) -> Self {
        let query_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Type to jump to a note..."));
        Self {
            open: false,
            query_input,
            results: Vec::new(),
        }
    }

    pub fn open_with_index<V: 'static>(
        &mut self,
        index: &VaultIndex,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        self.open = true;
        self.query_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.results = index.fuzzy_search("", MAX_RESULTS);
    }

    pub fn update_query(&mut self, query: &str, index: &VaultIndex) {
        self.results = index.fuzzy_search(query, MAX_RESULTS);
    }

    pub fn close(&mut self) {
        self.open = false;
    }
}

pub fn render_quick_switcher<V: 'static>(
    state: &QuickSwitcherState,
    on_close: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    on_select: impl Fn(&mut V, String, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let theme = cx.theme();
    let bg = theme.popover;
    let border = theme.border;
    let fg = theme.foreground;
    let muted_fg = theme.muted_foreground;
    let hover_bg = theme.list_hover;

    div()
        .id("quick-switcher-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .items_start()
        .justify_center()
        .pt(px(80.))
        .bg(rgba(0x0000_0066))
        .child(
            div()
                .id("quick-switcher-card")
                .w(px(540.))
                .max_h(px(460.))
                .bg(bg)
                .border_1()
                .border_color(border)
                .rounded_lg()
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .text_color(fg)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().child(Input::new(&state.query_input).small()))
                        .child(
                            Button::new("qs-close")
                                .ghost()
                                .xsmall()
                                .label("Esc")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_close(this, window, cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .id("qs-results-scroll")
                        .flex_1()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .when(state.results.is_empty(), |list| {
                            list.child(
                                div()
                                    .p_3()
                                    .text_xs()
                                    .text_color(muted_fg)
                                    .child("No matching notes found."),
                            )
                        })
                        .children(state.results.iter().enumerate().map(|(idx, path)| {
                            let path_clone = path.clone();
                            let cb = on_select.clone();
                            let name = path.rsplit('/').next().unwrap_or(path).to_string();
                            div()
                                .id(SharedString::from(format!("qs-item-{idx}")))
                                .flex()
                                .items_center()
                                .justify_between()
                                .px_3()
                                .py_1p5()
                                .rounded_sm()
                                .cursor_pointer()
                                .hover(|s| s.bg(hover_bg))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cb(this, path_clone.clone(), window, cx);
                                }))
                                .child(div().text_sm().child(name))
                                .child(div().text_xs().text_color(muted_fg).child(path.clone()))
                        })),
                ),
        )
}

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::theme::ActiveTheme;
use gpui_kit::component::{Sizable, StyledExt};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, SharedString, Window, div, px, rgba};

use crate::backend::SearchMatch;

pub struct SearchModalState {
    pub open: bool,
    pub query_input: Entity<InputState>,
    pub searching: bool,
    pub results: Vec<SearchMatch>,
    pub error: Option<String>,
}

impl SearchModalState {
    pub fn new<V: 'static>(window: &mut Window, cx: &mut Context<V>) -> Self {
        let query_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Search across vault (Enter to search)...")
        });
        Self {
            open: false,
            query_input,
            searching: false,
            results: Vec::new(),
            error: None,
        }
    }

    pub fn open_dialog<V: 'static>(&mut self, window: &mut Window, cx: &mut Context<V>) {
        self.open = true;
        self.error = None;
        self.query_input
            .update(cx, |s, cx| s.set_value("", window, cx));
    }

    pub fn close(&mut self) {
        self.open = false;
        self.searching = false;
    }
}

pub fn render_search_modal<V: 'static>(
    state: &SearchModalState,
    on_close: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    on_search: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    on_select: impl Fn(&mut V, String, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let theme = cx.theme();
    let bg = theme.popover;
    let border = theme.border;
    let fg = theme.foreground;
    let muted_fg = theme.muted_foreground;
    let hover_bg = theme.list_hover;
    let danger = theme.danger;

    div()
        .id("search-modal-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .items_start()
        .justify_center()
        .pt(px(70.))
        .bg(rgba(0x0000_0066))
        .child(
            div()
                .id("search-modal-card")
                .w(px(620.))
                .max_h(px(520.))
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
                            Button::new("search-run-btn")
                                .primary()
                                .xsmall()
                                .label(if state.searching {
                                    "Searching..."
                                } else {
                                    "Search"
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_search(this, window, cx);
                                })),
                        )
                        .child(
                            Button::new("search-close-btn")
                                .ghost()
                                .xsmall()
                                .label("×")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_close(this, window, cx);
                                })),
                        ),
                )
                .when_some(state.error.as_ref(), |card, err| {
                    card.child(div().text_xs().text_color(danger).child(err.clone()))
                })
                .child(
                    div()
                        .id("search-results-scroll")
                        .flex_1()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .when(!state.searching && state.results.is_empty(), |list| {
                            list.child(
                                div()
                                    .p_3()
                                    .text_xs()
                                    .text_color(muted_fg)
                                    .child("Type a query and press Enter to search all Markdown files in the vault."),
                            )
                        })
                        .children(state.results.iter().take(100).enumerate().map(|(idx, hit)| {
                            let path_clone = hit.path.clone();
                            let cb = on_select.clone();
                            div()
                                .id(SharedString::from(format!("search-hit-{idx}")))
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .px_3()
                                .py_1p5()
                                .rounded_sm()
                                .cursor_pointer()
                                .hover(|s| s.bg(hover_bg))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cb(this, path_clone.clone(), window, cx);
                                }))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .child(format!("{}:{}", hit.path, hit.line_number)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(muted_fg)
                                        .child(hit.line_text.clone()),
                                )
                        })),
                ),
        )
}

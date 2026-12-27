#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backend;
mod config;
mod logging;
mod markdown;
mod runtime;
mod ui;
mod updater;

use gpui_kit::{AppContext, Bounds, TaskExt, WindowBounds, WindowOptions, px, size};

use crate::runtime::TokioRuntime;
use crate::ui::workspace::{WorkspaceView, bind_keys};

fn main() {
    logging::install_panic_hook();

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            TokioRuntime::init(cx);
            bind_keys(cx);

            let bounds = Bounds::centered(None, size(px(1200.), px(780.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..WindowOptions::default()
            };

            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| WorkspaceView::new(window, cx))
            })
            .detach_and_log_err(cx);
        });
}

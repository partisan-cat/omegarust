// SPDX-License-Identifier: GPL-3.0-or-later
//! OmegaQ's translation editor.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod commands;
mod concordance;
mod editor;
mod entry;
mod faces;
mod filter;
mod grammar;
mod grid;
mod heights;
mod limits;
mod look;
mod marking;
mod matches;
mod options;
mod pace;
mod pages;
mod pick;
mod quality;
mod reading;
mod replace;
mod ribbon;
mod settings;
mod side;
mod spelling;
mod start;
mod tags;
mod terms;
mod texts;
mod work;

use std::path::PathBuf;

use editor::Editor;
use gpui_kit::{
    AppContext as _, TaskExt as _, TitlebarOptions, WindowBounds, WindowOptions, assets::AllAssets,
    px, size,
};
use settings::Settings;

fn main() {
    let files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    gpui_kit::application().with_assets(AllAssets).run(|cx| {
        let settings = Settings::load();
        gpui_kit::init(cx);
        commands::bind(&settings, cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1360.), px(840.)), cx)),
            window_min_size: Some(size(px(720.), px(420.))),
            titlebar: Some(TitlebarOptions {
                title: Some(texts::t("app.title").into()),
                ..TitlebarOptions::default()
            }),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| Editor::new(settings, files, window, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

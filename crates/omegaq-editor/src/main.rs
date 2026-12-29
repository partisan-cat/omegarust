// SPDX-License-Identifier: GPL-3.0-or-later
//! OmegaQ's translation editor.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod actions;
mod alignment;
mod away;
mod building;
mod changes;
mod commands;
mod comparison;
mod concordance;
mod corrections;
mod cutting;
mod dashboard;
mod editor;
mod entry;
mod extraction;
mod faces;
mod filter;
mod forgetting;
mod grammar;
mod grid;
mod heights;
mod home;
mod inside;
mod keys;
mod kits;
mod layout;
mod library;
mod limits;
mod look;
mod lqa;
mod marking;
mod matches;
mod mine;
mod online;
mod options;
mod pace;
mod pages;
mod palette;
mod panes;
mod pick;
mod platforms;
mod progress;
mod quality;
mod queries;
mod querywindow;
mod reading;
mod renewal;
mod replace;
mod reviewing;
mod ribbon;
mod screenshots;
mod server;
mod servercare;
mod serverlibrary;
mod serverpage;
mod settings;
mod sharing;
mod shotsetup;
mod shotwindow;
mod side;
mod slices;
mod spelling;
mod start;
mod tags;
mod tagwindow;
mod termlist;
mod terms;
mod texts;
mod there;
mod tmlist;
mod tmreplace;
mod updating;
mod views;
mod weights;
mod wizard;
mod work;

use std::path::PathBuf;

use editor::Editor;
use gpui_kit::{
    App, AppContext as _, Bounds, TaskExt as _, TitlebarOptions, WindowBounds, WindowOptions,
    assets::AllAssets, point, px, size,
};
use omegaq_core::customer::customer;
use settings::Settings;

/// Where the window was the last time, if that is still on a screen; or else in the middle.
fn place(settings: &Settings, cx: &App) -> WindowBounds {
    let before = settings.window.map(|[x, y, w, h]| Bounds {
        origin: point(px(x), px(y)),
        size: size(px(w.max(720.)), px(h.max(420.))),
    });
    // enough of its top to take hold of it
    let seen = before.filter(|b| {
        let top = Bounds {
            origin: b.origin,
            size: size(b.size.width, px(30.)),
        };
        cx.displays().iter().any(|d| {
            let both = d.bounds().intersect(&top);
            both.size.width > px(200.) && both.size.height > px(20.)
        })
    });
    match seen {
        Some(b) if settings.maximized => WindowBounds::Maximized(b),
        Some(b) => WindowBounds::Windowed(b),
        None => WindowBounds::centered(None, size(px(1360.), px(840.)), cx),
    }
}

fn main() {
    let files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    gpui_kit::application().with_assets(AllAssets).run(|cx| {
        let settings = Settings::load();
        omegaq_net::renewal::tidy();
        gpui_kit::init(cx);
        commands::bind(&settings, cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let options = WindowOptions {
            window_bounds: Some(place(&settings, cx)),
            window_min_size: Some(size(px(720.), px(420.))),
            titlebar: Some(TitlebarOptions {
                title: Some(settings.title(texts::t("app.title")).into()),
                ..TitlebarOptions::default()
            }),
            app_id: customer().map(|c| c.id.clone()),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| Editor::new(settings, files, window, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

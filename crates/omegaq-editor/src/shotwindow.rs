// SPDX-License-Identifier: GPL-3.0-or-later
//! The large window for screenshots. It can stay on another monitor: it goes along with the open segment.

use std::sync::Arc;

use gpui_kit::{
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::screenshots::Picture;

use crate::{
    editor::Editor,
    screenshots::{Loaded, name_of},
    texts::{t, tw},
};

/// How far one can go in and out.
const SMALLEST: f32 = 0.05;
const LARGEST: f32 = 16.;

pub struct ShotWindow {
    editor: WeakEntity<Editor>,
    focus: FocusHandle,
    /// `None`: all of it is seen.
    zoom: Option<f32>,
    /// How far its middle is from the middle of the window.
    moved: Point<Pixels>,
    /// Where somebody holds it.
    held: Option<Point<Pixels>>,
    /// Where it is drawn.
    area: Bounds<Pixels>,
    /// The one that is seen; another one begins whole.
    seen: Option<Picture>,
    _subscriptions: [Subscription; 2],
}

/// How large a picture is so that all of it is seen; a small one stays as it is.
fn fit(size: Size<Pixels>, area: Size<Pixels>) -> f32 {
    if size.width <= px(0.) || size.height <= px(0.) {
        return 1.;
    }
    (area.width / size.width)
        .min(area.height / size.height)
        .clamp(SMALLEST, 1.)
}

impl ShotWindow {
    fn new(editor: &Entity<Editor>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            editor: editor.downgrade(),
            focus,
            zoom: None,
            moved: Point::default(),
            held: None,
            area: Bounds::default(),
            seen: None,
            _subscriptions: [
                cx.observe_in(editor, window, |_, editor, window, cx| {
                    if editor.read(cx).open.is_none() {
                        window.remove_window();
                    }
                    cx.notify();
                }),
                cx.observe_release_in(editor, window, |_, _, window, _| window.remove_window()),
            ],
        }
    }

    /// The size of a picture on this screen, at 100%.
    fn size(image: &Arc<Image>, window: &mut Window, cx: &mut App) -> Option<Size<Pixels>> {
        let drawn = Arc::clone(image).get_render_image(window, cx)?;
        let size = drawn.size(0);
        let scale = window.scale_factor();
        Some(size.map(|n| px(f32::from(px(i32::from(n) as f32)) / scale)))
    }

    /// Goes in or out, and what is at a place stays there.
    fn zoom_to(&mut self, zoom: f32, now: f32, at: Point<Pixels>, cx: &mut Context<Self>) {
        let zoom = zoom.clamp(SMALLEST, LARGEST);
        let from = at - self.area.center();
        let by = zoom / now;
        self.moved = Point {
            x: from.x - (from.x - self.moved.x) * by,
            y: from.y - (from.y - self.moved.y) * by,
        };
        self.zoom = Some(zoom);
        cx.notify();
    }

    fn whole(&mut self, cx: &mut Context<Self>) {
        self.zoom = None;
        self.moved = Point::default();
        cx.notify();
    }

    fn next(&mut self, by: isize, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.next_screenshot(by, cx))
            .ok();
    }
}

impl Render for ShotWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(editor) = self.editor.upgrade() else {
            return div().into_any_element();
        };
        let (look, picture, loaded, place, hint) = editor.update(cx, |editor, cx| {
            let (picture, place) = editor.screenshot_seen();
            let screens = editor.open.as_ref().map(|o| &o.screens);
            let loaded = picture.as_ref().and_then(|p| screens?.loaded(p)).cloned();
            let hint = picture.as_ref().filter(|_| loaded.is_none());
            let hint = hint.map(|p| editor.picture("large", p, px(400.), cx));
            (editor.look, picture, loaded, place, hint)
        });
        if picture != self.seen {
            self.seen.clone_from(&picture);
            self.zoom = None;
            self.moved = Point::default();
        }
        let image = match &loaded {
            Some(Loaded::Here(image)) => Some(Arc::clone(image)),
            _ => None,
        };
        let size = image.as_ref().and_then(|i| Self::size(i, window, cx));
        let now = self
            .zoom
            .unwrap_or_else(|| size.map_or(1., |s| fit(s, self.area.size)));
        let this = cx.entity().downgrade();
        let body = match (&loaded, &image, size) {
            (_, Some(image), Some(size)) => {
                let size = size.map(|n| n * now);
                let middle = self.area.size.center() + self.moved;
                img(ImageSource::Image(Arc::clone(image)))
                    .absolute()
                    .left(middle.x - size.width / 2.)
                    .top(middle.y - size.height / 2.)
                    .w(size.width)
                    .h(size.height)
                    .object_fit(ObjectFit::Fill)
                    .into_any_element()
            }
            (Some(Loaded::Not(why)), ..) => div()
                .p_5()
                .text_color(look.warning)
                .child(why.clone())
                .into_any_element(),
            (Some(_), ..) => div()
                .p_5()
                .text_color(look.text3)
                .child(t("shots.coming"))
                .into_any_element(),
            (None, ..) => div()
                .p_5()
                .text_color(look.text3)
                .map(|d| match hint {
                    Some(hint) => d.child(hint),
                    None => d.child(t("shots.none.here")),
                })
                .into_any_element(),
        };
        let (at, all) = place;
        let link = match &picture {
            Some(Picture::Link(link)) => Some(link.clone()),
            _ => None,
        };
        let middle = self.area.center();
        #[expect(clippy::cast_possible_truncation, reason = "it is between 5 and 1,600")]
        let percent = (now * 100.).round() as i32;
        div()
            .key_context("ShotWindow")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                match e.keystroke.key.as_str() {
                    "escape" => window.remove_window(),
                    "left" | "pageup" => this.next(-1, cx),
                    "right" | "pagedown" => this.next(1, cx),
                    "+" | "=" => this.zoom_to(now * 1.25, now, middle, cx),
                    "-" => this.zoom_to(now / 1.25, now, middle, cx),
                    "0" => this.whole(cx),
                    "1" => this.zoom_to(1., now, middle, cx),
                    _ => {}
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(look.app)
            .text_color(look.text)
            .text_size(px(12.))
            .child(
                div()
                    .id("shot-area")
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .overflow_hidden()
                    .child(
                        canvas(
                            move |bounds, _, cx| {
                                this.update(cx, |this, cx| {
                                    if this.area != bounds {
                                        this.area = bounds;
                                        cx.notify();
                                    }
                                })
                                .ok();
                            },
                            |_, (), _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(body)
                    .when(image.is_some(), |d| {
                        d.cursor(if self.held.is_some() {
                            CursorStyle::ClosedHand
                        } else {
                            CursorStyle::OpenHand
                        })
                        .on_scroll(cx.listener(move |this, e: &ScrollEvent, _, cx| {
                            let lines = match e.delta {
                                ScrollDelta::Lines(l) => l.y,
                                ScrollDelta::Pixels(p) => p.y / px(40.),
                            };
                            let by = 1.1_f32.powf(lines.clamp(-4., 4.));
                            this.zoom_to(now * by, now, e.position, cx);
                        }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                                if e.click_count == 2 {
                                    if this.zoom.is_some() {
                                        this.whole(cx);
                                    } else {
                                        this.zoom_to(1., now, e.position, cx);
                                    }
                                    return;
                                }
                                this.zoom = Some(now);
                                this.held = Some(e.position);
                                cx.notify();
                            }),
                        )
                        .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                            if e.pressed_button != Some(MouseButton::Left) {
                                this.held = None;
                            }
                            if let Some(held) = this.held {
                                this.moved += e.position - held;
                                this.held = Some(e.position);
                                cx.notify();
                            }
                        }))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.held = None;
                                cx.notify();
                            }),
                        )
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(look.border)
                    .bg(look.panel)
                    .when(all > 1, |d| {
                        let step = |id: &'static str, icon: &str, by: isize| {
                            Button::new(id)
                                .small()
                                .icon(
                                    gpui_kit::component::Icon::empty()
                                        .path(format!("icons/{icon}.svg")),
                                )
                                .tooltip(t(id))
                                .disabled(if by < 0 { at == 0 } else { at + 1 >= all })
                                .on_click(cx.listener(move |this, _, _, cx| this.next(by, cx)))
                        };
                        d.child(step("shots.before", "chevron-left", -1))
                            .child(tw("shots.count", &[&(at + 1), &all]))
                            .child(step("shots.next", "chevron-right", 1))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(look.text2)
                            .children(picture.as_ref().map(name_of)),
                    )
                    .children(link.map(|link| {
                        Button::new("shot-browser")
                            .small()
                            .ghost()
                            .label(t("shots.browser"))
                            .on_click(move |_, _, cx| cx.open_url(&link))
                    }))
                    .when(image.is_some(), |d| {
                        d.child(
                            div()
                                .text_color(look.text3)
                                .child(tw("shots.percent", &[&percent])),
                        )
                        .child(
                            Button::new("shot-whole")
                                .small()
                                .label(t("shots.whole"))
                                .on_click(cx.listener(|this, _, _, cx| this.whole(cx))),
                        )
                        .child(
                            Button::new("shot-full")
                                .small()
                                .label(tw("shots.percent", &[&100]))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.zoom_to(1., now, middle, cx);
                                })),
                        )
                    }),
            )
            .into_any_element()
    }
}

impl Editor {
    /// The picture of the large window, its place among those of the segment, and how many there are.
    pub fn screenshot_seen(&self) -> (Option<Picture>, (usize, usize)) {
        let all = self.shots_here();
        let asked = self
            .open
            .as_ref()
            .and_then(|o| o.screens.looking_at.clone());
        let at = asked
            .as_ref()
            .map(|p| all.iter().position(|s| s.picture == *p));
        match at {
            Some(Some(at)) => (asked, (at, all.len())),
            // of another segment: a query in the list of all queries
            Some(None) => (asked, (0, 1)),
            None => (all.first().map(|s| s.picture.clone()), (0, all.len())),
        }
    }

    fn next_screenshot(&mut self, by: isize, cx: &mut Context<Self>) {
        let all = self.shots_here();
        let (_, (at, _)) = self.screenshot_seen();
        let Some(next) = at.checked_add_signed(by).and_then(|n| all.get(n)) else {
            return;
        };
        if let Some(o) = &mut self.open {
            o.screens.looking_at = Some(next.picture.clone());
        }
        self.want_screenshots(cx);
        cx.notify();
    }

    /// Opens the large window, or brings it to the front.
    pub fn show_screenshot(
        &mut self,
        picture: Option<Picture>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(o) = &mut self.open else {
            return;
        };
        o.screens.looking_at = picture;
        self.want_screenshots(cx);
        cx.notify();
        if let Some(there) = self.shot_window {
            let shown = there.update(cx, |_, window, _| window.activate_window());
            if shown.is_ok() {
                return;
            }
        }
        let editor = cx.entity();
        let size = size(px(960.), px(720.));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                window.display(cx).map(|d| d.id()),
                size,
                cx,
            ))),
            window_min_size: Some(self::size(px(420.), px(300.))),
            titlebar: Some(TitlebarOptions {
                title: Some(t("side.screenshots").into()),
                ..TitlebarOptions::default()
            }),
            ..WindowOptions::default()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| ShotWindow::new(&editor, window, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = opened.await;
            this.update(cx, |this, cx| match opened {
                Ok((window, _)) => this.shot_window = Some(window),
                Err(e) => this.say_bad(e.to_string(), cx),
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{fit, px, size};

    #[test]
    fn all_of_a_picture() {
        let area = size(px(400.), px(300.));
        let of = |w: f32, h: f32| fit(size(px(w), px(h)), area);
        assert!((of(800., 300.) - 0.5).abs() < 1e-6);
        assert!((of(400., 1200.) - 0.25).abs() < 1e-6);
        // a small one is not made larger, and one that has not come yet divides nothing by zero
        assert!((of(40., 30.) - 1.).abs() < 1e-6);
        assert!((of(0., 0.) - 1.).abs() < 1e-6);
    }
}

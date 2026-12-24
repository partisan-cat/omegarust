// SPDX-License-Identifier: GPL-3.0-or-later
//! Module 0: a throwaway trial of the translation grid, to see whether GPUI Kit can carry a professional
//! translation editor (gate A of the roadmap). Nothing typed here is saved.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod look;
mod measure;
mod samples;
mod tags;

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use gpui_kit::{
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{InlineToken, InputEvent, Textarea, TextareaState},
    },
    prelude::FluentBuilder as _,
    *,
};
use look::Look;
use measure::{Scroll, Times};
use samples::{Segment, State};
use tags::Names;

actions!(grid, [SwitchSide, NextTag, Previous, Next]);

/// The space the toolkit's text box leaves around its text.
const SPACE_X: f32 = 10.;
const SPACE_Y: f32 = 8.;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Side {
    Source,
    Target,
}

struct Grid {
    segments: Vec<Segment>,
    files: Vec<String>,
    list: ListState,
    active: usize,
    names: Names,
    source: Entity<TextareaState>,
    target: Entity<TextareaState>,
    side: Side,
    short: bool,
    /// Left and Right in Hebrew and Arabic: as seen on the screen, or in the order of reading.
    as_seen: bool,
    look: Look,
    key_at: Option<Instant>,
    typed: bool,
    typing: Times,
    scroll: Option<Scroll>,
    scrolled: Option<Scroll>,
    testing: bool,
    memory: Option<usize>,
    loaded_in: Duration,
    note: SharedString,
    /// The text boxes of the rows in sight that are not open: (row, side) -> (last picture, box).
    closed: HashMap<(usize, Side), (u64, Entity<TextareaState>)>,
    picture: u64,
    _subscriptions: Vec<Subscription>,
}

impl Grid {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let t = Instant::now();
        let loaded = samples::load();
        let loaded_in = t.elapsed();
        let text_box = |window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(1, 200)
                    .submit_on_enter(true)
            })
        };
        let (source, target) = (text_box(window, cx), text_box(window, cx));
        let this_grid = cx.entity().downgrade();
        let list = ListState::new(loaded.segments.len(), ListAlignment::Top, px(300.))
            .with_uniform_item_height(px(30.));
        let subscriptions = vec![
            cx.subscribe_in(&target, window, Self::on_target),
            cx.subscribe_in(
                &source,
                window,
                |this, _, e: &InputEvent, window, cx| match e {
                    InputEvent::Focus => this.side = Side::Source,
                    InputEvent::PressEnter { secondary, .. } => this.leave(*secondary, window, cx),
                    _ => {}
                },
            ),
            cx.intercept_keystrokes({
                let this = this_grid;
                move |_, _, cx| {
                    this.update(cx, |this, _| this.key_at = Some(Instant::now()))
                        .ok();
                }
            }),
        ];
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let now = measure::memory_mb();
                let alive = this.update(cx, |this, cx| {
                    if this.memory != now {
                        this.memory = now;
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        let look = Look::new(true);
        look.apply(cx);
        let mut this = Self {
            segments: loaded.segments,
            files: loaded.files,
            list,
            active: 0,
            names: Names::default(),
            source,
            target,
            side: Side::Target,
            short: true,
            as_seen: false,
            look,
            key_at: None,
            typed: false,
            typing: Times::default(),
            scroll: None,
            scrolled: None,
            testing: false,
            memory: measure::memory_mb(),
            loaded_in,
            note: SharedString::default(),
            closed: HashMap::new(),
            picture: 0,
            _subscriptions: subscriptions,
        };
        this.open(0, Side::Target, None, window, cx);
        this
    }

    /// Opens a segment with the caret at a place of its source or translation (the end when none is given).
    fn open(
        &mut self,
        ix: usize,
        side: Side,
        at: Option<(usize, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.segments.get(ix) else {
            return;
        };
        let (source, target) = (s.source.clone(), s.target.clone());
        let before = std::mem::replace(&mut self.active, ix);
        self.names = Names::of(&source);
        self.fill(&source, &target, window, cx);
        self.side = side;
        let (focused, len) = match side {
            Side::Source => (&self.source, source.len()),
            Side::Target => (&self.target, target.len()),
        };
        let (at, after) = at.unwrap_or((len, true));
        focused.update(cx, |s, cx| {
            s.place_caret(at.min(len), after, cx);
            s.focus(window, cx);
        });
        self.closed
            .retain(|(row, _), _| *row != before && *row != ix);
        self.list.remeasure_items(before..before + 1);
        self.list.remeasure_items(ix..ix + 1);
        cx.notify();
    }

    fn fill(&mut self, source: &str, target: &str, window: &mut Window, cx: &mut Context<Self>) {
        for (state, text) in [(&self.source, source), (&self.target, target)] {
            let content = tags::content(text, &self.names, self.short);
            state.update(cx, |s, cx| s.set_value(content, window, cx));
        }
    }

    fn on_target(
        &mut self,
        target: &Entity<TextareaState>,
        e: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match e {
            InputEvent::Change => {
                self.typed = true;
                let text = target.read(cx).value().to_string();
                // a tag typed or pasted as text becomes a block; not while an input method is composing
                if !target.read(cx).is_composing() {
                    let content = tags::content(&text, &self.names, self.short);
                    target.update(cx, |s, cx| {
                        s.set_tokens(content, cx).ok();
                    });
                }
                if let Some(s) = self.segments.get_mut(self.active) {
                    s.target = text;
                    s.state = if s.target.is_empty() {
                        State::Empty
                    } else {
                        State::Draft
                    };
                }
                self.list.remeasure_items(self.active..self.active + 1);
                cx.notify();
            }
            InputEvent::PressEnter { secondary, shift } => {
                if *secondary || !*shift {
                    self.leave(*secondary, window, cx);
                }
            }
            InputEvent::Focus => self.side = Side::Target,
            InputEvent::Blur => {}
        }
    }

    /// Ctrl+Enter confirms, Enter keeps the draft; both go to the next segment.
    fn leave(&mut self, confirm: bool, window: &mut Window, cx: &mut Context<Self>) {
        if confirm
            && let Some(s) = self.segments.get_mut(self.active)
            && !s.target.is_empty()
        {
            s.state = State::Confirmed;
        }
        self.go(self.active + 1, window, cx);
    }

    fn go(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let ix = ix.min(self.segments.len().saturating_sub(1));
        self.open(ix, Side::Target, None, window, cx);
        // the row and the one after it, so that the next text is always in sight
        self.list
            .scroll_to_reveal_item((ix + 1).min(self.segments.len() - 1));
        self.list.scroll_to_reveal_item(ix);
    }

    fn jump(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.list.scroll_to(ListOffset {
            item_ix: ix.saturating_sub(3),
            offset_in_item: px(0.),
        });
        self.open(ix, Side::Target, None, window, cx);
    }

    fn switch_side(&mut self, _: &SwitchSide, window: &mut Window, cx: &mut Context<Self>) {
        let (side, to) = match self.side {
            Side::Source => (Side::Target, &self.target),
            Side::Target => (Side::Source, &self.source),
        };
        self.side = side;
        to.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn insert_tag(&mut self, tag: &(String, String), window: &mut Window, cx: &mut Context<Self>) {
        let name = if self.short { &tag.1 } else { &tag.0 };
        let token = InlineToken::new(tag.0.clone(), tag.0.clone()).with_label(name.clone());
        self.target.update(cx, |s, cx| {
            s.focus(window, cx);
            s.replace_with_token(token, window, cx).ok();
        });
    }

    fn next_tag(&mut self, _: &NextTag, window: &mut Window, cx: &mut Context<Self>) {
        let missing = self
            .segments
            .get(self.active)
            .and_then(|s| self.names.missing(&s.target).into_iter().next());
        if let Some(tag) = missing {
            self.insert_tag(&tag, window, cx);
        }
    }

    fn set_look(&mut self, dark: bool, cx: &mut Context<Self>) {
        self.look = Look::new(dark);
        self.look.apply(cx);
        cx.notify();
    }

    fn set_short(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.short = !self.short;
        self.closed.clear();
        self.list.remeasure();
        self.open(self.active, self.side, None, window, cx);
    }

    /// Types 200 letters through the same road as the keyboard, one every 40 ms.
    fn test_typing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.testing {
            return;
        }
        self.testing = true;
        self.typing = Times::default();
        self.note = "Typing...".into();
        self.go(self.active, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            for i in 0..200 {
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
                let key = if i % 6 == 5 {
                    "space"
                } else {
                    "abcde".get(i % 5..=i % 5).unwrap_or("a")
                };
                let Ok(key) = Keystroke::parse(key) else {
                    continue;
                };
                if cx
                    .update(|window, cx| window.dispatch_keystroke(key, cx))
                    .is_err()
                {
                    return;
                }
            }
            this.update(cx, |this, cx| {
                this.testing = false;
                this.note = "Typing test done. Ctrl+Z takes the letters back.".into();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn test_scrolling(&mut self, cx: &mut Context<Self>) {
        if self.scroll.is_none() && !self.testing {
            self.scroll = Some(Scroll::new());
            self.note = "Scrolling...".into();
            cx.notify();
        }
    }

    /// One step of the scrolling test, before each picture.
    fn scroll_on(&mut self, window: &mut Window) {
        let Some(s) = self.scroll.as_mut() else {
            return;
        };
        let now = Instant::now();
        if let Some(last) = s.last.replace(now) {
            s.between.add(now - last);
        }
        if s.started.elapsed() > Duration::from_secs(5) {
            self.scrolled = self.scroll.take();
            self.note = "Scrolling test done.".into();
        } else {
            self.list.scroll_by(px(80.));
        }
        window.request_animation_frame();
    }

    fn report(&self, window: &Window) -> String {
        let size = window.viewport_size();
        let scroll = match &self.scrolled {
            Some(s) => format!(
                "each picture worked out in {}; one every {}",
                s.work.words(),
                s.between.words()
            ),
            None => "not measured yet".into(),
        };
        format!(
            "OmegaQ grid trial {}\nSystem: {} {}\nWindow: {:.0} x {:.0} at {:.0}%\nSegments: {} (read in {:.1} s) from: {}\n\
             Memory: {} MB\nA key press until drawn: {}\nScrolling: {}\n",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            f32::from(size.width),
            f32::from(size.height),
            window.scale_factor() * 100.,
            self.segments.len(),
            self.loaded_in.as_secs_f32(),
            self.files.join("; "),
            self.memory.map_or("?".into(), |m| m.to_string()),
            self.typing.words(),
            scroll,
        )
    }

    // ------------------------------------------------------------------ drawing

    fn row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let Some(s) = self.segments.get(ix) else {
            return div().into_any_element();
        };
        let open = ix == self.active;
        let names = if open {
            self.names.clone()
        } else {
            Names::of(&s.source)
        };
        let missing = if s.state == State::Empty {
            Vec::new()
        } else {
            names.missing(&s.target)
        };
        let state = match s.state {
            State::Empty => "not started",
            State::Draft => "draft",
            State::Confirmed => "confirmed",
        };
        // what a screen reader says: the row, and for each text its name before the text itself
        let label = format!("Segment {} of {}, {state}", ix + 1, self.segments.len());
        let name = |side| {
            SharedString::from(match side {
                Side::Source => format!("Source of segment {}", ix + 1),
                Side::Target => format!("Translation of segment {}, {state}", ix + 1),
            })
        };
        let counter = s.limit.map(|limit| {
            let n = s.target.chars().count();
            let colour = if n > limit {
                look.error_text
            } else if n * 5 >= limit * 4 {
                look.warning
            } else {
                look.text3
            };
            let text = if n > limit {
                format!("{n}/{limit} (+{})", n - limit)
            } else {
                format!("{n}/{limit}")
            };
            div().text_size(px(11.)).text_color(colour).child(text)
        });
        let file = self
            .files
            .get(usize::from(s.from))
            .cloned()
            .unwrap_or_default();
        let confirmed = s.state == State::Confirmed;
        let bars = [5., 8., 11.]
            .into_iter()
            .enumerate()
            .map(move |(level, h)| {
                let reached = confirmed && level == 0;
                div()
                    .w(px(3.))
                    .h(px(h))
                    .when(reached, |d| d.bg(look.success))
                    .when(!reached, |d| d.border_1().border_color(look.text3))
            });
        let gutter = div()
            .w(px(72.))
            .flex_none()
            .flex()
            .items_start()
            .justify_between()
            .pl(px(10.))
            .pr_2()
            .pt(px(7.))
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(2.))
                    .h(px(15.))
                    .children(bars),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(if open { look.text } else { look.text3 })
                    .when(open, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .child((ix + 1).to_string()),
            );
        let cell = || {
            div()
                .flex_1()
                .min_w_0()
                .border_l_1()
                .border_color(look.border)
                .px_2()
                .py(px(5.))
        };
        let s_text = s.source.clone();
        let t_text = s.target.clone();
        let rtl = tags::right_to_left(&t_text);
        let draft = s.state == State::Draft;
        let (source, target) = if open {
            (
                self.text_box(&self.source, &s_text, false, name(Side::Source))
                    .into_any_element(),
                self.text_box(&self.target, &t_text, true, name(Side::Target))
                    .into_any_element(),
            )
        } else {
            (
                self.closed(
                    ix,
                    Side::Source,
                    s_text,
                    name(Side::Source),
                    &names,
                    window,
                    cx,
                ),
                self.closed(
                    ix,
                    Side::Target,
                    t_text,
                    name(Side::Target),
                    &names,
                    window,
                    cx,
                ),
            )
        };
        let short = self.short;
        let foot = (!missing.is_empty() || counter.is_some()).then(|| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1()
                .pt_1()
                .when(!missing.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(11.))
                            .text_color(look.text2)
                            .child("Missing in target:"),
                    )
                })
                .children(missing.into_iter().enumerate().map(|(n, tag)| {
                    let name = if short {
                        tags::facing(&tag.1, rtl)
                    } else {
                        tag.0.clone().into()
                    };
                    div()
                        .id(("missing", ix * 1000 + n))
                        .role(Role::Button)
                        .aria_label(format!("Insert missing tag {}", tag.0))
                        .px_1()
                        .rounded(px(2.))
                        .border_1()
                        .border_color(look.error)
                        .bg(look.error_fill)
                        .text_color(look.error_text)
                        .text_size(px(11.))
                        .cursor_pointer()
                        .child(name)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if this.active != ix {
                                this.open(ix, Side::Target, None, window, cx);
                            }
                            this.insert_tag(&tag, window, cx);
                        }))
                }))
                .child(div().flex_1())
                .children(counter)
        });
        div()
            .id(("row", ix))
            .role(Role::Row)
            .aria_label(label)
            .relative()
            .flex()
            .w_full()
            .min_h(px(30.))
            .border_b_1()
            .border_color(look.border)
            .bg(if open { look.selected } else { look.editor })
            .when(!open, |d| d.hover(|d| d.bg(look.raised)))
            .text_size(px(14.))
            .line_height(px(20.))
            .when(open, |d| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(px(3.))
                        .bg(look.accent),
                )
            })
            .when(draft, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(px(4.))
                        .top(px(2.))
                        .bottom(px(2.))
                        .w(px(3.))
                        .bg(look.warning),
                )
            })
            .child(gutter)
            .child(cell().relative().text_color(look.text2).child(source).when(
                open && self.side == Side::Source,
                |d| {
                    d.child(
                        div()
                            .absolute()
                            .inset_0()
                            .border_1()
                            .border_color(look.accent),
                    )
                },
            ))
            .child(
                cell()
                    .text_color(look.text)
                    .relative()
                    .child(target)
                    .children(foot)
                    // laid over the cell: a frame of its own would move the text
                    .when(open && self.side == Side::Target, |d| {
                        d.child(
                            div()
                                .absolute()
                                .inset_0()
                                .border_1()
                                .border_color(look.accent),
                        )
                    }),
            )
            .child(
                div()
                    .w(px(130.))
                    .flex_none()
                    .border_l_1()
                    .border_color(look.border)
                    .px_2()
                    .pt(px(6.))
                    .text_size(px(11.))
                    .text_color(look.text3)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(file),
            )
            .into_any_element()
    }

    /// A source or translation of a row that is not open: a press opens it with the caret where it was pressed.
    /// It is a text box as in the open row, so nothing moves when the row opens.
    fn closed(
        &mut self,
        ix: usize,
        side: Side,
        text: String,
        name: SharedString,
        names: &Names,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let picture = self.picture;
        let short = self.short;
        let (used, state) = self.closed.entry((ix, side)).or_insert_with(|| {
            let content = tags::content(&text, names, short);
            let state = cx.new(|cx| {
                let mut s = TextareaState::new(window, cx).auto_grow(1, 200);
                s.set_value(content, window, cx);
                s
            });
            (picture, state)
        });
        *used = picture;
        let state = state.clone();
        div()
            .id((if side == Side::Source { "s" } else { "t" }, ix))
            .relative()
            .w_full()
            .child(self.text_box(&state, &text, false, name))
            .child(
                div()
                    .id("press")
                    .absolute()
                    .inset_0()
                    // the wheel goes on to the list
                    .block_mouse_except_scroll()
                    .cursor_text()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                            let at = state.read(cx).index_for_mouse_position(e.position);
                            window.prevent_default();
                            cx.stop_propagation();
                            this.open(ix, side, Some(at), window, cx);
                        }),
                    ),
            )
            .into_any_element()
    }

    /// A text box without a frame or space around its text.
    fn text_box(
        &self,
        state: &Entity<TextareaState>,
        text: &str,
        writable: bool,
        name: SharedString,
    ) -> Div {
        let look = self.look;
        let area = Textarea::new(state)
            .appearance(false)
            .bordered(false)
            .token(
                move |t: &gpui_kit::component::input::InlineTokenContext,
                      _: &mut Window,
                      _: &mut App| {
                    chip(
                        tags::facing(t.token().label(), t.is_rtl()),
                        t.is_selected(),
                        look,
                    )
                },
            );
        let area = area.readonly(!writable).aria_label(name);
        let area = if tags::right_to_left(text) {
            area.text_right()
        } else {
            area.text_left()
        };
        // the toolkit's own space around the text, taken back
        div()
            .w_full()
            .child(div().mx(px(-SPACE_X)).my(px(-SPACE_Y)).child(area))
    }

    fn toolbar(&self, cx: &Context<Self>) -> impl IntoElement {
        let look = self.look;
        let last = self.segments.len().saturating_sub(1);
        let go = |id: &'static str, label: &'static str, ix: usize| {
            Button::new(id)
                .ghost()
                .small()
                .label(label)
                .on_click(cx.listener(move |this, _, window, cx| this.jump(ix, window, cx)))
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .bg(look.panel)
            .border_b_1()
            .border_color(look.border)
            .text_size(px(12.))
            .child(div().text_color(look.text2).pr_1().child("Go to"))
            .child(go("first", "1", 0))
            .child(go("middle", "25,000", 24_999.min(last)))
            .child(go("last", "50,000", last))
            .child(div().w(px(12.)))
            .child(
                Button::new("typing")
                    .ghost()
                    .small()
                    .label("Test typing")
                    .on_click(cx.listener(|this, _, window, cx| this.test_typing(window, cx))),
            )
            .child(
                Button::new("scrolling")
                    .ghost()
                    .small()
                    .label("Test scrolling")
                    .on_click(cx.listener(|this, _, _, cx| this.test_scrolling(cx))),
            )
            .child(
                Button::new("report")
                    .small()
                    .primary()
                    .label("Copy report")
                    .on_click(cx.listener(|this, _, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(this.report(window)));
                        this.note = "Report copied: paste it into the chat.".into();
                        cx.notify();
                    })),
            )
            .child(div().flex_1())
            .child(
                Button::new("short")
                    .ghost()
                    .small()
                    .label(if self.short {
                        "Show whole tags"
                    } else {
                        "Show short tags"
                    })
                    .on_click(cx.listener(|this, _, window, cx| this.set_short(window, cx))),
            )
            .child(
                Button::new("arrows")
                    .ghost()
                    .small()
                    .label(if self.as_seen { "Arrow keys: as seen" } else { "Arrow keys: as read" })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.as_seen = !this.as_seen;
                        let as_seen = this.as_seen;
                        for state in [&this.source, &this.target] {
                            state.update(cx, |s, _| s.set_visual_arrows(as_seen));
                        }
                        this.note = if as_seen {
                            "Hebrew and Arabic: the cursor always goes where the arrow points.".into()
                        } else {
                            "Hebrew and Arabic: the cursor goes in the order of reading, as in Windows and Chrome.".into()
                        };
                        cx.notify();
                    })),
            )
            .child(
                Button::new("look")
                    .ghost()
                    .small()
                    .label(if look.dark { "Light" } else { "Dark" })
                    .on_click(cx.listener(|this, _, _, cx| this.set_look(!this.look.dark, cx))),
            )
    }

    fn status(&self) -> impl IntoElement {
        let look = self.look;
        let memory = self.memory.map_or("?".into(), |m| m.to_string());
        div()
            .flex()
            .flex_none()
            .gap_4()
            .px_2()
            .py_1()
            .bg(look.panel)
            .border_t_1()
            .border_color(look.border)
            .text_size(px(11.))
            .text_color(look.text2)
            .child(format!(
                "Segment {} of {}",
                self.active + 1,
                self.segments.len()
            ))
            .child(format!("Memory {memory} MB"))
            .child(format!("Key press until drawn: {}", self.typing.words()))
            .children(
                self.scrolled
                    .as_ref()
                    .map(|s| format!("Scrolling: one picture every {}", s.between.words())),
            )
            .child(div().flex_1())
            .child(self.note.clone())
    }
}

/// A tag as a block.
fn chip(label: SharedString, selected: bool, look: Look) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .h(px(18.))
        .px(px(4.))
        .mx(px(1.))
        .rounded(px(2.))
        .bg(look.tag)
        .text_color(white())
        .when(selected, |d| d.border_1().border_color(look.accent))
        .child(label)
}

impl Render for Grid {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let began = Instant::now();
        self.scroll_on(window);
        self.picture += 1;
        // boxes of rows out of sight for some pictures go
        let keep = self.picture.saturating_sub(30);
        self.closed.retain(|_, (used, _)| *used >= keep);
        let look = self.look;
        let head = |t: &'static str| {
            div()
                .flex_1()
                .min_w_0()
                .px_2()
                .border_l_1()
                .border_color(look.border)
                .child(t)
        };
        let this = cx.entity().downgrade();
        div()
            .key_context("Grid")
            .on_action(cx.listener(Self::switch_side))
            .on_action(cx.listener(Self::next_tag))
            .on_action(cx.listener(|this, _: &Previous, window, cx| {
                this.go(this.active.saturating_sub(1), window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &Next, window, cx| this.go(this.active + 1, window, cx)),
            )
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(look.editor)
            .text_color(look.text)
            .child(self.toolbar(cx))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .py_1()
                    .bg(look.panel)
                    .border_b_1()
                    .border_color(look.border)
                    .text_size(px(12.))
                    .text_color(look.text2)
                    .child(div().w(px(72.)).flex_none())
                    .child(head("Source"))
                    .child(head("Translation"))
                    .child(
                        div()
                            .w(px(130.))
                            .flex_none()
                            .px_2()
                            .border_l_1()
                            .border_color(look.border)
                            .child("From"),
                    ),
            )
            .child(
                div()
                    .id("grid")
                    .role(Role::Table)
                    .aria_label("Translation grid")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list(self.list.clone(), cx.processor(Self::row)).size_full())
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .right_0()
                            .bottom_0()
                            .w(px(14.))
                            .child(gpui_kit::component::scroll::Scrollbar::vertical(&self.list)),
                    ),
            )
            .child(self.status())
            // painted last: here the picture is complete
            .child(
                canvas(
                    |_, _, _| {},
                    move |_, _, _, cx| {
                        this.update(cx, |this, _| {
                            if let Some(s) = this.scroll.as_mut() {
                                s.work.add(began.elapsed());
                            }
                            if this.typed
                                && let Some(at) = this.key_at.take()
                            {
                                this.typing.add(at.elapsed());
                            }
                            this.typed = false;
                        })
                        .ok();
                    },
                )
                .absolute()
                .size_0(),
            )
    }
}

fn main() {
    gpui_kit::application().run(|cx| {
        gpui_kit::init(cx);
        let inside = Some("Grid > Input");
        cx.bind_keys([
            KeyBinding::new("tab", SwitchSide, inside),
            KeyBinding::new("shift-tab", SwitchSide, inside),
            KeyBinding::new("f9", NextTag, inside),
            KeyBinding::new("ctrl-p", Previous, inside),
            KeyBinding::new("alt-up", Previous, inside),
            KeyBinding::new("alt-down", Next, inside),
        ]);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1280.), px(800.)), cx)),
            titlebar: Some(TitlebarOptions {
                title: Some("OmegaQ grid trial: nothing is saved".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Grid::new(window, cx)))
            .detach_and_log_err(cx);
        cx.activate(true);
    });
}

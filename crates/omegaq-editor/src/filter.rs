// SPDX-License-Identifier: GPL-3.0-or-later
//! The bar above the segments that says which of them are shown, and in which order.

use std::collections::HashSet;

use gpui_kit::{
    component::{
        Icon, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    filter::{Filter, Known, Order, Scope, State},
    project::SegmentId,
};

use crate::{
    editor::{Editor, Page, Side},
    texts::{t, tw},
};

pub struct FilterBar {
    pub source: Entity<InputState>,
    pub target: Entity<InputState>,
    filter: Filter,
    /// It asks for the rates of all segments, and they are not all there yet.
    pub waits: bool,
    /// The segment that was open when nothing was left to show.
    last: Option<SegmentId>,
    _subscriptions: [Subscription; 2],
}

impl FilterBar {
    pub fn new(window: &mut Window, cx: &mut Context<Editor>) -> Self {
        let mut input = |key: &str| cx.new(|cx| InputState::new(window, cx).placeholder(t(key)));
        let (source, target) = (input("filter.source"), input("filter.target"));
        let subscriptions = [&source, &target].map(|state| {
            cx.subscribe_in(state, window, |this, state, e: &InputEvent, window, cx| {
                match e {
                    InputEvent::Change => {
                        this.filter.filter.source = this.filter.source.read(cx).value().into();
                        this.filter.filter.target = this.filter.target.read(cx).value().into();
                        this.apply_filter(window, cx);
                        // the segments took the keyboard
                        state.update(cx, |s, cx| s.focus(window, cx));
                    }
                    InputEvent::PressEnter { .. } => this.back_to_target(window, cx),
                    _ => {}
                }
            })
        });
        Self {
            source,
            target,
            filter: Filter::default(),
            waits: false,
            last: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn now(&self) -> Filter {
        self.filter.clone()
    }

    pub fn is_empty(&self) -> bool {
        self.filter.is_empty()
    }
}

impl Editor {
    /// Shows the segments that the bar asks for. Those that are changed later stay until it is asked again.
    pub fn apply_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.arrange_rows(false, window, cx);
    }

    /// With `top` it goes to the first of them, or else it stays in the open segment if that is still shown.
    fn arrange_rows(&mut self, top: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.save_typed(cx);
        let filter = self.filter.filter.clone();
        if filter.needs_rates() && !self.settings.match_column {
            self.settings.match_column = true;
            self.save_settings(cx);
        }
        let Some(o) = &self.open else {
            return;
        };
        let found: HashSet<SegmentId> = o
            .work
            .segments()
            .iter()
            .filter(|s| self.mark_of(s.id, s.target()).is_some())
            .map(|s| s.id)
            .collect();
        let Some(o) = &mut self.open else {
            return;
        };
        let active = o.work.get(o.active).map(|s| s.id).or(self.filter.last);
        self.filter.last = active;
        let role = o.work.role;
        let queries = o.queries.states(o.work.language());
        let highlighted = o.work.highlighted();
        let two = o.work.with_two().clone();
        let lqa_open = o.work.lqa_open().clone();
        let done = o.work.remarked().and_then(|[commented, lqa]| {
            let known = Known {
                role,
                rates: &o.matches.rates,
                commented: &commented,
                lqa: &lqa,
                lqa_open: &lqa_open,
                highlighted: &highlighted,
                found: &found,
                queries: &queries,
                pictured: o.screens.pictured(),
                two: &two,
                measurer: o.measurer.as_deref(),
            };
            o.work.filter(&filter, &known)
        });
        if let Err(e) = done {
            // an expression that is not finished yet
            return self.say_bad(e.to_string(), cx);
        }
        self.note = None;
        let row = active
            .filter(|_| !top)
            .and_then(|id| o.work.row_of(id))
            .unwrap_or_default();
        o.matches.other_rows();
        self.filter.waits = filter.needs_rates();
        self.rows_changed(Some(row), window, cx);
        if let Some(o) = &self.open {
            o.list.scroll_to(ListOffset {
                item_ix: row.saturating_sub(3),
                offset_in_item: px(0.),
            });
        }
        self.rate_rows(cx);
    }

    /// Puts them in order again once all rates are there.
    pub fn renew_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.filter.waits || self.page != Page::Grid {
            return;
        }
        let there = self.is_connected();
        let ready = self.open.as_ref().is_some_and(|o| {
            let known =
                |s: &omegaq_core::project::Segment| s.header || o.matches.is_rated(s.id, there);
            o.typed.is_none() && o.work.rows().all(known)
        });
        if ready {
            let top = self.open.as_ref().is_some_and(|o| o.active == 0);
            self.arrange_rows(top, window, cx);
            self.filter.waits = false;
        }
    }

    pub fn clear_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (case, regex) = (self.filter.filter.match_case, self.filter.filter.regex);
        self.filter.filter = Filter {
            match_case: case,
            regex,
            ..Filter::default()
        };
        for state in [&self.filter.source, &self.filter.target] {
            // this does not tell of a change
            state.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.apply_filter(window, cx);
    }

    /// Shows the bar and goes to it; from it, back to the segments.
    pub fn go_to_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let inside = [&self.filter.source, &self.filter.target]
            .iter()
            .any(|s| s.read(cx).focus_handle(cx).is_focused(window));
        if inside {
            return self.back_to_target(window, cx);
        }
        if !self.settings.filter {
            self.settings.filter = true;
            self.save_settings(cx);
        }
        let side = self.open.as_ref().map_or(Side::Source, |o| o.side);
        let state = match side {
            Side::Source => &self.filter.source,
            Side::Target => &self.filter.target,
        };
        state.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn set_filter(
        &mut self,
        set: impl FnOnce(&mut Filter),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.filter.filter.order;
        set(&mut self.filter.filter);
        let order = self.filter.filter.order;
        // a new order is looked at from its beginning
        let top = order != before && order != Order::Document;
        self.arrange_rows(top, window, cx);
    }

    pub fn filter_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = self.look;
        let o = self.open.as_ref().filter(|_| self.settings.filter)?;
        let this = cx.entity().downgrade();
        let filter = &self.filter.filter;
        let (rows, all) = (o.work.len(), o.work.total());
        let field = |state: &Entity<InputState>, key: &str| {
            div()
                .flex_1()
                .min_w(px(120.))
                .child(Input::new(state).small().cleanable(true).aria_label(t(key)))
        };
        let scope = Self::one_of(
            "filter-scope",
            t("filter.scope"),
            filter.scope,
            Scope::ALL
                .iter()
                .map(|s| (*s, t(&format!("filter.scope.{}", s.name())))),
            |f, s| f.scope = s,
            cx,
        );
        let order = Self::one_of(
            "filter-order",
            t("filter.order"),
            filter.order,
            Order::ALL
                .iter()
                .map(|s| (*s, t(&format!("filter.order.{}", s.name())))),
            |f, o| f.order = o,
            cx,
        );
        let toggle = |id: &'static str, label: &'static str, on: bool, set: fn(&mut Filter)| {
            Button::new(id)
                .small()
                .ghost()
                .label(label)
                .selected(on)
                .accessibility_label(t(&format!("filter.{id}")))
                .tooltip(t(&format!("filter.{id}")))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_filter(set, window, cx);
                }))
        };
        let states = match filter.states.as_slice() {
            [] => t("filter.states"),
            [one] => t(&format!("filter.state.{}", one.name())),
            several => tw("filter.states.several", &[&several.len()]),
        };
        let chosen = filter.states.clone();
        let states = Button::new("filter-states")
            .small()
            .label(states.clone())
            .accessibility_label(format!("{}: {states}", t("filter.states.name")))
            .tooltip(t("filter.states.name"))
            .dropdown_caret(true)
            .dropdown_menu({
                let this = this.clone();
                move |mut menu: PopupMenu, _, _| {
                    let item = |label: String, on: bool, state: Option<State>| {
                        let this = this.clone();
                        PopupMenuItem::new(label)
                            .checked(on)
                            .on_click(move |_, window, cx| {
                                let set = move |f: &mut Filter| match state {
                                    None => f.states.clear(),
                                    Some(s) if f.states.contains(&s) => {
                                        f.states.retain(|x| *x != s);
                                    }
                                    Some(s) => f.states.push(s),
                                };
                                this.update(cx, |this, cx| this.set_filter(set, window, cx))
                                    .ok();
                            })
                    };
                    menu = menu.item(item(t("filter.states"), chosen.is_empty(), None));
                    menu = menu.separator();
                    for &s in State::ALL {
                        let label = t(&format!("filter.state.{}", s.name()));
                        menu = menu.item(item(label, chosen.contains(&s), Some(s)));
                    }
                    menu.scrollable(true).max_h(px(460.))
                }
            });
        let on = !filter.is_empty();
        Some(
            div()
                .id("filter")
                .key_context("Filter")
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .px_2()
                .py(px(3.))
                .bg(if on { look.selected } else { look.panel })
                .border_b_1()
                .border_color(look.border)
                .child(
                    Icon::empty()
                        .path("icons/funnel.svg")
                        .size(px(14.))
                        .text_color(if on { look.accent } else { look.text3 }),
                )
                .child(field(&self.filter.source, "filter.source"))
                .child(field(&self.filter.target, "filter.target"))
                .child(toggle("case", "Aa", filter.match_case, |f| {
                    f.match_case = !f.match_case;
                }))
                .child(toggle("regex", ".*", filter.regex, |f| f.regex = !f.regex))
                .child(scope)
                .child(states)
                .child(order)
                .when(on, |d| {
                    d.child(
                        div()
                            .px_1()
                            .text_color(look.text2)
                            .child(tw("filter.count", &[&rows, &all])),
                    )
                    .child(
                        Button::new("filter-view")
                            .small()
                            .ghost()
                            .icon(Icon::empty().path("icons/layers-plus.svg"))
                            .accessibility_label(t("filter.view"))
                            .tooltip(t("filter.view"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.begin_view(Vec::new(), window, cx);
                            })),
                    )
                    .child(
                        Button::new("filter-clear")
                            .small()
                            .label(t("filter.clear"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.clear_filter(window, cx);
                            })),
                    )
                })
                .into_any_element(),
        )
    }

    fn one_of<T: Copy + PartialEq + 'static>(
        id: &'static str,
        tip: String,
        now: T,
        all: impl Iterator<Item = (T, String)>,
        set: fn(&mut Filter, T),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let all: Vec<(T, String)> = all.collect();
        let label = all.iter().find(|(v, _)| *v == now).map(|(_, l)| l.clone());
        let label = label.unwrap_or_default();
        let this = cx.entity().downgrade();
        Button::new(id)
            .small()
            .label(label.clone())
            .accessibility_label(format!("{tip}: {label}"))
            .tooltip(tip)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu: PopupMenu, _, _| {
                for (value, label) in all.clone() {
                    let this = this.clone();
                    menu = menu.item(PopupMenuItem::new(label).checked(value == now).on_click(
                        move |_, window, cx| {
                            let set = move |f: &mut Filter| set(f, value);
                            this.update(cx, |this, cx| this.set_filter(set, window, cx))
                                .ok();
                        },
                    ));
                }
                menu.scrollable(true).max_h(px(460.))
            })
            .into_any_element()
    }
}

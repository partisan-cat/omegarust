// SPDX-License-Identifier: GPL-3.0-or-later
//! The panes about the open segment, beside the grid and under it: drawn, moved, closed, made larger, and kept as
//! layouts with a name.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    component::{
        Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
        scroll::ScrollableElement as _,
        switch::Switch,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    commands::Command,
    editor::{Editor, Page},
    layout::{Dock, Group, Layout, Pane, SIZES},
    texts::{t, tw},
};

/// A line that is being dragged.
#[derive(Clone, Copy, Debug)]
enum Line {
    /// Between a dock and the grid.
    Edge(Dock),
    /// After this group of a dock.
    After(Dock, usize),
}

/// What the panes need between two pictures.
pub struct Panes {
    dragging: Option<(Line, Point<Pixels>)>,
    /// The sizes of the two docks when they were last drawn.
    sizes: Rc<Cell<[Size<Pixels>; 2]>>,
    /// The name for a layout that is to be kept.
    name: Option<(Entity<InputState>, Subscription)>,
}

impl Default for Panes {
    fn default() -> Self {
        Self {
            dragging: None,
            sizes: Rc::new(Cell::new([Size::default(); 2])),
            name: None,
        }
    }
}

impl Editor {
    /// Changes where the panes are, and keeps that.
    fn arrange(&mut self, change: impl FnOnce(&mut Layout), cx: &mut Context<Self>) {
        change(&mut self.settings.layout);
        self.save_settings(cx);
        self.read_languages();
        if let Some(o) = &self.open {
            o.list.remeasure();
        }
        cx.notify();
    }

    /// Opens or closes the pane with the segment in the other languages.
    pub fn other_languages(&mut self, cx: &mut Context<Self>) {
        let open = self.settings.layout.place(Pane::Languages).is_none();
        if open {
            self.settings.side = true;
        }
        self.arrange(
            |l| {
                if open {
                    l.open(Pane::Languages);
                } else {
                    l.close(Pane::Languages);
                }
            },
            cx,
        );
    }

    /// How wide the dock beside the grid is.
    pub fn side_width(&self) -> f32 {
        let l = &self.settings.layout;
        if self.settings.side && !l.side.is_empty() {
            l.width
        } else {
            0.
        }
    }

    /// Whether a pane can be seen now, and its texts are worth the work.
    pub fn dock(&self, dock: Dock, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = self.look;
        let layout = &self.settings.layout;
        let groups = layout.groups(dock);
        if !self.settings.side || groups.is_empty() {
            return None;
        }
        let side = dock == Dock::Side;
        let mut parts: Vec<AnyElement> = Vec::new();
        for (i, group) in groups.iter().enumerate() {
            if i > 0 {
                parts.push(self.handle(Line::After(dock, i - 1), cx));
            }
            parts.push(self.group_of_panes(dock, i, group, cx));
        }
        let sizes = Rc::clone(&self.panes.sizes);
        let size = canvas(
            move |bounds, _, _| {
                let mut all = sizes.get();
                all[usize::from(!side)] = bounds.size;
                sizes.set(all);
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_full();
        let inside = div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .when(side, Styled::flex_col)
            .child(size)
            .children(parts);
        Some(
            div()
                .flex_none()
                .flex()
                .bg(look.panel)
                .when(side, |d| d.w(px(layout.width)).h_full())
                .when(!side, |d| d.flex_col().h(px(layout.height)).w_full())
                .child(self.handle(Line::Edge(dock), cx))
                .child(inside)
                .into_any_element(),
        )
    }

    /// A line that can be dragged.
    fn handle(&self, line: Line, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let upright = matches!(line, Line::Edge(Dock::Side) | Line::After(Dock::Bottom, _));
        let id = match line {
            Line::Edge(dock) => ("edge", dock as usize),
            Line::After(dock, i) => ("line", i * 2 + dock as usize),
        };
        div()
            .id(id)
            .flex_none()
            .flex()
            .when(upright, |d| d.w(px(5.)).h_full().cursor_col_resize())
            .when(!upright, |d| {
                d.h(px(5.)).w_full().flex_col().cursor_row_resize()
            })
            .hover(|d| d.bg(look.selected))
            .child(
                div()
                    .when(upright, |d| d.w(px(1.)).h_full())
                    .when(!upright, |d| d.h(px(1.)).w_full())
                    .bg(look.border),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    window.prevent_default();
                    this.panes.dragging = Some((line, e.position));
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    /// Over the whole window while a line is dragged, so that nothing else gets the mouse.
    pub fn drag_cover(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (line, _) = self.panes.dragging?;
        let upright = matches!(line, Line::Edge(Dock::Side) | Line::After(Dock::Bottom, _));
        Some(
            div()
                .id("drag-cover")
                .occlude()
                .absolute()
                .size_full()
                .when(upright, Styled::cursor_col_resize)
                .when(!upright, Styled::cursor_row_resize)
                .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, window, cx| {
                    this.drag(e, window, cx);
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.panes.dragging = None;
                        this.save_settings(cx);
                        cx.notify();
                    }),
                )
                .into_any_element(),
        )
    }

    fn drag(&mut self, e: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some((line, from)) = &mut self.panes.dragging else {
            return;
        };
        let line = *line;
        if e.pressed_button != Some(MouseButton::Left) {
            // it was let go outside the window
            self.panes.dragging = None;
            self.save_settings(cx);
            return cx.notify();
        }
        let by = e.position - *from;
        let whole = window.viewport_size();
        let layout = &mut self.settings.layout;
        let resized = |now: f32, by: Pixels, whole: Pixels| {
            // the grid keeps a third
            let most = (f32::from(whole) * 0.66).min(*SIZES.end());
            (now - f32::from(by)).clamp(*SIZES.start(), most.max(*SIZES.start()))
        };
        match line {
            Line::Edge(Dock::Side) => {
                let new = resized(layout.width, by.x, whole.width);
                from.x -= px(new - layout.width);
                layout.width = new;
            }
            Line::Edge(Dock::Bottom) => {
                let new = resized(layout.height, by.y, whole.height);
                from.y -= px(new - layout.height);
                layout.height = new;
            }
            Line::After(dock, group) => {
                let size = self.panes.sizes.get()[dock as usize];
                let (by, all) = match dock {
                    Dock::Side => (by.y, size.height),
                    Dock::Bottom => (by.x, size.width),
                };
                if all > px(0.) {
                    layout.divide(dock, group, by / all);
                }
                *from = e.position;
            }
        }
        if matches!(line, Line::Edge(Dock::Side))
            && let Some(o) = &self.open
        {
            // the texts are cut into other lines
            o.list.remeasure();
        }
        cx.notify();
    }

    fn group_of_panes(
        &self,
        dock: Dock,
        at: usize,
        group: &Group,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = self.look;
        let mut parts: Vec<AnyElement> = Vec::new();
        for &pane in group.seen() {
            let body = self.pane_body(pane, cx);
            // these are there only when there is something in them
            let quiet = matches!(pane, Pane::Changes | Pane::Quality) && body.is_none();
            if quiet && !group.tabs && group.panes.len() > 1 {
                continue;
            }
            if !group.tabs {
                parts.push(
                    div()
                        .pt_2()
                        .pb_1()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(look.text2)
                                .child(t(pane.title())),
                        )
                        .child(self.pane_menu(pane, group.tabs))
                        .into_any_element(),
                );
            }
            match body {
                Some(body) => parts.extend(body),
                None => parts.push(
                    div()
                        .text_color(look.text3)
                        .child(t("pane.nothing"))
                        .into_any_element(),
                ),
            }
        }
        let tabs = group.tabs.then(|| {
            let tabs = group.panes.iter().enumerate().map(|(i, pane)| {
                let on = i == group.at;
                div()
                    .id(("pane-tab", i))
                    .role(gpui_kit::Role::Tab)
                    .aria_label(t(pane.title()))
                    .aria_selected(on)
                    .px_2()
                    .py(px(3.))
                    .border_b_2()
                    .border_color(if on { look.accent } else { look.panel })
                    .text_color(if on { look.text } else { look.text2 })
                    .hover(|d| d.text_color(look.text))
                    .cursor_pointer()
                    .child(t(pane.title()))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            window.prevent_default();
                            this.arrange(
                                |l| {
                                    if let Some(g) = l.groups_mut(dock).get_mut(at) {
                                        g.at = i;
                                    }
                                },
                                cx,
                            );
                        }),
                    )
            });
            let tabs: Vec<_> = tabs.collect();
            div()
                .flex_none()
                .flex()
                .items_center()
                .pr_2()
                .border_b_1()
                .border_color(look.border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .overflow_hidden()
                        .children(tabs),
                )
                .children(group.panes.get(group.at).map(|p| self.pane_menu(*p, true)))
        });
        let mut whole = div()
            .id(("pane-group", at * 2 + dock as usize))
            .relative()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .children(tabs)
            .child(
                div()
                    .id("pane-texts")
                    .flex_1()
                    .min_h_0()
                    .px_3()
                    .pb_3()
                    .when(group.tabs, Styled::pt_2)
                    .children(parts)
                    .overflow_y_scrollbar(),
            );
        whole.style().flex_grow = Some(group.share);
        whole.style().flex_shrink = Some(1.);
        whole.style().flex_basis = Some(px(0.).into());
        whole.into_any_element()
    }

    /// What can be done with a pane: moving it, tabs, closing it.
    fn pane_menu(&self, pane: Pane, tabs: bool) -> impl IntoElement + use<> {
        let this = self.me.clone();
        let layout = self.settings.layout.clone();
        Button::new(("pane-menu", pane as usize))
            .ghost()
            .xsmall()
            .icon(Icon::empty().path("icons/ellipsis.svg"))
            .accessibility_label(tw("pane.menu", &[&t(pane.title())]))
            .tooltip(tw("pane.menu", &[&t(pane.title())]))
            .dropdown_menu(move |mut menu: PopupMenu, _, _| {
                let item = |key: &str, change: fn(&mut Layout, Pane)| {
                    let this = this.clone();
                    PopupMenuItem::new(t(key)).on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| this.arrange(|l| change(l, pane), cx))
                            .ok();
                    })
                };
                let Some((dock, g, _)) = layout.place(pane) else {
                    return menu;
                };
                let groups = layout.groups(dock);
                let several = groups[g].panes.len() > 1;
                let side = dock == Dock::Side;
                if layout.can_shift(pane, false) {
                    let key = if side && !tabs {
                        "pane.up"
                    } else {
                        "pane.left"
                    };
                    menu = menu.item(item(key, |l, p| l.shift(p, false)));
                }
                if layout.can_shift(pane, true) {
                    let key = if side && !tabs {
                        "pane.down"
                    } else {
                        "pane.right"
                    };
                    menu = menu.item(item(key, |l, p| l.shift(p, true)));
                }
                menu = if side {
                    menu.item(item("pane.to_bottom", |l, p| l.send(p, Dock::Bottom)))
                } else {
                    menu.item(item("pane.to_side", |l, p| l.send(p, Dock::Side)))
                };
                if several {
                    menu = menu.item(item("pane.apart", Layout::part));
                    let key = if tabs { "pane.list" } else { "pane.tabs" };
                    menu = menu.item(item(key, |l, p| {
                        if let Some((dock, g, i)) = l.place(p) {
                            let group = &mut l.groups_mut(dock)[g];
                            group.tabs = !group.tabs;
                            group.at = i;
                        }
                    }));
                } else if groups.len() > 1 {
                    menu = menu.item(item("pane.together", Layout::part));
                }
                menu.separator()
                    .item(item("pane.close", Layout::close))
                    .separator()
                    .menu(
                        Command::Panes.label(),
                        Box::new(crate::commands::Do(Command::Panes)),
                    )
            })
    }

    // ------------------------------------------------------------------ the page

    fn name_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = cx.new(|cx| InputState::new(window, cx).placeholder(t("layout.name")));
        let subscription = cx.subscribe(&state, |this, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                this.keep_layout(cx);
            }
        });
        self.panes.name = Some((state, subscription));
        cx.notify();
    }

    pub fn begin_panes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.enter_page(Page::Panes, window, cx);
        self.name_layout(window, cx);
    }

    /// Keeps the layout as it is now; one with that name gets it instead of its own.
    fn keep_layout(&mut self, cx: &mut Context<Self>) {
        let name = self.panes.name.as_ref();
        let name = name.map(|(s, _)| s.read(cx).value().trim().to_owned());
        let Some(name) = name.filter(|n| !n.is_empty()) else {
            return self.say_bad(t("layout.name.empty"), cx);
        };
        let now = self.settings.layout.clone();
        self.settings.layouts.insert(name.clone(), now);
        self.save_settings(cx);
        self.say(tw("layout.kept", &[&name]), cx);
        cx.notify();
    }

    pub fn panes_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let this = cx.entity().downgrade();
        let line = || {
            div()
                .flex()
                .items_center()
                .gap_2()
                .py(px(5.))
                .border_b_1()
                .border_color(look.border)
        };
        let mut parts = vec![self.heading(t("pane.all")).into_any_element()];
        for pane in Pane::ALL {
            let place = self.settings.layout.place(pane);
            let this = this.clone();
            let name = t(pane.title());
            let go = |id: &'static str, dock: Dock| {
                let here = place.is_some_and(|(d, ..)| d == dock);
                Button::new((id, pane as usize))
                    .small()
                    .label(t(&format!("pane.{id}")))
                    .disabled(here)
                    .accessibility_label(format!("{name}: {}", t(&format!("pane.{id}"))))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.arrange(|l| l.send(pane, dock), cx);
                    }))
            };
            parts.push(
                line()
                    .child(
                        div().flex_1().child(
                            Switch::new(("pane", pane as usize))
                                .checked(place.is_some())
                                .label(name.clone())
                                .on_change(move |on, _, cx| {
                                    let on = *on;
                                    this.update(cx, |this, cx| {
                                        this.arrange(
                                            |l| {
                                                if on {
                                                    l.open(pane);
                                                } else {
                                                    l.close(pane);
                                                }
                                            },
                                            cx,
                                        );
                                    })
                                    .ok();
                                }),
                        ),
                    )
                    .child(go("side", Dock::Side))
                    .child(go("bottom", Dock::Bottom))
                    .into_any_element(),
            );
        }
        parts.push(self.heading(t("layout.all")).into_any_element());
        let use_it = |id: ElementId, layout: Layout| {
            let on = layout == self.settings.layout;
            Button::new(id)
                .small()
                .label(t("layout.use"))
                .disabled(on)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let new = layout.clone();
                    this.settings.side = true;
                    this.arrange(|l| *l = new, cx);
                }))
        };
        for (i, (name, layout)) in Layout::ready().into_iter().enumerate() {
            parts.push(
                line()
                    .child(div().flex_1().child(t(name)))
                    .child(use_it(("ready", i).into(), layout))
                    .into_any_element(),
            );
        }
        for (i, (name, layout)) in self.settings.layouts.iter().enumerate() {
            let key = name.clone();
            parts.push(
                line()
                    .child(div().flex_1().min_w_0().child(name.clone()))
                    .child(use_it(("own", i).into(), layout.clone()))
                    .child(
                        Button::new(("layout-delete", i))
                            .small()
                            .label(t("layout.delete"))
                            .accessibility_label(tw("layout.delete.one", &[name]))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.settings.layouts.remove(&key);
                                this.save_settings(cx);
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            );
        }
        if let Some((state, _)) = &self.panes.name {
            parts.push(
                div()
                    .pt_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(300.))
                            .child(Input::new(state).small().aria_label(t("layout.name"))),
                    )
                    .child(
                        Button::new("layout-keep")
                            .small()
                            .primary()
                            .label(t("layout.keep"))
                            .on_click(cx.listener(|this, _, _, cx| this.keep_layout(cx))),
                    )
                    .into_any_element(),
            );
        }
        self.framed_page(Command::Panes.label(), t("pane.help"), parts, cx)
            .into_any_element()
    }
}

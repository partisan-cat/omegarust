// SPDX-License-Identifier: GPL-3.0-or-later
//! Concordance: a window over the grid where words are looked for in the TMs and the project.

use std::ops::Range;

use gpui_kit::{
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        input::{Input, InputEvent, InputState},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    tm::concordance::{Found, Hit, Options},
    wire::Hits,
};

use crate::{
    editor::{Editor, Side},
    matches::lock,
    side::time,
    texts::{t, tw},
};

/// So many hits are drawn; with more, the search needs another word.
const SHOWN: usize = 100;

pub struct Finder {
    pub query: Entity<InputState>,
    endings: bool,
    parts: bool,
    case: bool,
    found: Option<Found>,
    searching: bool,
    /// The project and the TMs, by the numbers that the hits have.
    names: Vec<String>,
    _subscription: Subscription,
}

/// What the server has found, with what is only in the TMs of this computer. The project's own work is there too.
fn both(own: Found, mut names: Vec<String>, there: Hits) -> (Found, Vec<String>) {
    let range = |(from, to): (usize, usize)| from..to;
    let mut hits: Vec<Hit> = Vec::with_capacity(there.hits.len());
    for h in there.hits {
        let from = if h.from.is_empty() {
            0
        } else if let Some(at) = names.iter().skip(1).position(|n| *n == h.from) {
            at + 1
        } else {
            names.push(h.from);
            names.len() - 1
        };
        hits.push(Hit {
            from,
            id: 0,
            source: h.source,
            target: h.target,
            in_target: h.in_target,
            found: h.found.into_iter().map(range).collect(),
            guess: h.guess.map(range),
            changed_by: h.by,
            changed_at: h.at,
            document: h.document,
        });
    }
    hits.extend(own.hits.into_iter().filter(|h| h.from > 0));
    let found = Found {
        hits,
        more: there.more || own.more,
        translations: there.translations,
    };
    (found, names)
}

impl Editor {
    /// Opens it, with what is selected in the open segment; if it is open already, looks for that.
    pub fn open_finder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.open.as_ref().map_or(Side::Target, |o| o.side);
        let from = match side {
            Side::Source => &self.source,
            Side::Target => &self.target,
        };
        let selected = from.read(cx).selected_text().to_string();
        let selected = selected.trim().replace('\n', " ");
        let query = if let Some(f) = &self.finder {
            f.query.clone()
        } else {
            let state =
                cx.new(|cx| InputState::new(window, cx).placeholder(t("concordance.query")));
            let subscription = cx.subscribe_in(&state, window, |this, _, e: &InputEvent, _, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.search(cx);
                }
            });
            self.finder = Some(Finder {
                query: state.clone(),
                endings: true,
                parts: false,
                case: false,
                found: None,
                searching: false,
                names: Vec::new(),
                _subscription: subscription,
            });
            state
        };
        let search = !selected.is_empty();
        query.update(cx, |s, cx| {
            if search {
                s.set_value(selected, window, cx);
            }
            s.focus(window, cx);
        });
        if search {
            self.search(cx);
        }
        cx.notify();
    }

    pub fn close_finder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finder = None;
        self.target.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let Some(shelf) = self.open.as_ref().and_then(|o| o.matches.shelf.clone()) else {
            return self.say(t("match.opening"), cx);
        };
        let Some(f) = &mut self.finder else {
            return;
        };
        let options = Options {
            query: f.query.read(cx).value().to_string(),
            endings: f.endings,
            whole_words: !f.parts,
            match_case: f.case,
            ..Options::default()
        };
        f.searching = true;
        cx.notify();
        let asked = options.query.clone();
        let there = self.words_there();
        let done = cx.background_executor().spawn(async move {
            let there = there.map(|ask| ask(&options));
            let shelf = lock(&shelf);
            let names = shelf.memories().map(|(_, name, _)| name.to_owned());
            let names: Vec<String> = std::iter::once(t("match.project")).chain(names).collect();
            let own = shelf.concordance(&options)?;
            // without an answer, there is still what is here
            Ok(match there {
                Some(Ok(hits)) => both(own, names, hits),
                _ => (own, names),
            })
        });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            this.update(cx, |this, cx| {
                // another one was asked for since
                let same = this
                    .finder
                    .as_ref()
                    .is_some_and(|f| f.query.read(cx).value() == asked.as_str());
                let done = this.tell(done, cx);
                if let Some(f) = &mut this.finder {
                    f.searching = false;
                    if let Some((found, names)) = done.filter(|_| same) {
                        f.found = Some(found);
                        f.names = names;
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Puts a guessed translation where the caret is.
    fn insert_word(&mut self, word: &str, window: &mut Window, cx: &mut Context<Self>) {
        let word = word.to_owned();
        self.target.update(cx, |s, cx| {
            s.focus(window, cx);
            s.replace(word, window, cx);
        });
    }

    pub fn finder_box(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let look = self.look;
        let f = self.finder.as_ref()?;
        let this = cx.entity().downgrade();
        let choice = |id: &'static str, on: bool, set: fn(&mut Finder, bool)| {
            let this = this.clone();
            Checkbox::new(id)
                .label(t(&format!("concordance.{id}")))
                .checked(on)
                .on_change(move |on, _, cx| {
                    this.update(cx, |this, cx| {
                        if let Some(f) = &mut this.finder {
                            set(f, *on);
                        }
                        this.search(cx);
                    })
                    .ok();
                })
        };
        let choices = div()
            .flex()
            .flex_wrap()
            .gap_4()
            .child(choice("endings", f.endings, |f, on| f.endings = on))
            .child(choice("parts", f.parts, |f, on| f.parts = on))
            .child(choice("case", f.case, |f, on| f.case = on));
        let marked = |text: &str, found: &[Range<usize>], guess: Option<&Range<usize>>| {
            let bold = HighlightStyle {
                font_weight: Some(FontWeight::BOLD),
                color: Some(look.accent.into()),
                ..HighlightStyle::default()
            };
            let mut styles: Vec<_> = found.iter().map(|r| (r.clone(), bold)).collect();
            if let Some(g) = guess {
                let guessed = HighlightStyle {
                    background_color: Some(look.selected.into()),
                    ..HighlightStyle::default()
                };
                styles.push((g.clone(), guessed));
            }
            // line ends have as many bytes as a space
            StyledText::new(text.replace('\n', " ")).with_highlights(styles)
        };
        let mut results: Vec<AnyElement> = Vec::new();
        let mut words: Vec<AnyElement> = Vec::new();
        let mut summary = String::new();
        if f.searching {
            summary = t("concordance.searching");
        } else if let Some(found) = &f.found {
            let n = found.hits.len();
            summary = if n == 0 {
                t("concordance.none")
            } else if found.more || n > SHOWN {
                tw("concordance.more", &[&n.min(SHOWN)])
            } else {
                tw("concordance.count", &[&n])
            };
            let probable = found.translations.iter().take(6).enumerate();
            words.extend(probable.map(|(i, (word, times))| {
                let insert = word.clone();
                div()
                    .id(("word", i))
                    .role(gpui_kit::Role::Button)
                    .aria_label(tw("concordance.insert", &[word]))
                    .px_2()
                    .rounded(px(4.))
                    .bg(look.selected)
                    .cursor_pointer()
                    .child(format!("{word} ({times})"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.insert_word(&insert, window, cx);
                    }))
                    .into_any_element()
            }));
            results.extend(found.hits.iter().take(SHOWN).enumerate().map(|(i, hit)| {
                let (none, all) = (Vec::new(), &hit.found);
                let (in_source, in_target) = if hit.in_target {
                    (&none, all)
                } else {
                    (all, &none)
                };
                let guess = hit.guess.as_ref();
                let source = marked(&hit.source, in_source, guess.filter(|_| hit.in_target));
                let target = marked(&hit.target, in_target, guess.filter(|_| !hit.in_target));
                let mut about = vec![f.names.get(hit.from).cloned().unwrap_or_default()];
                if !hit.changed_by.is_empty() {
                    about.push(hit.changed_by.clone());
                }
                if hit.changed_at > 0 {
                    about.push(time(hit.changed_at));
                }
                let cell = |text: StyledText| div().flex_1().min_w_0().child(text);
                div()
                    .id(("hit", i))
                    .py(px(5.))
                    .border_b_1()
                    .border_color(look.border)
                    .child(
                        div()
                            .flex()
                            .gap_4()
                            .text_size(px(13.))
                            .child(cell(source))
                            .child(cell(target)),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(look.text3)
                            .child(about.join(", ")),
                    )
                    .into_any_element()
            }));
        }
        Some(
            div()
                .id("finder")
                .key_context("Finder")
                .role(gpui_kit::Role::Dialog)
                .aria_label(t("command.concordance"))
                .occlude()
                .absolute()
                // the matches beside it stay in sight
                .top(px(200.))
                .left(px(20.))
                .right(px(20. + self.side_width()))
                .bottom(px(44.))
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .bg(look.panel)
                .border_1()
                .border_color(look.outline)
                .rounded(px(6.))
                .shadow_lg()
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(t("ribbon.concordance")),
                        )
                        .child(
                            div().flex_1().child(
                                Input::new(&f.query)
                                    .small()
                                    .aria_label(t("concordance.query")),
                            ),
                        )
                        .child(
                            Button::new("search")
                                .primary()
                                .small()
                                .label(t("concordance.search"))
                                .on_click(cx.listener(|this, _, _, cx| this.search(cx))),
                        )
                        .child(
                            Button::new("close-finder")
                                .small()
                                .label(t("concordance.close"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close_finder(window, cx);
                                })),
                        ),
                )
                .child(choices)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().text_color(look.text2).child(summary))
                        .when(!words.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_color(look.text2)
                                    .child(t("concordance.probably")),
                            )
                        })
                        .children(words),
                )
                .child(
                    div()
                        .id("hits")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .children(results),
                ),
        )
    }
}

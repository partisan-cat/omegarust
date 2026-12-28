// SPDX-License-Identifier: GPL-3.0-or-later
//! Terms from the texts: words that come back often in the sources, with what they are probably called, to be put in
//! the term base.

use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::atomic::Ordering,
};

use gpui_kit::{
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        input::{Input, InputEvent, InputState},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Language,
    files::{file_name, write_whole},
    terms::{
        Base, By, Entry,
        extract::{Candidate, Found, Options, extract},
    },
    text::PLACE,
};

use crate::{
    comparison::Which,
    editor::Editor,
    terms::{file_name as shown_name, now},
    texts::{language, t, tw},
};

/// So many candidates are shown first, and so many more each time.
const SHOWN: usize = 50;

/// The box with the translation of a candidate.
struct Row {
    target: Entity<InputState>,
    _typed: Subscription,
}

pub struct ExtractionPage {
    language: Language,
    which: Which,
    options: Options,
    found: Found,
    rows: HashMap<String, Row>,
    ticked: HashSet<String>,
    shown: usize,
    /// The words that somebody said are no terms, when they are shown.
    rejected: Option<Vec<String>>,
    number: u64,
    searching: bool,
    window: AnyWindowHandle,
}

impl Editor {
    pub fn begin_extraction(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &self.open else {
            return;
        };
        let language = o.work.language().clone();
        // the guesses are of one language
        if (self.extraction.as_ref()).is_none_or(|p| p.language != language) {
            self.extraction = Some(ExtractionPage {
                language,
                which: Which::default(),
                options: Options::default(),
                found: Found::default(),
                rows: HashMap::new(),
                ticked: HashSet::new(),
                shown: SHOWN,
                rejected: None,
                number: 0,
                searching: false,
                window: window.window_handle(),
            });
        }
        self.extract_again(cx);
    }

    fn change_extraction(&mut self, change: impl FnOnce(&mut ExtractionPage)) {
        if let Some(p) = &mut self.extraction {
            change(p);
        }
    }

    /// Looks for the candidates anew, beside the window.
    fn extract_again(&mut self, cx: &mut Context<Self>) {
        let (Some(o), Some(p)) = (&self.open, &self.extraction) else {
            return;
        };
        let (from, to) = (o.work.source_language().clone(), o.work.language().clone());
        let options = p.options;
        let texts = o.work.for_extraction(&p.which.ids(o));
        let Some((texts, known, rejected)) = self.tell(texts, cx) else {
            return;
        };
        let (done, stop) = self.begin_busy(0, cx);
        let Some(p) = &mut self.extraction else {
            return;
        };
        p.number += 1;
        p.searching = true;
        let number = p.number;
        let found = cx.background_executor().spawn(async move {
            extract(&texts, [&from, &to], &options, &known, &rejected, &|| {
                done.fetch_add(1, Ordering::Relaxed);
                !stop.load(Ordering::Relaxed)
            })
        });
        let handle = p.window;
        cx.spawn(async move |this, cx| {
            let found = found.await;
            let shown = |_, window: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| {
                    let Some(p) = this.extraction.as_mut().filter(|p| p.number == number) else {
                        return;
                    };
                    p.searching = false;
                    this.busy = None;
                    if let Some(found) = found {
                        p.found = found;
                        p.shown = SHOWN;
                        // what was typed stays, for those that are still there
                        let there: HashSet<&String> =
                            p.found.candidates.iter().map(|c| &c.key).collect();
                        p.rows.retain(|key, _| there.contains(key));
                        p.ticked.retain(|key| there.contains(key));
                        this.boxes_for_candidates(window, cx);
                    }
                    cx.notify();
                })
                .ok();
            };
            handle.update(cx, shown).ok();
        })
        .detach();
        cx.notify();
    }

    /// A box for each candidate in sight, with the guess in it.
    fn boxes_for_candidates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &mut self.extraction else {
            return;
        };
        for c in p.found.candidates.iter().take(p.shown) {
            if p.rows.contains_key(&c.key) {
                continue;
            }
            let guess = c.guess.clone().unwrap_or_default();
            let target = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(t("extract.translation"))
                    .default_value(guess)
            });
            let key = c.key.clone();
            let typed = cx.subscribe(&target, move |this, state, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    let some = !state.read(cx).value().trim().is_empty();
                    this.tick_candidate(&key, some, cx);
                }
            });
            let row = Row {
                target,
                _typed: typed,
            };
            p.rows.insert(c.key.clone(), row);
        }
    }

    fn tick_candidate(&mut self, key: &str, on: bool, cx: &mut Context<Self>) {
        self.change_extraction(|p| {
            if on {
                p.ticked.insert(key.to_owned());
            } else {
                p.ticked.remove(key);
            }
        });
        cx.notify();
    }

    /// The ticked ones that have a translation, as entries.
    fn ticked_terms(&self, cx: &App) -> Vec<(String, Entry)> {
        let (Some(o), Some(p)) = (&self.open, &self.extraction) else {
            return Vec::new();
        };
        let ticked = p.found.candidates.iter();
        ticked
            .filter(|c| p.ticked.contains(&c.key))
            .filter_map(|c| {
                let target = p.rows.get(&c.key)?.target.read(cx).value();
                let target = target.trim();
                (!target.is_empty()).then(|| (c.key.clone(), c.entry(target, o.work.name())))
            })
            .collect()
    }

    fn add_candidates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let terms = self.ticked_terms(cx);
        let Some(path) = self.terms_base(cx) else {
            return;
        };
        let Some(o) = &self.open else {
            return;
        };
        let person = self.settings.person();
        let by = By {
            person: &person,
            at: &now(),
        };
        let entries: Vec<Entry> = terms.iter().map(|(_, e)| e.clone()).collect();
        let done = Base::open(&path, o.work.source_language(), o.work.language())
            .and_then(|mut b| b.add_new(&entries, by));
        let Some(added) = self.tell(done, cx) else {
            return;
        };
        self.change_extraction(|p| {
            for (key, _) in &terms {
                p.ticked.remove(key);
                p.rows.remove(key);
            }
            let done = |c: &Candidate| terms.iter().any(|(key, _)| *key == c.key);
            p.found.candidates.retain(|c| !done(c));
            p.found.known += terms.len();
        });
        self.say(tw("extract.added", &[&added, &shown_name(&path)]), cx);
        self.load_terms(cx);
        self.boxes_for_candidates(window, cx);
        cx.notify();
    }

    /// Says of a word that it is no term, or takes that back.
    fn reject_candidate(
        &mut self,
        key: &str,
        reject: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(o) = &mut self.open else {
            return;
        };
        let done = o.work.reject_term(key, reject);
        if self.tell(done, cx).is_none() {
            return;
        }
        self.change_extraction(|p| {
            if reject {
                p.found.candidates.retain(|c| c.key != key);
                p.found.rejected += 1;
                p.rows.remove(key);
                p.ticked.remove(key);
                if let Some(all) = &mut p.rejected {
                    all.push(key.to_owned());
                    all.sort();
                }
            } else if let Some(all) = &mut p.rejected {
                all.retain(|k| k != key);
            }
        });
        self.boxes_for_candidates(window, cx);
        cx.notify();
    }

    fn save_candidates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(o), Some(p)) = (&self.open, &self.extraction) else {
            return;
        };
        let contents = p.found.csv();
        let name = file_name(&tw("extract.file", &[&o.work.name(), o.work.language()]));
        let folder = o.work.path().parent().unwrap_or(Path::new("")).to_owned();
        self.ask_new_file(
            &folder,
            &name,
            move |this, to, _, cx| {
                let written = write_whole(&to, contents.as_bytes());
                if this.tell(written, cx).is_some() {
                    this.say_with_file(tw("export.done", &[&to.display()]), &to, cx);
                }
            },
            window,
            cx,
        );
    }

    fn extraction_bar(&self, p: &ExtractionPage, cx: &mut Context<Self>) -> AnyElement {
        fn again(
            this: &mut Editor,
            cx: &mut Context<Editor>,
            change: impl FnOnce(&mut ExtractionPage),
        ) {
            this.change_extraction(change);
            this.extract_again(cx);
        }
        div()
            .pt_3()
            .flex()
            .flex_wrap()
            .gap_2()
            .items_center()
            .child(Self::pick_documents(
                "extract-which",
                p.which,
                |this, which, cx| again(this, cx, |p| p.which = which),
                cx,
            ))
            .child(Self::pick_one(
                ("extract-times", 0),
                t("extract.times"),
                p.options.times,
                [2, 3, 5, 10, 20, 50].map(|n| (n, tw("extract.times.at_least", &[&n]))),
                |this, n, cx| again(this, cx, |p| p.options.times = n),
                cx,
            ))
            .child(Self::pick_one(
                ("extract-words", 0),
                t("extract.words"),
                p.options.words,
                (1..=8).map(|n| {
                    let key = if n == 1 {
                        "extract.words.one"
                    } else {
                        "extract.words.most"
                    };
                    (n, tw(key, &[&n]))
                }),
                |this, n, cx| again(this, cx, |p| p.options.words = n),
                cx,
            ))
            .child(
                Checkbox::new("extract-known")
                    .label(t("extract.known"))
                    .checked(p.options.known)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        let on = *on;
                        again(this, cx, |p| p.options.known = on);
                    })),
            )
            .into_any_element()
    }

    pub fn extraction_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let (Some(o), Some(p)) = (&self.open, &self.extraction) else {
            return div().into_any_element();
        };
        let look = self.look;
        let mut out = vec![self.extraction_bar(p, cx)];
        if p.searching {
            out.extend(self.progress_bar(cx));
        }
        let ready = self.ticked_terms(cx).len();
        let count = tw("extract.found", &[&p.found.candidates.len()]);
        let left = [
            (p.found.known, "extract.left.known", !p.options.known),
            (p.found.rejected, "extract.left.rejected", true),
        ];
        let left: Vec<String> = left
            .into_iter()
            .filter(|(n, _, tell)| *n > 0 && *tell)
            .map(|(n, key, _)| tw(key, &[&n]))
            .collect();
        let open = p.rejected.is_some();
        out.push(
            div()
                .pt_3()
                .pb_2()
                .flex()
                .items_center()
                .gap_2()
                .child(div().child(count))
                .child(div().text_color(look.text3).child(left.join(" ")))
                .when(p.found.rejected > 0 || open, |d| {
                    d.child(
                        Button::new("extract-rejected")
                            .small()
                            .ghost()
                            .label(t(if open {
                                "extract.rejected.hide"
                            } else {
                                "extract.rejected.show"
                            }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let o = this.open.as_ref();
                                let all = o.and_then(|o| o.work.rejected_terms().ok());
                                let mut all: Vec<String> =
                                    all.unwrap_or_default().into_iter().collect();
                                all.sort();
                                this.change_extraction(|p| p.rejected = (!open).then_some(all));
                                cx.notify();
                            })),
                    )
                })
                .child(div().flex_1())
                .child(
                    Button::new("extract-save")
                        .small()
                        .label(t("progress.save.table"))
                        .disabled(p.found.candidates.is_empty())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.save_candidates(window, cx);
                        })),
                )
                .child(
                    Button::new("extract-add")
                        .primary()
                        .small()
                        .label(tw("extract.add", &[&ready]))
                        .disabled(ready == 0 || p.searching)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.add_candidates(window, cx);
                        })),
                )
                .into_any_element(),
        );
        if let Some(all) = &p.rejected {
            out.push(self.rejected_words(all, cx));
        }
        for (i, c) in p.found.candidates.iter().take(p.shown).enumerate() {
            out.push(self.candidate(p, i, c, cx));
        }
        let more = p.found.candidates.len().saturating_sub(p.shown);
        if more > 0 {
            let button = Button::new("extract-more")
                .small()
                .label(tw("list.more", &[&more]))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.change_extraction(|p| p.shown += SHOWN);
                    this.boxes_for_candidates(window, cx);
                    cx.notify();
                }));
            out.push(div().pt_3().flex().child(button).into_any_element());
        }
        if p.found.candidates.is_empty() && !p.searching {
            let none = div().py_3().text_color(look.text3).child(t("extract.none"));
            out.push(none.into_any_element());
        }
        let title = tw("extract.title", &[&language(o.work.language().code())]);
        self.framed_page(title, t("extract.help"), out, cx)
            .into_any_element()
    }

    fn rejected_words(&self, all: &[String], cx: &mut Context<Self>) -> AnyElement {
        let words = all.iter().enumerate().map(|(i, word)| {
            let key = word.clone();
            Button::new(("extract-back", i))
                .small()
                .label(word.clone())
                .tooltip(t("extract.rejected.back"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.reject_candidate(&key, false, window, cx);
                    this.extract_again(cx);
                }))
        });
        div()
            .p_2()
            .rounded(px(4.))
            .bg(self.look.panel)
            .child(self.hint(t("extract.rejected.help")).pb_1())
            .child(div().flex().flex_wrap().gap_1().children(words))
            .into_any_element()
    }

    fn candidate(
        &self,
        p: &ExtractionPage,
        i: usize,
        c: &Candidate,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = self.look;
        let (tick, no) = (c.key.clone(), c.key.clone());
        let example = c.examples.first();
        let document = example.and_then(|(id, _)| {
            let o = self.open.as_ref()?;
            let name = c.documents.first()?;
            let document = o.work.documents().iter().find(|d| d.name == *name)?;
            Some((document.id, *id))
        });
        let n = c.documents.len();
        let mut there = tw("extract.where", &[&c.times]);
        if n > 1 {
            there = format!("{there}, {}", tw("extract.where.documents", &[&n]));
        }
        div()
            .py(px(6.))
            .flex()
            .items_center()
            .gap_3()
            .border_b_1()
            .border_color(look.border)
            .child(
                Checkbox::new(("extract-tick", i))
                    .checked(p.ticked.contains(&c.key))
                    .accessibility_label(c.term.clone())
                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                        this.tick_candidate(&tick, *on, cx);
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap_2()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(c.term.clone()),
                            )
                            .child(self.hint(there))
                            .when(c.known, |d| d.child(self.hint(t("extract.is_known")))),
                    )
                    .children(example.map(|(_, text)| {
                        let text = text.replace(PLACE, "").replace('\n', " ");
                        div()
                            .id(("extract-example", i))
                            .truncate()
                            .text_size(px(12.))
                            .text_color(look.text2)
                            .child(text)
                            .when_some(document, |d, (document, segment)| {
                                d.cursor_pointer().on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.go_from_page(document, segment, window, cx);
                                    },
                                ))
                            })
                    })),
            )
            .child(
                div()
                    .w(px(260.))
                    .flex_none()
                    .children(p.rows.get(&c.key).map(|r| {
                        Input::new(&r.target)
                            .small()
                            .aria_label(tw("extract.translation.of", &[&c.term]))
                    })),
            )
            .child(
                Button::new(("extract-no", i))
                    .small()
                    .ghost()
                    .label(t("extract.no"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.reject_candidate(&no, true, window, cx);
                    })),
            )
            .into_any_element()
    }
}

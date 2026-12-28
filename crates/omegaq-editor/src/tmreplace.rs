// SPDX-License-Identifier: GPL-3.0-or-later
//! The page to look for words in several TMs at once, also only in some string IDs, and to put others in their place.

use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering},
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
    Error,
    library::{Deed, Kind, Resource},
    search::{Search, Wanted},
    tm::{EntryId, Found, Memory, Within},
};

use crate::{
    editor::{Editor, Page},
    matches::Stop,
    replace::pieces,
    texts::{language, t, tw},
};

/// No more places are listed than these.
const MOST: usize = 5000;
const ROW: Pixels = px(44.);

/// A TM that can be looked in.
struct Tm {
    path: PathBuf,
    name: String,
    /// English to Spanish.
    languages: String,
    client: String,
    /// `None`: it is only of the open project.
    resource: Option<Resource>,
    ticked: bool,
}

struct Line {
    /// Its place in the TMs.
    tm: usize,
    found: Found,
    ticked: bool,
}

struct List {
    lines: Vec<Line>,
    more: bool,
    /// What was asked for, so that the same is replaced also when the boxes changed since.
    wanted: Wanted,
    within: Within,
    /// Words would only be deleted: the button asks once more.
    sure: bool,
}

pub struct TmReplacer {
    find: Entity<InputState>,
    new: Entity<InputState>,
    name: Entity<InputState>,
    case: bool,
    words: bool,
    regex: bool,
    source: bool,
    tms: Vec<Tm>,
    list: Option<List>,
    /// Looking or writing.
    busy: bool,
    writing: bool,
    stop: Stop,
    number: u64,
    _typed: Vec<Subscription>,
}

impl TmReplacer {
    fn ticked(&self) -> usize {
        let lines = self.list.iter().flat_map(|l| &l.lines);
        lines.filter(|l| l.ticked).count()
    }
}

/// The TMs of the library, and those that the open project has besides.
fn all_tms(editor: &Editor) -> Result<Vec<Tm>, Error> {
    let mut out: Vec<Tm> = Vec::new();
    let of_project = editor.open.as_ref().map(|o| {
        let (from, to) = (o.work.source_language(), o.work.language());
        (from.clone(), to.clone(), o.work.memories())
    });
    let both = |from: &str, to: &str| tw("tm.languages", &[&language(from), &language(to)]);
    for r in editor.library().list(Kind::Tm)? {
        let fits = of_project
            .as_ref()
            .is_none_or(|(from, to, _)| r.fits(from, to));
        out.push(Tm {
            path: r.path.clone(),
            name: r.name.clone(),
            languages: both(&r.about.source, &r.about.target),
            client: r.about.client.clone(),
            resource: Some(r),
            ticked: fits,
        });
    }
    if let Some((from, to, memories)) = of_project {
        for m in memories? {
            if m.path.is_file() && !out.iter().any(|tm| same(&tm.path, &m.path)) {
                out.push(Tm {
                    name: m
                        .path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into(),
                    languages: both(from.code(), to.code()),
                    client: t("tmreplace.project"),
                    path: m.path,
                    resource: None,
                    ticked: true,
                });
            }
        }
    }
    Ok(out)
}

fn same(a: &Path, b: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_owned());
    real(a) == real(b)
}

impl Editor {
    pub fn begin_tm_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tms = all_tms(self);
        let tms = self.tell(tms, cx).unwrap_or_default();
        let mut boxed = |key: &str| {
            let hint = t(key);
            cx.new(|cx| InputState::new(window, cx).placeholder(hint))
        };
        let find = boxed("tmreplace.find");
        let new = boxed("tmreplace.new");
        let name = boxed("tmreplace.name");
        let typed = [&find, &new, &name].map(|state| {
            cx.subscribe(state, |this, _, e: &InputEvent, cx| match e {
                InputEvent::PressEnter { .. } => this.look_in_tms(cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            })
        });
        find.update(cx, |s, cx| s.focus(window, cx));
        self.tm_replacer = Some(TmReplacer {
            find,
            new,
            name,
            case: false,
            words: false,
            regex: false,
            source: false,
            tms,
            list: None,
            busy: false,
            writing: false,
            stop: Stop::default(),
            number: 0,
            _typed: typed.into(),
        });
        cx.notify();
    }

    /// Looks in the TMs that are ticked, beside the window.
    pub fn look_in_tms(&mut self, cx: &mut Context<Self>) {
        let Some(r) = &mut self.tm_replacer else {
            return;
        };
        let read = |s: &Entity<InputState>| s.read(cx).value().to_string();
        let wanted = Wanted {
            find: read(&r.find),
            replace: read(&r.new),
            match_case: r.case,
            whole_words: r.words,
            regex: r.regex,
        };
        let within = Within {
            source: r.source,
            name: read(&r.name),
        };
        let search = Search::new(&wanted);
        let Some(search) = self.tell(search, cx) else {
            return;
        };
        let Some(r) = &mut self.tm_replacer else {
            return;
        };
        let all = r.tms.iter().enumerate().filter(|(_, tm)| tm.ticked);
        let paths: Vec<(usize, PathBuf)> = all.map(|(i, tm)| (i, tm.path.clone())).collect();
        if paths.is_empty() {
            return self.say_bad(t("tmreplace.no_tm"), cx);
        }
        if r.writing {
            return;
        }
        // the one before stops
        r.stop = Stop::default();
        r.number += 1;
        r.busy = true;
        r.list = None;
        let (number, stop) = (r.number, Arc::clone(&r.stop.0));
        let asked = within.clone();
        let done = cx.background_executor().spawn(async move {
            let mut lines = Vec::new();
            let mut more = false;
            for (tm, path) in paths {
                let left = MOST - lines.len();
                let (found, rest) = Memory::open(&path)?.places(&search, &asked, left, &stop)?;
                lines.extend(found.into_iter().map(|found| Line {
                    tm,
                    found,
                    ticked: true,
                }));
                more |= rest;
                if stop.load(Ordering::Relaxed) || more {
                    break;
                }
            }
            Ok::<_, Error>((lines, more))
        });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            this.update(cx, |this, cx| {
                if this.tm_replacer.as_ref().is_none_or(|r| r.number != number) {
                    return;
                }
                let done = this.tell(done, cx);
                if let Some(r) = &mut this.tm_replacer {
                    r.busy = false;
                    r.list = done.map(|(lines, more)| List {
                        lines,
                        more,
                        wanted,
                        within,
                        sure: false,
                    });
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Puts the new words in the entries that are ticked.
    fn replace_in_tms(&mut self, cx: &mut Context<Self>) {
        let library = self.library();
        let by = self.settings.person();
        let Some(r) = &mut self.tm_replacer else {
            return;
        };
        let Some(list) = r.list.as_mut().filter(|_| !r.busy) else {
            return;
        };
        if list.wanted.replace.is_empty() && !list.sure {
            list.sure = true;
            return cx.notify();
        }
        let mut all: Vec<(PathBuf, Option<Resource>, Vec<EntryId>)> = Vec::new();
        for (i, tm) in r.tms.iter().enumerate() {
            let lines = list.lines.iter().filter(|l| l.ticked && l.tm == i);
            let ids: Vec<EntryId> = lines.map(|l| l.found.id).collect();
            if !ids.is_empty() {
                all.push((tm.path.clone(), tm.resource.clone(), ids));
            }
        }
        let (wanted, source) = (list.wanted.clone(), list.within.source);
        (r.busy, r.writing) = (true, true);
        r.number += 1;
        let done = cx.background_executor().spawn(async move {
            let search = Search::new(&wanted)?;
            let at = jiff::Timestamp::now().as_millisecond();
            let detail = format!("{} → {}", wanted.find, wanted.replace);
            let (mut entries, mut tms) = (0, 0);
            for (path, resource, ids) in all {
                if let Some(r) = &resource {
                    library.keep(r)?;
                }
                let n = Memory::open(&path)?.replace_words(&ids, &search, source, &by, at)?;
                if let Some(r) = resource.filter(|_| n > 0) {
                    library.note(&r, Deed::Edited, &by, Some(n), &detail)?;
                }
                entries += n;
                tms += usize::from(n > 0);
            }
            Ok::<_, Error>((entries, tms))
        });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            this.update(cx, |this, cx| {
                let done = this.tell(done, cx);
                if let Some(r) = &mut this.tm_replacer {
                    (r.busy, r.writing) = (false, false);
                    r.list = None;
                }
                if let Some((entries, tms)) = done {
                    this.say(tw("tmreplace.done", &[&entries, &tms]), cx);
                }
                // the open project may use one of them
                this.load_matches(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Opens the entry of a line on the page of its TM.
    fn open_found_in_tm(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        let found = self.tm_replacer.as_ref().and_then(|r| {
            let line = r.list.as_ref()?.lines.get(line)?;
            let tm = r.tms.get(line.tm)?;
            Some((tm.path.clone(), tm.resource.clone(), line.found.id))
        });
        if let Some((path, resource, id)) = found {
            self.open_tm(path, resource, window, cx);
            if self.page == Page::TmEntries {
                self.open_entry_of_tm(id, window, cx);
            }
        }
    }

    fn change_tm_replacer(&mut self, change: impl FnOnce(&mut TmReplacer), cx: &mut Context<Self>) {
        if let Some(r) = &mut self.tm_replacer {
            change(r);
            // what is listed is not what the choices say any more
            r.list = None;
        }
        cx.notify();
    }

    // ------------------------------------------------------------------ the page

    pub fn tm_replace_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let Some(r) = &self.tm_replacer else {
            return div().into_any_element();
        };
        let this = cx.entity().downgrade();
        let tick =
            |id: SharedString, label: String, on: bool| Checkbox::new(id).label(label).checked(on);
        let tms = r.tms.iter().enumerate().map(|(i, tm)| {
            let this = this.clone();
            let about = [&tm.languages, &tm.client]
                .into_iter()
                .filter(|s| !s.is_empty());
            let about: Vec<&str> = about.map(String::as_str).collect();
            div()
                .py(px(3.))
                .child(
                    tick(format!("tm-tick-{i}").into(), tm.name.clone(), tm.ticked).on_change(
                        move |on: &bool, _, cx| {
                            let on = *on;
                            this.update(cx, |this, cx| {
                                this.change_tm_replacer(|r| r.tms[i].ticked = on, cx);
                            })
                            .ok();
                        },
                    ),
                )
                .child(self.hint(about.join(", ")).pl(px(24.)))
        });
        let tms: Vec<_> = tms.collect();
        let none = tms.is_empty();
        let every = |id: &'static str, key: &str, on: bool, cx: &mut Context<Self>| {
            Button::new(id)
                .xsmall()
                .label(t(key))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change_tm_replacer(|r| r.tms.iter_mut().for_each(|tm| tm.ticked = on), cx);
                }))
        };
        let side = div()
            .w(px(290.))
            .flex_none()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(look.border)
            .bg(look.panel)
            .child(
                div()
                    .p_3()
                    .pb_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("tmreplace.in")),
                    )
                    .child(every("tm-all", "tmreplace.all", true, cx))
                    .child(every("tm-none", "tmreplace.none", false, cx)),
            )
            .child(
                div()
                    .id("tm-ticks")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_3()
                    .pb_3()
                    .children(tms)
                    .when(none, |d| {
                        d.child(div().text_color(look.text3).child(t("library.empty")))
                    }),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(look.editor)
            .child(self.tm_replace_bar(r, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(side)
                    .child(self.tm_replace_list(r, cx)),
            )
            .into_any_element()
    }

    fn tm_replace_bar(&self, r: &TmReplacer, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = self.look;
        let this = cx.entity().downgrade();
        let choice = |id: &'static str, key: &str, on: bool, set: fn(&mut TmReplacer, bool)| {
            let this = this.clone();
            Checkbox::new(id)
                .label(t(key))
                .checked(on)
                .on_change(move |on: &bool, _, cx| {
                    let on = *on;
                    this.update(cx, |this, cx| this.change_tm_replacer(|r| set(r, on), cx))
                        .ok();
                })
        };
        let side = Self::pick_one(
            ("tm-replace-side", 0),
            t("tm.place"),
            r.source,
            [(false, t("tm.place.target")), (true, t("tm.place.source"))],
            |this, source, cx| this.change_tm_replacer(|r| r.source = source, cx),
            cx,
        );
        let field = |state: &Entity<InputState>, key: &str| {
            div()
                .flex_1()
                .min_w_0()
                .child(Input::new(state).small().aria_label(t(key)))
        };
        div()
            .px_3()
            .pt_3()
            .pb_2()
            .border_b_1()
            .border_color(look.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pb_2()
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("tmreplace.title")),
                    )
                    .child(
                        Button::new("tm-replace-back")
                            .small()
                            .label(t(if self.open.is_some() {
                                "page.back"
                            } else {
                                "page.back.one"
                            }))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.leave_page(window, cx)),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(field(&r.find, "tmreplace.find"))
                    .child(field(&r.new, "tmreplace.new"))
                    .child(field(&r.name, "tmreplace.name"))
                    .child(
                        Button::new("tm-look")
                            .small()
                            .primary()
                            .label(t("tmreplace.look"))
                            .on_click(cx.listener(|this, _, _, cx| this.look_in_tms(cx))),
                    ),
            )
            .child(
                div()
                    .pt_2()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_4()
                    .child(side)
                    .child(choice("tm-case", "find.case", r.case, |r, on| r.case = on))
                    .child(choice("tm-words", "find.words", r.words, |r, on| {
                        r.words = on;
                    }))
                    .child(choice("tm-regex", "find.regex", r.regex, |r, on| {
                        r.regex = on;
                    })),
            )
    }

    fn tm_replace_list(&self, r: &TmReplacer, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let message = |text: String| {
            div()
                .flex_1()
                .p_3()
                .text_color(look.text3)
                .child(text)
                .into_any_element()
        };
        if r.busy {
            return message(t(if r.writing {
                "tmreplace.writing"
            } else {
                "tm.searching"
            }));
        }
        let Some(list) = &r.list else {
            return message(t("tmreplace.help"));
        };
        if list.lines.is_empty() {
            return message(t("tmreplace.nothing"));
        }
        let mut tms: Vec<usize> = list.lines.iter().map(|l| l.tm).collect();
        tms.dedup();
        let count = if list.more {
            tw("tmreplace.more", &[&list.lines.len()])
        } else {
            tw("tmreplace.count", &[&list.lines.len(), &tms.len()])
        };
        let ticked = r.ticked();
        // an empty box is no order to delete the words: that is said on the button
        let gone = list.wanted.replace.is_empty();
        let label = if gone && list.sure {
            tw("tmreplace.delete.sure", &[&ticked])
        } else if gone {
            tw("tmreplace.delete", &[&ticked])
        } else {
            tw("tmreplace.now", &[&ticked])
        };
        let all = ticked == list.lines.len();
        let this = cx.entity().downgrade();
        let lines = uniform_list(
            "tm-found",
            list.lines.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                let line = |i| this.tm_found_line(i, cx);
                range
                    .map(line)
                    .map(|l| l.unwrap_or_else(|| div().h(ROW).into_any_element()))
                    .collect()
            }),
        )
        .flex_1()
        .min_h_0();
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .flex()
                    .items_center()
                    .gap_3()
                    .border_b_1()
                    .border_color(look.border)
                    .child(Checkbox::new("tm-found-all").checked(all).on_change(
                        move |on: &bool, _, cx| {
                            let on = *on;
                            this.update(cx, |this, cx| {
                                let r = this.tm_replacer.as_mut();
                                if let Some(l) = r.and_then(|r| r.list.as_mut()) {
                                    l.lines.iter_mut().for_each(|l| l.ticked = on);
                                }
                                cx.notify();
                            })
                            .ok();
                        },
                    ))
                    .child(div().flex_1().text_color(look.text2).child(count))
                    .child(
                        Button::new("tm-replace-now")
                            .small()
                            .label(label)
                            .disabled(ticked == 0)
                            .when(gone && list.sure, |b| b.danger())
                            .when(!gone, |b| b.primary())
                            .on_click(cx.listener(|this, _, _, cx| this.replace_in_tms(cx))),
                    ),
            )
            .child(lines)
            .into_any_element()
    }

    fn tm_found_line(&self, i: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = self.look;
        let r = self.tm_replacer.as_ref()?;
        let list = r.list.as_ref()?;
        let line = list.lines.get(i)?;
        let tm = r.tms.get(line.tm)?;
        let replace = !list.wanted.replace.is_empty();
        let text = pieces(
            &line.found.text,
            &line.found.hits,
            replace,
            self.settings.show(),
            look,
        );
        let mut place = tm.name.clone();
        if !line.found.name.is_empty() {
            place = format!("{place}, {}", line.found.name);
        }
        let this = cx.entity().downgrade();
        Some(
            div()
                .id(("tm-found-line", i))
                .w_full()
                .h(ROW)
                .px_3()
                .flex()
                .items_center()
                .gap_3()
                .border_b_1()
                .border_color(look.border)
                .hover(|d| d.bg(look.raised))
                .child(
                    Checkbox::new(("tm-found-tick", i))
                        .checked(line.ticked)
                        .on_change(move |on: &bool, _, cx| {
                            let on = *on;
                            this.update(cx, |this, cx| {
                                let list = this.tm_replacer.as_mut().and_then(|r| r.list.as_mut());
                                if let Some(l) = list.and_then(|l| l.lines.get_mut(i)) {
                                    l.ticked = on;
                                }
                                cx.notify();
                            })
                            .ok();
                        }),
                )
                .child(
                    div()
                        .id(("tm-found-text", i))
                        .role(gpui_kit::Role::Button)
                        .aria_label(line.found.text.spelled())
                        .flex_1()
                        .min_w_0()
                        .cursor_pointer()
                        .child(div().truncate().text_size(px(13.)).child(text))
                        .child(
                            div()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(look.text3)
                                .child(place),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_found_in_tm(i, window, cx);
                        })),
                )
                .into_any_element(),
        )
    }
}

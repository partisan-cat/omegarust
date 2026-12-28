// SPDX-License-Identifier: GPL-3.0-or-later
//! Alignment: an old document and its translation, side by side as pairs, to be put right and written to a TM.

use std::{
    ops::Range,
    path::{Path, PathBuf},
};

use gpui_kit::{
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        input::{Textarea, TextareaState},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Text,
    align::{Alignment, Row, Side, Written},
    files::{file_name, write_whole},
    project::Project,
    tm::{Memory, delta::Part},
};

use crate::{
    editor::Editor,
    matches::shown,
    terms::file_name as shown_name,
    texts::{language, t, tw},
};

const ROW: Pixels = px(46.);
/// So many changes can be undone.
const UNDO: usize = 50;

/// Where the pairs go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Goal {
    /// This one of the project's TMs.
    Tm(usize),
    New,
}

pub struct AlignmentPage {
    files: [Option<PathBuf>; 2],
    /// Sentence by sentence, or whole paragraphs.
    sentences: bool,
    done: Option<Alignment>,
    working: bool,
    /// Only the pairs that are to be looked at.
    doubtful: bool,
    /// The rows in the list.
    rows: Vec<usize>,
    /// The row that is open, and its translation.
    open: Option<(usize, Entity<TextareaState>)>,
    goal: Option<Goal>,
    /// "Other files" was pressed once, with work that nobody has written.
    sure: bool,
    /// Something was changed or taken since the pairs were last written.
    unwritten: bool,
    /// The rows and the open one as they were before each change, the last one at the end.
    before: Vec<(Vec<Row>, usize)>,
    scroll: UniformListScrollHandle,
}

/// What can be done with the open row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Deed {
    Up(Side),
    Down(Side),
    Apart(Side),
    Join,
    Again,
}

impl AlignmentPage {
    fn new() -> Self {
        Self {
            files: [None, None],
            sentences: true,
            done: None,
            working: false,
            doubtful: false,
            rows: Vec::new(),
            open: None,
            goal: None,
            sure: false,
            unwritten: false,
            before: Vec::new(),
            scroll: UniformListScrollHandle::new(),
        }
    }

    fn list_again(&mut self) {
        let Some(done) = &self.done else {
            return self.rows.clear();
        };
        let open = self.open.as_ref().map(|(row, _)| *row);
        let rows = done.rows.iter().enumerate();
        self.rows = rows
            // the open one stays in sight
            .filter(|(i, r)| !self.doubtful || r.doubtful || Some(*i) == open)
            .map(|(i, _)| i)
            .collect();
    }
}

impl Editor {
    pub fn begin_alignment(&mut self) {
        if self.alignment.is_none() {
            self.alignment = Some(AlignmentPage::new());
        }
        // the project may have other TMs now
        let first = self.first_tm();
        if let Some(p) = &mut self.alignment {
            p.goal = Some(first);
        }
    }

    fn change_alignment(
        &mut self,
        change: impl FnOnce(&mut AlignmentPage),
        cx: &mut Context<Self>,
    ) {
        if let Some(p) = &mut self.alignment {
            change(p);
        }
        cx.notify();
    }

    fn choose_aligned(&mut self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        let ask = ["align.ask.source", "align.ask.target"];
        self.ask_files(
            t(ask[side]),
            false,
            move |this, files, _, cx| {
                let file = files.into_iter().next();
                this.change_alignment(|p| p.files[side] = file, cx);
            },
            window,
            cx,
        );
    }

    /// Reads the two files and pairs them, beside the window.
    fn align_files(&mut self, cx: &mut Context<Self>) {
        let (Some(o), Some(p)) = (&self.open, &mut self.alignment) else {
            return;
        };
        let [Some(source), Some(target)] = p.files.clone() else {
            return;
        };
        let (from, to) = (o.work.source_language().clone(), o.work.language().clone());
        let sentences = p.sentences;
        p.working = true;
        let done = cx
            .background_executor()
            .spawn(async move { Alignment::of([&source, &target], [&from, &to], sentences) });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            this.update(cx, |this, cx| {
                let done = this.tell(done, cx);
                let first = this.first_tm();
                this.change_alignment(
                    |p| {
                        p.working = false;
                        p.done = done;
                        p.before.clear();
                        p.open = None;
                        p.doubtful = false;
                        p.goal = Some(first);
                        p.unwritten = p.done.is_some();
                        p.list_again();
                    },
                    cx,
                );
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// The first TM of the project that is written.
    fn first_tm(&self) -> Goal {
        let files = self.open.as_ref().and_then(|o| o.work.memory_files().ok());
        let at = files.and_then(|f| f.iter().position(|(_, writes)| *writes));
        at.map_or(Goal::New, Goal::Tm)
    }

    /// Takes over what is in the box of the open row.
    fn keep_aligned(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &mut self.alignment else {
            return;
        };
        if let (Some(done), Some((row, state))) = (&mut p.done, &p.open) {
            let typed = state.read(cx).value().to_string();
            if typed != done.target(*row).spelled() {
                done.write(*row, &typed);
                p.unwritten = true;
            }
        }
    }

    fn open_aligned(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_aligned(cx);
        let Some(p) = &mut self.alignment else {
            return;
        };
        let Some(done) = p.done.as_ref().filter(|d| row < d.rows.len()) else {
            p.open = None;
            p.list_again();
            return cx.notify();
        };
        let text = done.target(row).spelled();
        let state = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 8)
                .default_value(text)
        });
        p.open = Some((row, state));
        p.list_again();
        if let Some(at) = p.rows.iter().position(|r| *r == row) {
            p.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn take_aligned(&mut self, row: usize, take: bool, cx: &mut Context<Self>) {
        self.keep_aligned(cx);
        self.change_alignment(
            |p| {
                if let Some(done) = &mut p.done {
                    done.take(row, take);
                    p.unwritten = true;
                }
                // it stays in the list until the next one is opened
            },
            cx,
        );
    }

    fn move_aligned(&mut self, deed: Deed, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_aligned(cx);
        let Some(p) = &mut self.alignment else {
            return;
        };
        let (Some(done), Some(row)) = (&mut p.done, p.open.as_ref().map(|(r, _)| *r)) else {
            return;
        };
        if p.before.len() == UNDO {
            p.before.remove(0);
        }
        p.before.push((done.rows.clone(), row));
        match deed {
            Deed::Up(side) => {
                done.shift(row, side, false);
            }
            Deed::Down(side) => {
                done.shift(row, side, true);
            }
            Deed::Apart(side) => {
                done.apart(row, side);
            }
            Deed::Join => {
                done.join(row);
            }
            Deed::Again => done.again_after(row),
        }
        let row = row.min(done.rows.len().saturating_sub(1));
        p.unwritten = true;
        // the box has the text of before
        p.open = None;
        self.open_aligned(row, window, cx);
    }

    /// Takes the last move back.
    fn undo_aligned(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &mut self.alignment else {
            return;
        };
        if let (Some(done), Some((rows, row))) = (&mut p.done, p.before.pop()) {
            done.rows = rows;
            p.open = None;
            self.open_aligned(row, window, cx);
        }
    }

    /// The next pair that somebody has to look at, after the open one or from the beginning.
    fn next_doubtful(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_aligned(cx);
        let Some(p) = &self.alignment else {
            return;
        };
        let Some(done) = &p.done else {
            return;
        };
        let from = p.open.as_ref().map_or(0, |(r, _)| r + 1);
        let doubtful = |r: &usize| done.rows[*r].doubtful;
        let next = (from..done.rows.len())
            .find(doubtful)
            .or_else(|| (0..from.min(done.rows.len())).find(doubtful));
        match next {
            Some(row) => self.open_aligned(row, window, cx),
            None => self.say(t("align.no_more"), cx),
        }
    }

    fn write_aligned(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_aligned(cx);
        let (Some(o), Some(p)) = (&self.open, &self.alignment) else {
            return;
        };
        let files = o.work.memory_files();
        let goal = p.goal;
        let Some(files) = self.tell(files, cx) else {
            return;
        };
        let file = match goal {
            Some(Goal::Tm(at)) => files.get(at).map(|(file, _)| file.clone()),
            _ => None,
        };
        if let Some(file) = file {
            return self.put_aligned(&file, cx);
        }
        self.new_tm_then(window, cx, |this, file, cx| {
            this.put_aligned(&file, cx);
            let last = this
                .open
                .as_ref()
                .and_then(|o| o.work.memory_files().ok())
                .and_then(|f| f.iter().position(|(f, _)| *f == file));
            this.change_alignment(|p| p.goal = last.map(Goal::Tm), cx);
        });
    }

    fn put_aligned(&mut self, file: &Path, cx: &mut Context<Self>) {
        let person = self.settings.person();
        let Some(done) = self.alignment.as_ref().and_then(|p| p.done.as_ref()) else {
            return;
        };
        let written =
            Memory::open(file).and_then(|mut tm| done.put(&mut tm, &person, Project::time()));
        let Some(Written {
            added,
            replaced,
            same,
        }) = self.tell(written, cx)
        else {
            return;
        };
        let name = shown_name(file);
        self.say(tw("align.written", &[&name, &added, &replaced, &same]), cx);
        self.change_alignment(|p| p.unwritten = false, cx);
        self.load_matches(cx);
    }

    fn save_aligned(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_aligned(cx);
        let Some(done) = self.alignment.as_ref().and_then(|p| p.done.as_ref()) else {
            return;
        };
        let contents = done.csv();
        let name = file_name(&tw("align.file", &[&done.names[0], &done.names[1]]));
        let source = self.alignment.as_ref().and_then(|p| p.files[0].clone());
        let folder = source.and_then(|f| f.parent().map(Path::to_owned));
        self.ask_new_file(
            &folder.unwrap_or_default(),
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

    // ------------------------------------------------------------------ the page

    pub fn alignment_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let (Some(o), Some(p)) = (&self.open, &self.alignment) else {
            return div().into_any_element();
        };
        if let Some(done) = &p.done {
            return self.aligned(p, done, cx);
        }
        let look = self.look;
        let languages = [o.work.source_language(), o.work.language()].map(|l| language(l.code()));
        let mut out: Vec<AnyElement> = Vec::new();
        for (side, name) in languages.iter().enumerate() {
            let file = p.files[side].as_ref().map(|f| shown_name(f));
            let label = tw(["align.source", "align.target"][side], &[name]);
            out.push(
                div()
                    .pt_3()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .w(px(230.))
                            .flex_none()
                            .text_color(look.text2)
                            .child(label),
                    )
                    .child(
                        Button::new(("align-file", side))
                            .small()
                            .label(t("align.choose"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.choose_aligned(side, window, cx);
                            })),
                    )
                    .child(div().min_w_0().truncate().child(file.unwrap_or_default()))
                    .into_any_element(),
            );
        }
        out.push(
            div()
                .pt_3()
                .child(
                    Checkbox::new("align-sentences")
                        .label(t("align.sentences"))
                        .checked(p.sentences)
                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                            let on = *on;
                            this.change_alignment(|p| p.sentences = on, cx);
                        })),
                )
                .into_any_element(),
        );
        let ready = p.files.iter().all(Option::is_some);
        out.push(
            div()
                .pt_4()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    Button::new("align-go")
                        .primary()
                        .label(t("align.go"))
                        .disabled(!ready || p.working)
                        .on_click(cx.listener(|this, _, _, cx| this.align_files(cx))),
                )
                .when(p.working, |d| {
                    d.child(div().text_color(look.text2).child(t("align.working")))
                })
                .into_any_element(),
        );
        self.framed_page(t("align.title"), t("align.help"), out, cx)
            .into_any_element()
    }

    fn aligned(&self, p: &AlignmentPage, done: &Alignment, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let list = uniform_list(
            "aligned",
            p.rows.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                let Some(p) = &this.alignment else {
                    return Vec::new();
                };
                let row =
                    |at: usize| Some(this.aligned_row(p, p.done.as_ref()?, *p.rows.get(at)?, cx));
                range
                    .map(row)
                    .map(|r| r.unwrap_or_else(|| div().h(ROW).into_any_element()))
                    .collect()
            }),
        )
        .track_scroll(&p.scroll)
        .flex_1()
        .min_h_0();
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(look.editor)
            .child(self.aligned_bar(p, done, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(list)
                    .when(p.rows.is_empty(), |d| {
                        d.child(div().p_3().text_color(look.text3).child(t("align.no_more")))
                    }),
            )
            .children(
                p.open
                    .as_ref()
                    .map(|(row, state)| self.aligned_open(done, *row, state, cx)),
            )
            .into_any_element()
    }

    fn aligned_bar(
        &self,
        p: &AlignmentPage,
        done: &Alignment,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = self.look;
        let taken = done.rows.iter().filter(|r| r.take).count();
        let doubtful = done.rows.iter().filter(|r| r.doubtful).count();
        let files = self.open.as_ref().and_then(|o| o.work.memory_files().ok());
        let files = files.unwrap_or_default();
        let goals = files
            .iter()
            .enumerate()
            .map(|(i, (file, _))| (Goal::Tm(i), tw("align.goal", &[&shown_name(file)])))
            .chain([(Goal::New, t("align.goal.new"))]);
        let sure = p.sure;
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
                    .gap_3()
                    .pb_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(done.names.join("  /  ")),
                    )
                    .child(
                        Button::new("align-other")
                            .small()
                            .map(|b| if sure { b.danger() } else { b })
                            .label(t(if sure {
                                "align.other.sure"
                            } else {
                                "align.other"
                            }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.change_alignment(
                                    |p| {
                                        if sure || !p.unwritten {
                                            let files = p.files.clone();
                                            *p = AlignmentPage::new();
                                            p.files = files;
                                        } else {
                                            p.sure = true;
                                        }
                                    },
                                    cx,
                                );
                            })),
                    )
                    .child(
                        Button::new("align-back")
                            .small()
                            .label(t("page.back"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.keep_aligned(cx);
                                this.leave_page(window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_color(look.text2)
                            .child(tw("align.count", &[&done.rows.len(), &taken, &doubtful])),
                    )
                    .child(Self::pick_one(
                        ("align-show", 0),
                        t("entries.show"),
                        p.doubtful,
                        [
                            (false, t("align.show.all")),
                            (true, t("align.show.doubtful")),
                        ],
                        |this, doubtful, cx| {
                            this.change_alignment(
                                |p| {
                                    p.doubtful = doubtful;
                                    p.list_again();
                                },
                                cx,
                            );
                        },
                        cx,
                    ))
                    .child(
                        Button::new("align-next")
                            .small()
                            .label(t("align.next"))
                            .disabled(doubtful == 0)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.next_doubtful(window, cx);
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("align-save")
                            .small()
                            .label(t("progress.save.table"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_aligned(window, cx);
                            })),
                    )
                    .child(Self::pick_one(
                        ("align-goal", 0),
                        t("align.goal.tip"),
                        p.goal.unwrap_or(Goal::New),
                        goals,
                        |this, goal, cx| this.change_alignment(|p| p.goal = Some(goal), cx),
                        cx,
                    ))
                    .child(
                        Button::new("align-write")
                            .primary()
                            .small()
                            .label(tw("align.write", &[&taken]))
                            .disabled(taken == 0)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.write_aligned(window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn aligned_row(
        &self,
        p: &AlignmentPage,
        done: &Alignment,
        row: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (look, show) = (self.look, self.settings.show());
        let Some(r) = done.rows.get(row) else {
            return div().h(ROW).into_any_element();
        };
        let open = p.open.as_ref().is_some_and(|(at, _)| *at == row);
        let (source, target) = (done.source(row), done.target(row));
        let text = |text: &Text, right: bool| {
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .line_clamp(2)
                .when(right, |d| d.text_right())
                .child(shown([(Part::Same, text)], show, look))
        };
        let right = done.languages.each_ref().map(omegaq_core::Language::is_rtl);
        let (take, whole) = (r.take, done.is_whole(row));
        let mark = if r.doubtful {
            div().text_color(look.warning).child(t("align.look"))
        } else {
            div()
        };
        let said = tw("tm.row", &[&source.spelled(), &target.spelled()]);
        div()
            .id(("aligned-row", row))
            .role(gpui_kit::Role::Row)
            .aria_label(said.clone())
            .aria_selected(open)
            .w_full()
            .h(ROW)
            .px_3()
            .flex()
            .items_center()
            .gap_3()
            .border_b_1()
            .border_color(look.border)
            .text_size(px(13.))
            .line_height(px(18.))
            .cursor_pointer()
            .when(open, |d| d.bg(look.selected))
            .when(!open, |d| d.hover(|d| d.bg(look.raised)))
            .child(
                div()
                    .w(px(34.))
                    .flex_none()
                    .text_right()
                    .text_size(px(11.))
                    .text_color(look.text3)
                    .child((row + 1).to_string()),
            )
            .child(
                Checkbox::new(("aligned-take", row))
                    .checked(take)
                    .disabled(!whole)
                    .accessibility_label(tw("align.take", &[&(row + 1)]))
                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                        cx.stop_propagation();
                        this.take_aligned(row, *on, cx);
                    })),
            )
            .child(text(&source, right[0]))
            .child(text(&target, right[1]))
            .child(div().w(px(70.)).flex_none().text_size(px(11.)).child(mark))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_aligned(row, window, cx);
            }))
            .into_any_element()
    }

    /// The open row under the list, with everything that can be done with it.
    fn aligned_open(
        &self,
        done: &Alignment,
        row: usize,
        state: &Entity<TextareaState>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (look, show) = (self.look, self.settings.show());
        let Some(r) = done.rows.get(row) else {
            return div().into_any_element();
        };
        let last = row + 1 == done.rows.len();
        let undo = self
            .alignment
            .as_ref()
            .is_some_and(|p| !p.before.is_empty());
        let button = |id: &'static str, key: &str, deed: Deed, off: bool| {
            Button::new(id)
                .small()
                .label(t(key))
                .disabled(off)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.move_aligned(deed, window, cx);
                }))
        };
        let side = |ids: [&'static str; 3], side: Side, own: usize, other: usize| {
            div()
                .pt_2()
                .flex()
                .flex_wrap()
                .gap_1()
                .child(button(
                    ids[0],
                    "align.up",
                    Deed::Up(side),
                    own == 0 || row == 0,
                ))
                .child(button(
                    ids[1],
                    "align.down",
                    Deed::Down(side),
                    own == 0 || last && own + other < 2,
                ))
                .child(button(
                    ids[2],
                    "align.apart",
                    Deed::Apart(side),
                    own + other < 2 || own == 0,
                ))
        };
        let source = done.source(row);
        let head = |name: String| {
            div()
                .pb_1()
                .text_size(px(11.))
                .text_color(look.text3)
                .child(name)
        };
        let [from, to] = done.languages.each_ref().map(|l| language(l.code()));
        let (n, m) = (r.source.len(), r.target.len());
        let head_of = |name: &str, n: usize| {
            let key = if n == 1 {
                "align.sentence"
            } else {
                "align.sentences.n"
            };
            tw(key, &[&name, &n])
        };
        div()
            .id("aligned-open")
            .flex_none()
            .max_h(px(330.))
            .overflow_y_scroll()
            .p_3()
            .border_t_1()
            .border_color(look.border)
            .bg(look.panel)
            .child(
                div()
                    .flex()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(head(head_of(&from, n)))
                            .child(div().child(shown([(Part::Same, &source)], show, look)))
                            .child(side(
                                ["src-up", "src-down", "src-apart"],
                                Side::Source,
                                n,
                                m,
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(head(head_of(&to, m)))
                            .child(Textarea::new(state).aria_label(to.clone()))
                            .child(side(
                                ["tgt-up", "tgt-down", "tgt-apart"],
                                Side::Target,
                                m,
                                n,
                            )),
                    ),
            )
            .child(
                div()
                    .pt_3()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(button("align-join", "align.join", Deed::Join, last))
                    .child(button("align-again", "align.again", Deed::Again, last))
                    .child(
                        Button::new("align-undo")
                            .small()
                            .label(t("align.undo"))
                            .disabled(!undo)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.undo_aligned(window, cx);
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("align-take")
                            .small()
                            .primary()
                            .label(t("align.right"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.take_aligned(row, true, cx);
                                this.next_doubtful(window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}

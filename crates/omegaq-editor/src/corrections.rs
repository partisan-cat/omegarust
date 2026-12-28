// SPDX-License-Identifier: GPL-3.0-or-later
//! Corrections back into the client's own table: which file, what its columns are, what would change in it, and a copy
//! with the corrections.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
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
    Text,
    files::{file_name, write_whole},
    formats::{
        read_file,
        table::{Column, Role as Use, SheetColumns, letters},
    },
    message,
    project::corrections::{Client, Correction, Fit, What},
    tm::delta::difference,
};

use crate::{
    comparison::{Which, when},
    editor::Editor,
    matches::shown,
    terms::file_name as shown_name,
    texts::{language, t, tw},
};

/// So many corrections are shown first, and so many more each time.
const SHOWN: usize = 100;

pub struct CorrectionsPage {
    file: Option<PathBuf>,
    client: Option<Client>,
    which: Which,
    /// Everything since a moment, and not only what LQA corrected.
    since: bool,
    at: Entity<InputState>,
    all: Vec<Correction>,
    /// The places in `all` of those that are written.
    ticked: HashSet<usize>,
    shown: usize,
    _typed: Subscription,
}

/// Says what a column is; the one that was it before is nothing then.
fn set_column(sheet: &mut SheetColumns, index: Option<u32>, role: Use, language: &str) {
    let of = |c: &Column| c.role == role && (role != Use::Target || c.language == language);
    sheet.columns.retain(|c| !of(c) && Some(c.index) != index);
    if let Some(index) = index {
        sheet.columns.push(Column {
            index,
            role,
            language: if role == Use::Target {
                language.to_owned()
            } else {
                String::new()
            },
        });
        sheet.columns.sort_by_key(|c| c.index);
    }
}

impl Editor {
    pub fn begin_corrections(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.corrections.is_none() {
            let at = cx.new(|cx| InputState::new(window, cx).placeholder(t("compare.at")));
            let typed = cx.subscribe(&at, |this, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    this.find_corrections(cx);
                }
            });
            self.corrections = Some(CorrectionsPage {
                file: None,
                client: None,
                which: Which::All,
                since: false,
                at,
                all: Vec::new(),
                ticked: HashSet::new(),
                shown: SHOWN,
                _typed: typed,
            });
        }
        self.find_corrections(cx);
    }

    fn choose_client_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_files(
            t("corrections.choose"),
            false,
            |this, files, _, cx| {
                let Some(file) = files.into_iter().next() else {
                    return;
                };
                let read = read_file(&file);
                let read = this.open.as_ref().map(|o| {
                    let bytes = read?;
                    o.work.client_table(&file, bytes)
                });
                let Some(client) = read.and_then(|r| this.tell(r, cx)) else {
                    return;
                };
                if let Some(p) = &mut this.corrections {
                    p.file = Some(file);
                    p.client = Some(client);
                }
                this.find_corrections(cx);
            },
            window,
            cx,
        );
    }

    /// Compares the corrections with the table anew.
    fn find_corrections(&mut self, cx: &mut Context<Self>) {
        let (Some(o), Some(p)) = (&self.open, &self.corrections) else {
            return;
        };
        let what = if p.since {
            when(&p.at.read(cx).value()).map(What::Since)
        } else {
            Some(What::Lqa)
        };
        let all = match (&p.client, what) {
            (Some(client), Some(what)) => o.work.corrections(&p.which.ids(o), what, client),
            _ => Ok(Vec::new()),
        };
        let all = self.tell(all, cx).unwrap_or_default();
        if let Some(p) = &mut self.corrections {
            let ready = all.iter().enumerate();
            p.ticked = ready
                .filter(|(_, c)| c.fit == Fit::Ready)
                .map(|(i, _)| i)
                .collect();
            p.all = all;
            p.shown = SHOWN;
        }
        cx.notify();
    }

    fn change_client_columns(
        &mut self,
        change: impl FnOnce(&mut Vec<SheetColumns>),
        cx: &mut Context<Self>,
    ) {
        if let Some(client) = self.corrections.as_mut().and_then(|p| p.client.as_mut()) {
            change(&mut client.table.sheets);
            let kept = self.open.as_mut().map(|o| o.work.keep_client_table(client));
            if let Some(kept) = kept {
                self.tell(kept, cx);
            }
        }
        self.find_corrections(cx);
    }

    fn write_corrections(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &self.corrections else {
            return;
        };
        let (Some(client), Some(file)) = (&p.client, &p.file) else {
            return;
        };
        let these = p.all.iter().enumerate();
        let these = these.filter(|(i, _)| p.ticked.contains(i)).map(|(_, c)| c);
        let n = p.ticked.len();
        let made = client.with(these);
        let folder = file.parent().unwrap_or(Path::new("")).to_owned();
        let stem = file.file_stem().unwrap_or_default().to_string_lossy();
        let end = file.extension().unwrap_or_default().to_string_lossy();
        let name = file_name(&tw("corrections.file", &[&stem, &end]));
        let original = file.clone();
        let Some(bytes) = self.tell(made, cx) else {
            return;
        };
        self.ask_new_file(
            &folder,
            &name,
            move |this, to, _, cx| {
                // the client's file is never written over
                if to == original {
                    return this.say_bad(t("corrections.not_itself"), cx);
                }
                let written = write_whole(&to, &bytes);
                if this.tell(written, cx).is_some() {
                    let said = tw("corrections.written", &[&n, &to.display()]);
                    this.say_with_file(said, &to, cx);
                }
            },
            window,
            cx,
        );
    }

    /// The columns of a sheet, each with a button to choose which one it is.
    fn client_columns(
        &self,
        client: &Client,
        at: usize,
        sheet: &SheetColumns,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = self.look;
        let Some(o) = &self.open else {
            return div().into_any_element();
        };
        let to = o.work.language().clone();
        let grid = client.grid.sheets.iter().find(|s| s.name == sheet.name);
        let headings: Vec<String> = grid
            .and_then(|g| g.first_rows(1).into_iter().next())
            .unwrap_or_default()
            .into_iter()
            .map(|h| h.replace('\n', " ").chars().take(30).collect())
            .collect();
        let columns = || {
            let named = (0_u32..).zip(&headings);
            let named = named.map(|(i, h)| (Some(i), format!("{}: {h}", letters(i))));
            std::iter::once((None, t("corrections.column.none"))).chain(named.collect::<Vec<_>>())
        };
        let of = |role: Use| {
            let mut all = sheet.columns.iter().filter(|c| c.role == role);
            let one = if role == Use::Target {
                let own = |c: &&Column| {
                    c.language
                        .parse::<omegaq_core::Language>()
                        .is_ok_and(|l| l == to)
                };
                let found = all.clone().find(own);
                found.or_else(|| all.find(|c| c.language.is_empty()))
            } else {
                all.next()
            };
            one.map(|c| c.index)
        };
        let name = language(to.code());
        let picks = [
            ("client-id", Use::Id, t("corrections.column.id")),
            ("client-source", Use::Source, t("corrections.column.source")),
            (
                "client-target",
                Use::Target,
                tw("corrections.column.target", &[&name]),
            ),
        ];
        let picks: Vec<AnyElement> = picks
            .into_iter()
            .map(|(id, role, label)| {
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(div().text_color(look.text2).child(label.clone()))
                    .child(Self::pick_one(
                        (id, at),
                        label,
                        of(role),
                        columns(),
                        move |this, column, cx| {
                            let o = this.open.as_ref();
                            let code = o.map(|o| o.work.language().to_string());
                            let code = code.unwrap_or_default();
                            this.change_client_columns(
                                |sheets| {
                                    if let Some(sheet) = sheets.get_mut(at) {
                                        // a column for the only language has no name of it
                                        sheet.columns.retain(|c| {
                                            c.role != role
                                                || !c.language.is_empty()
                                                || role != Use::Target
                                        });
                                        set_column(sheet, column, role, &code);
                                    }
                                },
                                cx,
                            );
                        },
                        cx,
                    ))
                    .into_any_element()
            })
            .collect();
        let several = client.table.sheets.len() > 1;
        div()
            .pt_1()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .when(several, |d| {
                d.child(
                    Checkbox::new(("client-sheet", at))
                        .label(sheet.name.clone())
                        .checked(sheet.translate)
                        .on_click(cx.listener(move |this, on: &bool, _, cx| {
                            let on = *on;
                            this.change_client_columns(
                                |sheets| {
                                    if let Some(sheet) = sheets.get_mut(at) {
                                        sheet.translate = on;
                                    }
                                },
                                cx,
                            );
                        })),
                )
            })
            .when(sheet.translate, |d| d.children(picks))
            .into_any_element()
    }

    pub fn corrections_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let (Some(o), Some(p)) = (&self.open, &self.corrections) else {
            return div().into_any_element();
        };
        let look = self.look;
        let mut out: Vec<AnyElement> = Vec::new();
        out.push(
            div()
                .pt_3()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    Button::new("client-file")
                        .small()
                        .when(p.file.is_none(), |b| b.primary())
                        .label(t("corrections.choose"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.choose_client_table(window, cx);
                        })),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(p.file.as_ref().map(|f| shown_name(f)).unwrap_or_default()),
                )
                .into_any_element(),
        );
        let mut bar = div()
            .pt_3()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(Self::pick_one(
                ("corrections-what", 0),
                t("corrections.what"),
                p.since,
                [
                    (false, t("corrections.what.lqa")),
                    (true, t("corrections.what.since")),
                ],
                |this, since, cx| {
                    if let Some(p) = &mut this.corrections {
                        p.since = since;
                    }
                    this.find_corrections(cx);
                },
                cx,
            ));
        if p.since {
            let input = Input::new(&p.at).small().aria_label(t("compare.at"));
            bar = bar.child(div().w(px(160.)).child(input));
        }
        bar = bar.child(Self::pick_documents(
            "corrections-which",
            p.which,
            |this, which, cx| {
                if let Some(p) = &mut this.corrections {
                    p.which = which;
                }
                this.find_corrections(cx);
            },
            cx,
        ));
        out.push(bar.into_any_element());
        if let Some(client) = &p.client {
            out.push(self.heading(t("corrections.columns")).into_any_element());
            for (at, sheet) in client.table.sheets.iter().enumerate() {
                out.push(self.client_columns(client, at, sheet, cx));
            }
            if !client.is_ready(o.work.language()) {
                let said = div().pt_2().text_color(look.warning);
                out.push(
                    said.child(t("corrections.columns.missing"))
                        .into_any_element(),
                );
            }
            self.list_corrections(p, &mut out, cx);
        }
        let title = tw("corrections.title", &[&language(o.work.language().code())]);
        self.framed_page(title, t("corrections.help"), out, cx)
            .into_any_element()
    }

    fn list_corrections(
        &self,
        p: &CorrectionsPage,
        out: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
        let look = self.look;
        let counts = Fit::ALL.map(|fit| (fit, p.all.iter().filter(|c| c.fit == fit).count()));
        let counts = counts.iter().filter(|(_, n)| *n > 0);
        let counts: Vec<String> = counts
            .map(|(fit, n)| format!("{}: {n}", message::text(fit.key(), &[])))
            .collect();
        out.push(
            div()
                .pt_4()
                .pb_2()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .text_color(look.text2)
                        .child(if p.all.is_empty() {
                            t("corrections.none")
                        } else {
                            counts.join(". ")
                        }),
                )
                .child(
                    Button::new("corrections-write")
                        .primary()
                        .small()
                        .label(tw("corrections.write", &[&p.ticked.len()]))
                        .disabled(p.ticked.is_empty())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.write_corrections(window, cx);
                        })),
                )
                .into_any_element(),
        );
        // what somebody has to decide comes first
        let mut order: Vec<usize> = (0..p.all.len()).collect();
        let rank = |fit: Fit| match fit {
            Fit::Ready => 1,
            Fit::There => 2,
            _ => 0,
        };
        order.sort_by_key(|&i| (rank(p.all[i].fit), i));
        for &i in order.iter().take(p.shown) {
            out.push(self.correction(p, i, &p.all[i], cx));
        }
        let more = p.all.len().saturating_sub(p.shown);
        if more > 0 {
            let button = Button::new("corrections-more")
                .small()
                .label(tw("list.more", &[&more]))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(p) = &mut this.corrections {
                        p.shown += SHOWN;
                    }
                    cx.notify();
                }));
            out.push(div().pt_3().flex().child(button).into_any_element());
        }
    }

    fn correction(
        &self,
        p: &CorrectionsPage,
        i: usize,
        c: &Correction,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (look, show) = (self.look, self.settings.show());
        // what changes in the cell; where there is none, what changes in the project
        let was = if c.fit.can_go() { &c.cell } else { &c.before };
        let (new, was) = (Text::from(c.after.as_str()), Text::from(was.as_str()));
        let changed = difference(&new, &was);
        let pieces = changed.pieces.iter().map(|(p, t)| (*p, t));
        let ready = c.fit == Fit::Ready;
        let there = c.fit == Fit::There;
        let state = message::text(c.fit.key(), &[]);
        let (document, segment) = (c.document, c.segment);
        let place = c.place.as_ref().map(|p| {
            let cell = format!("{}{}", letters(p.column), p.row + 1);
            if p.sheet.is_empty() {
                cell
            } else {
                format!("{} {cell}", p.sheet)
            }
        });
        let mut about = vec![c.name.clone()];
        about.extend(place);
        about.retain(|s| !s.is_empty());
        div()
            .py_2()
            .border_b_1()
            .border_color(look.border)
            .flex()
            .gap_3()
            .child(
                Checkbox::new(("correction", i))
                    .checked(p.ticked.contains(&i))
                    .disabled(!c.fit.can_go())
                    .accessibility_label(tw("corrections.tick", &[&c.name]))
                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                        if let Some(p) = &mut this.corrections {
                            if *on {
                                p.ticked.insert(i);
                            } else {
                                p.ticked.remove(&i);
                            }
                        }
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(self.hint(about.join(", ")))
                            .when(!ready, |d| {
                                let colour = if there { look.text3 } else { look.warning };
                                d.child(div().text_size(px(11.)).text_color(colour).child(state))
                            }),
                    )
                    .child(div().text_color(look.text2).child(c.source.clone()))
                    .child(div().child(shown(pieces, show, look))),
            )
            .child(
                Button::new(("correction-go", i))
                    .small()
                    .ghost()
                    .label(t("two.go"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.go_from_page(document, segment, window, cx);
                    })),
            )
            .into_any_element()
    }

    /// The LQA report of some documents, as an Excel file.
    pub fn save_lqa_report(&mut self, which: Which, window: &mut Window, cx: &mut Context<Self>) {
        self.save_typed(cx);
        let Some(o) = &self.open else {
            return;
        };
        let now = crate::tmlist::moment(omegaq_core::project::Project::time());
        let name = language(o.work.language().code());
        let made = o.work.lqa_report(&which.ids(o));
        let made = made.and_then(|r| r.excel(&name, &now));
        let day = now.split(' ').next().unwrap_or_default();
        let with: [&dyn std::fmt::Display; 3] = [&o.work.name(), o.work.language(), &day];
        let file = file_name(&tw("lqa.report.file", &with));
        let folder = o.work.path().parent().unwrap_or(Path::new("")).to_owned();
        let Some(bytes) = self.tell(made, cx) else {
            return;
        };
        self.ask_new_file(
            &folder,
            &file,
            move |this, to, _, cx| {
                let written = write_whole(&to, &bytes);
                if this.tell(written, cx).is_some() {
                    this.say_with_file(tw("export.done", &[&to.display()]), &to, cx);
                }
            },
            window,
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{SheetColumns, Use, set_column};

    #[test]
    fn a_column_is_one_thing() {
        let mut sheet = SheetColumns::default();
        set_column(&mut sheet, Some(3), Use::Target, "es");
        set_column(&mut sheet, Some(4), Use::Target, "fr");
        set_column(&mut sheet, Some(0), Use::Id, "es");
        set_column(&mut sheet, Some(3), Use::Source, "es");
        let all: Vec<(u32, Use)> = sheet.columns.iter().map(|c| (c.index, c.role)).collect();
        assert_eq!(all, [(0, Use::Id), (3, Use::Source), (4, Use::Target)]);
        set_column(&mut sheet, None, Use::Id, "es");
        assert_eq!(sheet.columns.len(), 2);
    }
}

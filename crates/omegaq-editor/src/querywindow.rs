// SPDX-License-Identifier: GPL-3.0-or-later
//! The window that asks, step by step, how a query sheet is made: its file, its columns, what its words mean, and for
//! which projects that is. What is chosen is the editor's; this window only shows it.

use std::path::{Path, PathBuf};

use gpui_kit::{
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
        radio::{Radio, RadioGroup},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    formats::table::{Grid, Sheet},
    queries::{Column, Field, Format, QuerySheet, State, date_of},
};

use crate::{
    editor::Editor,
    look::Look,
    queries::{beside, read_sheet},
    terms::file_name,
    texts::{t, tw},
};

/// How many cells of a column are shown.
const CELLS: usize = 4;

/// Whose query sheet it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum For {
    Project,
    /// The project that is being made.
    New,
    /// A template of the library.
    Template(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Sheet,
    Columns,
    Words,
    Projects,
}

impl Part {
    const ALL: [Self; 4] = [Self::Sheet, Self::Columns, Self::Words, Self::Projects];

    fn name(self) -> String {
        t(match self {
            Self::Sheet => "query_window.sheet",
            Self::Columns => "query_window.columns",
            Self::Words => "query_window.words",
            Self::Projects => "query_window.projects",
        })
    }

    fn after(self, by: isize) -> Option<Self> {
        let at = Self::ALL.iter().position(|p| *p == self)?;
        Self::ALL.get(at.checked_add_signed(by)?).copied()
    }
}

/// What is being chosen.
pub struct SetUp {
    of: For,
    part: Part,
    file: Option<PathBuf>,
    grid: Grid,
    /// The sheet that shows how they are made, and its row with the headings.
    sheet: usize,
    heading: Option<usize>,
    format: Format,
    /// For all projects, and not only for this one or those of the template. `None`: nobody has said it.
    common: Option<bool>,
    /// All projects have a format already.
    had: Option<Format>,
    /// The template's projects have the same file too.
    same_file: bool,
}

impl SetUp {
    /// Until somebody says it, a format never takes the place of another that all projects have.
    fn is_common(&self) -> bool {
        self.common.unwrap_or_else(|| {
            let same = self.had.as_ref().is_none_or(|h| *h == self.format);
            same && !matches!(self.of, For::Template(_))
        })
    }

    fn sheet(&self) -> Option<&Sheet> {
        self.grid.sheets.get(self.sheet)
    }

    /// Takes a file; a format that fits it stays.
    fn take(&mut self, file: PathBuf, grid: Grid) {
        self.file = Some(file);
        self.grid = grid;
        let format = self.format.clone();
        if format.is_enough() && format.fits(&self.grid) {
            let has = |s: &Sheet| {
                let one = Grid {
                    sheets: vec![s.clone()],
                };
                format.fits(&one)
            };
            self.sheet = self.grid.sheets.iter().position(has).unwrap_or(0);
            self.heading = self
                .sheet()
                .filter(|_| format.headings)
                .and_then(Format::heading_row);
            return;
        }
        // the sheet with the most of what such a sheet has
        let score = |s: &Sheet| {
            let guess = Format::guess(s, Format::heading_row(s));
            let known = guess.columns.iter().filter(|c| c.field != Field::Ignore);
            (guess.is_enough(), known.count(), s.rows.len())
        };
        let all = self
            .grid
            .sheets
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.hidden);
        self.sheet = all
            .max_by_key(|(i, s)| (score(s), std::cmp::Reverse(*i)))
            .map_or(0, |(i, _)| i);
        self.heading = self.sheet().and_then(Format::heading_row);
        self.guess();
    }

    /// Guesses anew what the columns are.
    fn guess(&mut self) {
        let Some(sheet) = self.sheet() else {
            return;
        };
        let mut format = Format::guess(sheet, self.heading);
        if !format.headings {
            format.sheets = vec![sheet.name.clone()];
        }
        // several sheets like it, called as languages
        let like: Vec<&Sheet> = self.like(&format);
        format.by_sheet = like.len() > 1 && like.iter().all(|s| is_language(&s.name));
        format.guess_states(&self.grid);
        self.format = format;
    }

    /// The sheets that have the columns of a format.
    fn like(&self, format: &Format) -> Vec<&Sheet> {
        let open = Format {
            sheets: Vec::new(),
            ..format.clone()
        };
        let fits = |s: &&Sheet| {
            let one = Grid {
                sheets: vec![(*s).clone()],
            };
            !s.hidden && open.fits(&one)
        };
        self.grid.sheets.iter().filter(fits).collect()
    }

    fn set_field(&mut self, column: usize, field: Field) {
        // several columns can have answers, or what is always the same; of the others there is one
        if !matches!(
            field,
            Field::Answer | Field::Above | Field::Screenshot | Field::Ignore
        ) {
            for c in &mut self.format.columns {
                if c.field == field {
                    c.field = Field::Ignore;
                }
            }
        }
        if let Some(c) = self.format.columns.get_mut(column) {
            c.field = field;
        }
        if field == Field::Status {
            self.format.guess_states(&self.grid);
        }
    }

    fn is_ready(&self) -> bool {
        self.file.is_some() && self.format.is_enough() && self.format.fits(&self.grid)
    }

    fn cells(&self, column: u32) -> Vec<String> {
        let Some(sheet) = self.sheet() else {
            return Vec::new();
        };
        let first = self.heading.map_or(0, |h| h + 1);
        let rows = sheet.rows.iter().skip(first);
        let values = rows.filter_map(|r| {
            let cell = r.cells.iter().find(|c| c.column == column)?;
            let value = cell.value.as_deref()?.trim();
            let field = self.format.columns.iter().find(|c| c.index == column);
            let dates =
                field.is_some_and(|c| matches!(c.field, Field::AskedOn | Field::AnsweredOn));
            let value = if dates {
                date_of(value)
            } else {
                value.replace('\n', " ")
            };
            (!value.is_empty()).then_some(value)
        });
        values.take(CELLS).collect()
    }
}

/// Whether the name of a sheet is a language.
fn is_language(name: &str) -> bool {
    // a query of a sheet of that name is for some language, and so not for one that nobody has
    let query = omegaq_core::queries::Query {
        language: name.to_owned(),
        ..Default::default()
    };
    let nobody: Result<omegaq_core::Language, _> = "tlh".parse();
    nobody.is_ok_and(|l| !query.is_for(&l))
}

pub fn field_name(field: Field) -> String {
    t(&format!("query_field.{}", field.name()))
}

pub struct QueryWindow {
    editor: WeakEntity<Editor>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl QueryWindow {
    fn new(editor: &Entity<Editor>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let subscriptions = [
            cx.observe_in(editor, window, |_, editor, window, cx| {
                // it is done, or there is no project any more
                if editor.read(cx).query_setup.is_none() {
                    window.remove_window();
                }
                cx.notify();
            }),
            cx.observe_release_in(editor, window, |_, _, window, _| window.remove_window()),
        ];
        Self {
            editor: editor.downgrade(),
            focus,
            _subscriptions: subscriptions,
        }
    }
}

impl Render for QueryWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(editor) = self.editor.upgrade() else {
            return div().into_any_element();
        };
        let parts = editor.update(cx, |editor, cx| {
            let setup = editor.query_setup.as_ref()?;
            let body = match setup.part {
                Part::Sheet => editor.query_part_sheet(setup, cx),
                Part::Columns => editor.query_part_columns(setup, cx),
                Part::Words => editor.query_part_words(setup, cx),
                Part::Projects => editor.query_part_projects(setup, cx),
            };
            Some((
                editor.look,
                editor.query_steps(setup, cx),
                body,
                editor.query_buttons(setup, cx),
                editor.note(cx).map(IntoElement::into_any_element),
            ))
        });
        let Some((look, steps, body, buttons, note)) = parts else {
            return div().into_any_element();
        };
        div()
            .key_context("QueryWindow")
            .track_focus(&self.focus)
            .on_key_down(|e: &KeyDownEvent, window, _| {
                if e.keystroke.key == "escape" {
                    window.remove_window();
                }
            })
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(look.editor)
            .text_color(look.text)
            .text_size(px(12.))
            .child(steps)
            .child(
                div()
                    .id("query-window")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_5()
                    .pt_2()
                    .pb_4()
                    .children(body),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .gap_2()
                    .px_5()
                    .py_2()
                    .border_t_1()
                    .border_color(look.border)
                    .bg(look.panel)
                    .children(buttons),
            )
            .children(note)
            .into_any_element()
    }
}

/// A button with a list, for what one of its entries does.
pub fn choices<T: Clone + PartialEq + 'static>(
    id: impl Into<ElementId>,
    entries: Vec<(T, String)>,
    now: &T,
    set: impl Fn(&mut Editor, T, &mut Context<Editor>) + Clone + 'static,
    cx: &mut Context<Editor>,
) -> AnyElement {
    let label = entries.iter().find(|(v, _)| v == now);
    let label = label.map(|(_, name)| name.clone()).unwrap_or_default();
    let (this, now) = (cx.entity().downgrade(), now.clone());
    Button::new(id)
        .small()
        .label(label)
        .dropdown_caret(true)
        .dropdown_menu(move |mut menu: PopupMenu, _, _| {
            for (value, name) in &entries {
                let (this, set, value) = (this.clone(), set.clone(), value.clone());
                menu = menu.item(
                    PopupMenuItem::new(name.clone())
                        .checked(value == now)
                        .on_click(move |_, _, cx| {
                            let value = value.clone();
                            this.update(cx, |this, cx| set(this, value, cx)).ok();
                        }),
                );
            }
            menu.scrollable(true).max_h(px(380.))
        })
        .into_any_element()
}

/// A name, and what is chosen for it.
pub fn line(look: Look, name: String, choice: impl IntoElement) -> AnyElement {
    div()
        .py_1()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .w(px(210.))
                .flex_none()
                .text_color(look.text2)
                .child(name),
        )
        .child(choice)
        .into_any_element()
}

impl Editor {
    pub fn open_query_window(&mut self, of: For, window: &mut Window, cx: &mut Context<Self>) {
        let library = self.library();
        let had = library.query_format();
        let (sheet, folder) = match &of {
            For::Project => {
                let Some(o) = &self.open else {
                    return;
                };
                let folder = o.work.path().parent().map(Path::to_owned);
                (o.queries.sheet.clone(), folder)
            }
            For::New => (self.new_query_sheet().cloned(), None),
            For::Template(name) => {
                let all = library.templates();
                let Some(all) = self.tell(all, cx) else {
                    return;
                };
                let found = all.into_iter().find(|t| t.name == *name);
                (found.and_then(|t| t.queries), None)
            }
        };
        let own = sheet.as_ref().and_then(|s| s.own.clone());
        let mut setup = SetUp {
            of,
            part: Part::Sheet,
            file: None,
            grid: Grid::default(),
            sheet: 0,
            heading: None,
            common: own.is_some().then_some(false),
            format: own.or_else(|| had.clone()).unwrap_or_default(),
            had,
            same_file: sheet.as_ref().is_some_and(|s| !s.file.is_empty()),
        };
        // the file that is used now, if it is still there
        let file = sheet.map(|s| s.file).filter(|f| !f.is_empty());
        let file: Option<PathBuf> = file.map(|f| folder.unwrap_or_default().join(f));
        if let Some(file) = file
            && let Ok(grid) = read_sheet(&file)
        {
            setup.take(file, grid);
        }
        self.query_setup = Some(setup);
        self.show_query_window(window, cx);
        cx.notify();
    }

    fn show_query_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // it is there already, perhaps behind this one
        if let Some(there) = self.query_window {
            let shown = there.update(cx, |_, window, _| window.activate_window());
            if shown.is_ok() {
                return;
            }
        }
        let editor = cx.entity();
        let size = size(px(860.), px(680.));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                window.display(cx).map(|d| d.id()),
                size,
                cx,
            ))),
            window_min_size: Some(self::size(px(620.), px(420.))),
            titlebar: Some(TitlebarOptions {
                title: Some(t("query_window.title").into()),
                ..TitlebarOptions::default()
            }),
            ..WindowOptions::default()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| QueryWindow::new(&editor, window, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = opened.await;
            this.update(cx, |this, cx| match opened {
                Ok((window, _)) => this.query_window = Some(window),
                Err(e) => this.say_bad(e.to_string(), cx),
            })
            .ok();
        })
        .detach();
    }

    fn change_setup(&mut self, change: impl FnOnce(&mut SetUp), cx: &mut Context<Self>) {
        if let Some(setup) = &mut self.query_setup {
            change(setup);
        }
        cx.notify();
    }

    /// A button with a list; each entry changes what is being chosen.
    fn setup_list<T: Clone + PartialEq + 'static>(
        &self,
        id: impl Into<ElementId>,
        entries: Vec<(T, String)>,
        now: &T,
        set: impl Fn(&mut SetUp, T) + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let set = move |this: &mut Self, value: T, cx: &mut Context<Self>| {
            this.change_setup(|s| set(s, value), cx);
        };
        choices(id, entries, now, set, cx)
    }

    fn query_steps(&self, setup: &SetUp, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let steps = Part::ALL.into_iter().enumerate().map(|(i, part)| {
            let here = part == setup.part;
            let may = part == Part::Sheet || setup.file.is_some();
            div()
                .id(("query-step", i))
                .role(gpui_kit::Role::Button)
                .aria_label(part.name())
                .flex()
                .gap_2()
                .pb_1()
                .border_b_2()
                .border_color(if here { look.accent } else { look.editor })
                .text_color(if here { look.text } else { look.text3 })
                .when(here, |d| d.font_weight(FontWeight::SEMIBOLD))
                .child((i + 1).to_string())
                .child(part.name())
                .when(may, |d| {
                    d.cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.change_setup(|s| s.part = part, cx);
                        }))
                })
        });
        div()
            .flex_none()
            .px_5()
            .pt_4()
            .flex()
            .gap_5()
            .children(steps)
            .into_any_element()
    }

    fn query_buttons(&self, setup: &SetUp, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let step = |key: &'static str, to: Option<Part>, may: bool, cx: &mut Context<Self>| {
            Button::new(key)
                .label(t(key))
                .disabled(to.is_none() || !may)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(to) = to {
                        this.change_setup(|s| s.part = to, cx);
                    }
                }))
        };
        out.push(step("query_window.back", setup.part.after(-1), true, cx).into_any_element());
        let may = setup.file.is_some() && (setup.part != Part::Columns || setup.format.is_enough());
        let next = step("query_window.next", setup.part.after(1), may, cx);
        let next = if setup.part == Part::Projects {
            next
        } else {
            next.primary()
        };
        out.push(next.into_any_element());
        let last = setup.part == Part::Projects;
        out.push(
            Button::new("query-done")
                .when(last, |b| b.primary())
                .label(t("query_window.done"))
                .disabled(!setup.is_ready())
                .on_click(cx.listener(|this, _, _, cx| this.finish_query_window(cx)))
                .into_any_element(),
        );
        out.push(div().flex_1().into_any_element());
        out.push(
            Button::new("query-cancel")
                .ghost()
                .label(t("new.cancel"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.query_setup = None;
                    cx.notify();
                }))
                .into_any_element(),
        );
        out
    }

    // ------------------------------------------------------------------ the steps

    fn query_part_sheet(&self, setup: &SetUp, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let mut out = vec![
            self.hint(t("query_window.sheet.help"))
                .pb_2()
                .into_any_element(),
        ];
        let name = setup.file.as_deref().map(file_name);
        out.push(line(
            look,
            t("query_window.file"),
            div().flex().gap_2().items_center().children(name).child(
                Button::new("query-file")
                    .small()
                    .label(t("query_window.file.choose"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.choose_query_file(window, cx);
                    })),
            ),
        ));
        if setup.file.is_none() {
            return out;
        }
        if setup.grid.sheets.len() > 1 {
            let tabs = setup.grid.sheets.iter().enumerate();
            let tabs = tabs.map(|(i, s)| (i, s.name.clone())).collect();
            let choose = self.setup_list(
                "query-tab",
                tabs,
                &setup.sheet,
                |s, i| {
                    s.sheet = i;
                    s.heading = s.sheet().and_then(Format::heading_row);
                    s.guess();
                },
                cx,
            );
            out.push(line(look, t("query_window.like"), choose));
        }
        let Some(sheet) = setup.sheet() else {
            return out;
        };
        let mut rows = vec![(None, t("query_window.headings.none"))];
        for (i, row) in sheet.rows.iter().enumerate().take(15) {
            let cells = row.cells.iter().filter_map(|c| c.value.as_deref());
            let cells: Vec<&str> = cells.map(str::trim).filter(|c| !c.is_empty()).collect();
            if cells.is_empty() {
                continue;
            }
            let mut text: String = cells.join(" | ").replace('\n', " ");
            if text.chars().count() > 70 {
                text = text.chars().take(69).collect::<String>() + "…";
            }
            let number = row.index + 1;
            rows.push((Some(i), tw("query_window.headings.row", &[&number, &text])));
        }
        let headings = self.setup_list(
            "query-headings",
            rows,
            &setup.heading,
            |s, row| {
                s.heading = row;
                s.guess();
            },
            cx,
        );
        out.push(line(look, t("query_window.headings"), headings));

        let like = setup.like(&setup.format);
        if setup.grid.sheets.len() > 1 && setup.format.headings {
            let names: Vec<&str> = like.iter().map(|s| s.name.as_str()).collect();
            let all = tw("query_window.tabs.all", &[&names.join(", ")]);
            let this = cx.entity().downgrade();
            let tabs = RadioGroup::vertical("query-tabs")
                .child(Radio::new("query-tabs-all").label(all))
                .child(
                    Radio::new("query-tabs-one").label(tw("query_window.tabs.one", &[&sheet.name])),
                )
                .selected_index(Some(usize::from(!setup.format.sheets.is_empty())))
                .on_change(move |i, _, cx| {
                    let one = *i == 1;
                    this.update(cx, |this, cx| {
                        this.change_setup(
                            |s| {
                                let name = s.sheet().map(|t| t.name.clone());
                                s.format.sheets = name.filter(|_| one).into_iter().collect();
                                s.format.by_sheet &= !one;
                            },
                            cx,
                        );
                    })
                    .ok();
                });
            out.push(line(look, t("query_window.tabs"), tabs));
            if setup.format.sheets.is_empty() {
                out.push(line(
                    look,
                    String::new(),
                    Checkbox::new("query-by-tab")
                        .label(t("query_window.by_tab"))
                        .checked(setup.format.by_sheet)
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            let on = *on;
                            this.change_setup(|s| s.format.by_sheet = on, cx);
                        })),
                ));
            }
        }
        out
    }

    fn choose_query_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_files(
            t("query_window.file.choose"),
            false,
            |this, files, _, cx| {
                let Some(file) = files.into_iter().next() else {
                    return;
                };
                let grid = read_sheet(&file);
                if let Some(grid) = this.tell(grid, cx) {
                    this.change_setup(|s| s.take(file, grid), cx);
                }
            },
            window,
            cx,
        );
    }

    fn query_part_columns(&self, setup: &SetUp, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let mut out = vec![
            self.hint(t("query_window.columns.help"))
                .pb_2()
                .into_any_element(),
        ];
        let fields: Vec<(Field, String)> =
            Field::ALL.iter().map(|f| (*f, field_name(*f))).collect();
        for (i, column) in setup.format.columns.iter().enumerate() {
            let quiet = column.field == Field::Ignore;
            let choose = self.setup_list(
                ("query-column", i),
                fields.clone(),
                &column.field,
                move |s, field| s.set_field(i, field),
                cx,
            );
            out.push(
                div()
                    .py(px(4.))
                    .border_b_1()
                    .border_color(look.border)
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .w(px(190.))
                            .flex_none()
                            .truncate()
                            .when(quiet, |d| d.text_color(look.text3))
                            .child(Format::name_of(column)),
                    )
                    .child(div().w(px(230.)).flex_none().child(choose))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(look.text2)
                            .child(setup.cells(column.index).join("  |  ")),
                    )
                    .into_any_element(),
            );
        }
        if !setup.format.is_enough() {
            let missing = div().pt_2().text_color(look.error);
            out.push(
                missing
                    .child(t("query_window.columns.missing"))
                    .into_any_element(),
            );
        }
        out
    }

    fn query_part_words(&self, setup: &SetUp, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let mut out = Vec::new();
        let status = |c: &&Column| c.field == Field::Status;
        let Some(column) = setup.format.columns.iter().find(status) else {
            out.push(div().child(t("query_window.words.none")).into_any_element());
            return out;
        };
        out.push(
            self.hint(tw("query_window.words.help", &[&Format::name_of(column)]))
                .pb_2()
                .into_any_element(),
        );
        let states: Vec<(Option<State>, String)> = vec![
            (Some(State::Open), t("queries.state.open")),
            (Some(State::Answered), t("queries.state.answered")),
            (Some(State::Closed), t("queries.state.closed")),
            (None, t("query_window.words.answer")),
        ];
        let mut words = setup.format.words(&setup.grid);
        // those that the format has and this file does not
        for w in [
            &setup.format.open,
            &setup.format.answered,
            &setup.format.closed,
        ] {
            for w in w {
                if !words.iter().any(|(there, _)| there.eq_ignore_ascii_case(w)) {
                    words.push((w.clone(), 0));
                }
            }
        }
        for (i, (word, times)) in words.iter().enumerate() {
            let of = word.clone();
            let choose = self.setup_list(
                ("query-word", i),
                states.clone(),
                &setup.format.state_of(word),
                move |s, state| s.format.set_state(&of, state),
                cx,
            );
            out.push(line(look, tw("query_window.word", &[word, times]), choose));
        }
        let mut new: Vec<(String, String)> = vec![(String::new(), t("query_window.new.nothing"))];
        new.extend(words.into_iter().map(|(w, _)| (w.clone(), w)));
        if !new.iter().any(|(w, _)| *w == setup.format.new) {
            new.push((setup.format.new.clone(), setup.format.new.clone()));
        }
        let choose = self.setup_list(
            "query-new",
            new,
            &setup.format.new,
            |s, w| s.format.new = w,
            cx,
        );
        out.push(div().h_3().into_any_element());
        out.push(line(look, t("query_window.new"), choose));
        out
    }

    fn query_part_projects(&self, setup: &SetUp, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let mut out = Vec::new();
        let own = match &setup.of {
            For::Project | For::New => t("query_window.for.project"),
            For::Template(name) => tw("query_window.for.template", &[name]),
        };
        let this = cx.entity().downgrade();
        out.push(
            RadioGroup::vertical("query-for")
                .child(Radio::new("query-for-all").label(t("query_window.for.all")))
                .child(Radio::new("query-for-own").label(own))
                .selected_index(Some(usize::from(!setup.is_common())))
                .on_change(move |i, _, cx| {
                    let common = *i == 0;
                    this.update(cx, |this, cx| {
                        this.change_setup(|s| s.common = Some(common), cx);
                    })
                    .ok();
                })
                .into_any_element(),
        );
        out.push(
            self.hint(t("query_window.for.help"))
                .pt_1()
                .into_any_element(),
        );
        if setup.is_common() && setup.had.as_ref().is_some_and(|h| *h != setup.format) {
            let warn = div().pt_1().text_color(look.warning);
            out.push(
                warn.child(t("query_window.for.replaces"))
                    .into_any_element(),
            );
        }
        if matches!(setup.of, For::Template(_)) {
            out.push(
                div()
                    .pt_2()
                    .child(
                        Checkbox::new("query-same-file")
                            .label(t("query_window.same_file"))
                            .checked(setup.same_file)
                            .on_change(cx.listener(|this, on: &bool, _, cx| {
                                let on = *on;
                                this.change_setup(|s| s.same_file = on, cx);
                            })),
                    )
                    .into_any_element(),
            );
        }
        // what comes of it, to see whether it is right
        let all = setup.format.read(&setup.grid);
        let n = |state| all.iter().filter(|q| q.state == state).count();
        out.push(self.heading(t("query_window.seen")).into_any_element());
        let sums = [
            &all.len(),
            &n(State::Open),
            &n(State::Answered),
            &n(State::Closed),
        ];
        let sums: Vec<&dyn std::fmt::Display> = sums
            .into_iter()
            .map(|n| n as &dyn std::fmt::Display)
            .collect();
        out.push(
            div()
                .child(tw("query_window.sums", &sums))
                .into_any_element(),
        );
        for q in all.iter().rev().take(3) {
            let about = [&q.id, &q.source, &q.language, &q.asked_by, &q.asked_on];
            let about: Vec<String> = about
                .into_iter()
                .filter(|a| !a.is_empty())
                .map(|a| a.replace('\n', " "))
                .collect();
            let answers = q.answers.iter().map(|(_, a)| a.clone());
            out.push(
                div()
                    .pt_2()
                    .child(
                        div()
                            .truncate()
                            .text_color(look.text2)
                            .child(about.join(" · ")),
                    )
                    .child(q.question.clone())
                    .children(answers.map(|a| div().pl_2().text_color(look.text2).child(a)))
                    .into_any_element(),
            );
        }
        out
    }

    // ------------------------------------------------------------------ the end

    fn finish_query_window(&mut self, cx: &mut Context<Self>) {
        let Some(setup) = self.query_setup.take() else {
            return;
        };
        let Some(file) = setup.file.clone() else {
            return;
        };
        let library = self.library();
        if setup.is_common() {
            let done = library.set_query_format(&setup.format);
            if self.tell(done, cx).is_none() {
                self.query_setup = Some(setup);
                return;
            }
        }
        let own = (!setup.is_common()).then(|| setup.format.clone());
        match &setup.of {
            For::Project => {
                let Some(o) = &mut self.open else {
                    return;
                };
                let sheet = QuerySheet {
                    file: beside(o.work.path(), &file),
                    own,
                };
                // another sheet has other queries: nothing in it is news
                let same = o
                    .queries
                    .sheet
                    .as_ref()
                    .is_some_and(|s| s.file == sheet.file);
                let done = o.work.set_query_sheet(Some(&sheet), same);
                self.tell(done, cx);
                self.show_queries(cx);
                self.load_queries(cx);
            }
            For::New => {
                let sheet = QuerySheet {
                    file: file.to_string_lossy().into_owned(),
                    own,
                };
                self.set_new_query_sheet(Some(sheet));
            }
            For::Template(name) => {
                let sheet = QuerySheet {
                    file: if setup.same_file {
                        file.to_string_lossy().into_owned()
                    } else {
                        String::new()
                    },
                    own,
                };
                let done = library.templates().and_then(|all| {
                    let Some(mut template) = all.into_iter().find(|t| t.name == *name) else {
                        return Ok(());
                    };
                    template.queries = Some(sheet);
                    library.save_template(&template)
                });
                self.tell(done, cx);
                self.renew_templates(cx);
            }
        }
        self.say(t("query_window.saved"), cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{For, Format, Grid, Part, SetUp};

    #[test]
    fn no_format_takes_the_place_of_another_by_itself() {
        let other = Format {
            new: "Open".into(),
            ..Format::default()
        };
        let common = |of: For, had: Option<Format>| {
            let setup = SetUp {
                of,
                part: Part::Sheet,
                file: None,
                grid: Grid::default(),
                sheet: 0,
                heading: None,
                format: Format::default(),
                common: None,
                had,
                same_file: false,
            };
            setup.is_common()
        };
        assert!(common(For::Project, None));
        assert!(common(For::Project, Some(Format::default())));
        assert!(!common(For::Project, Some(other)));
        assert!(!common(For::Template("Zed".into()), None));
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The window that asks where the screenshots are and how they find their segments.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui_kit::{
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        radio::{Radio, RadioGroup},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Result,
    formats::{
        pictures::Pictures,
        table::{Grid, Sheet},
    },
    queries::{Column, Field, Format, open_with_pictures},
    screenshots::{Folder, KnownTexts, Rules, Screenshots, guess},
};

use crate::{
    editor::Editor,
    querywindow::{For, choices, field_name, line},
    terms::file_name,
    texts::{t, tw},
};

/// How many cells of a column are shown.
const CELLS: usize = 4;

/// What is being chosen.
pub struct ShotSetUp {
    of: For,
    folder: Option<PathBuf>,
    /// What the folder has; `None`: it is being looked at.
    found: Option<std::result::Result<Arc<Folder>, String>>,
    /// Another one for each folder that is looked at.
    number: u64,
    list: Option<PathBuf>,
    grid: Grid,
    pictures: Pictures,
    sheet: usize,
    heading: Option<usize>,
    rules: Rules,
    /// For all projects, and not only for this one or those of the template. `None`: nobody has said it yet.
    common: Option<bool>,
    /// The rules that all projects have already.
    had: Option<Rules>,
    /// The template's projects have the same folder and list.
    same_places: bool,
    known: Arc<KnownTexts>,
}

impl ShotSetUp {
    fn is_common(&self) -> bool {
        self.common.unwrap_or_else(|| {
            let same = self.had.as_ref().is_none_or(|h| *h == self.rules);
            same && !matches!(self.of, For::Template(_))
        })
    }

    fn sheet(&self) -> Option<&Sheet> {
        self.grid.sheets.get(self.sheet)
    }

    fn format(&self) -> Option<&Format> {
        self.rules.list.as_ref().filter(|_| self.list.is_some())
    }

    fn is_ready(&self) -> bool {
        self.format().is_none_or(Format::is_enough_for_list)
    }

    /// Takes a list; columns that were said before stay if the file has them.
    fn take(&mut self, file: PathBuf, (grid, pictures): (Grid, Pictures)) {
        self.list = Some(file);
        self.grid = grid;
        self.pictures = pictures;
        let had = self.rules.list.clone();
        if let Some(had) = had.filter(Format::is_enough_for_list)
            && !had.read_list(&self.grid, &self.pictures).is_empty()
        {
            let fits = |s: &Sheet| {
                let headings = Format::heading_row(s).and_then(|h| s.rows.get(h));
                let cells = headings.into_iter().flat_map(|r| &r.cells);
                let names: Vec<&str> = cells.filter_map(|c| c.value.as_deref()).collect();
                let mut used = had.columns.iter().filter(|c| c.field != Field::Ignore);
                used.all(|c| names.iter().any(|n| n.trim() == c.heading))
            };
            self.sheet = self.grid.sheets.iter().position(fits).unwrap_or(0);
            self.heading = self.sheet().and_then(Format::heading_row);
            return;
        }
        // the sheet with the most rows that have one
        let empty = Folder::default();
        let folder = self.folder_found().unwrap_or(&empty);
        let score = |s: &Sheet| {
            let format = guess(s, Format::heading_row(s), &self.known, folder);
            let one = Grid {
                sheets: vec![s.clone()],
            };
            format.read_list(&one, &self.pictures).len()
        };
        let all = self.grid.sheets.iter().enumerate();
        self.sheet = all
            .filter(|(_, s)| !s.hidden)
            .max_by_key(|(i, s)| (score(s), std::cmp::Reverse(*i)))
            .map_or(0, |(i, _)| i);
        self.heading = self.sheet().and_then(Format::heading_row);
        self.guess();
    }

    fn folder_found(&self) -> Option<&Folder> {
        self.found.as_ref()?.as_ref().ok().map(|f| &**f)
    }

    fn guess(&mut self) {
        let empty = Folder::default();
        let folder = self.folder_found().unwrap_or(&empty);
        let new = self.sheet().map(|sheet| {
            let mut format = guess(sheet, self.heading, &self.known, folder);
            if !format.headings {
                format.sheets = vec![sheet.name.clone()];
            }
            format
        });
        self.rules.list = new;
    }

    fn set_field(&mut self, column: usize, field: Field) {
        let Some(format) = &mut self.rules.list else {
            return;
        };
        if !matches!(field, Field::Screenshot | Field::Ignore) {
            for c in format.columns.iter_mut().filter(|c| c.field == field) {
                c.field = Field::Ignore;
            }
        }
        if let Some(c) = format.columns.get_mut(column) {
            c.field = field;
        }
    }

    fn cells(&self, column: &Column) -> String {
        let first = self.heading.map_or(0, |h| h + 1);
        let rows = self
            .sheet()
            .into_iter()
            .flat_map(|s| s.rows.iter().skip(first));
        let values = rows.filter_map(|r| {
            let cell = r.cells.iter().find(|c| c.column == column.index)?;
            let value = cell.value.as_deref()?.trim();
            (!value.is_empty()).then(|| value.replace('\n', " "))
        });
        values.take(CELLS).collect::<Vec<_>>().join("  |  ")
    }
}

/// How a place is said in a project: from the folder of the project if it is in it.
pub fn near(project: &Path, place: &Path) -> String {
    let inside = project.parent().and_then(|p| place.strip_prefix(p).ok());
    match inside {
        Some(inside) if !inside.as_os_str().is_empty() => {
            let parts = inside.iter().map(|p| p.to_string_lossy());
            parts.collect::<Vec<_>>().join("/")
        }
        _ => place.to_string_lossy().into_owned(),
    }
}

pub struct ShotSetUpWindow {
    editor: WeakEntity<Editor>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl ShotSetUpWindow {
    fn new(editor: &Entity<Editor>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        // what was chosen goes with the window
        let left = editor.downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            left.update(cx, |editor, _| editor.shot_setup = None).ok();
            true
        });
        Self {
            editor: editor.downgrade(),
            focus,
            _subscriptions: [
                cx.observe_in(editor, window, |_, editor, window, cx| {
                    if editor.read(cx).shot_setup.is_none() {
                        window.remove_window();
                    }
                    cx.notify();
                }),
                cx.observe_release_in(editor, window, |_, _, window, _| window.remove_window()),
            ],
        }
    }
}

impl Render for ShotSetUpWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(editor) = self.editor.upgrade() else {
            return div().into_any_element();
        };
        let parts = editor.update(cx, |editor, cx| {
            let setup = editor.shot_setup.as_ref()?;
            Some((
                editor.look,
                editor.shot_setup_form(setup, cx),
                editor.shot_setup_buttons(setup, cx),
                editor.note(cx).map(IntoElement::into_any_element),
            ))
        });
        let Some((look, form, buttons, note)) = parts else {
            return div().into_any_element();
        };
        div()
            .key_context("ShotSetUpWindow")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" {
                    this.editor
                        .update(cx, |editor, cx| {
                            editor.shot_setup = None;
                            cx.notify();
                        })
                        .ok();
                }
            }))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(look.editor)
            .text_color(look.text)
            .text_size(px(12.))
            .child(
                div()
                    .id("shot-set-up")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_5()
                    .pt_2()
                    .pb_4()
                    .children(form),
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

impl Editor {
    pub fn open_shot_setup(&mut self, of: For, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(of, For::Project) && !self.may_set(cx) {
            return;
        }
        let library = self.library();
        let had = library.screenshot_rules();
        let (said, project) = match &of {
            For::Project => {
                let Some(o) = &self.open else {
                    return;
                };
                (o.screens.said.clone(), Some(o.work.path().to_owned()))
            }
            For::New => (self.new_screenshots().cloned(), None),
            For::Template(name) => {
                let all = library.templates();
                let Some(all) = self.tell(all, cx) else {
                    return;
                };
                let found = all.into_iter().find(|t| t.name == *name);
                (found.and_then(|t| t.screenshots), None)
            }
        };
        let place = |said: Option<&String>| {
            let said = said.filter(|s| !s.is_empty())?;
            let project = project.clone().unwrap_or_default();
            Some(self.on_this_computer(&project, said))
        };
        let folder = place(said.as_ref().map(|s| &s.folder));
        let list = place(said.as_ref().map(|s| &s.list));
        let own = said.as_ref().and_then(|s| s.own.clone());
        let known = match (&of, &self.open) {
            (For::Project, Some(o)) => o.work.known_texts().unwrap_or_default(),
            _ => KnownTexts::default(),
        };
        let mut setup = ShotSetUp {
            of,
            folder: None,
            found: None,
            number: 0,
            list: None,
            grid: Grid::default(),
            pictures: Pictures::default(),
            sheet: 0,
            heading: None,
            common: own.is_some().then_some(false),
            rules: own.or_else(|| had.clone()).unwrap_or_default(),
            had,
            same_places: folder.is_some() || list.is_some(),
            known: Arc::new(known),
        };
        if let Some(list) = list
            && let Ok(read) = open_with_pictures(&list)
        {
            setup.take(list, read);
        }
        self.shot_setup = Some(setup);
        if let Some(folder) = folder {
            self.look_at_folder(folder, cx);
        }
        self.show_shot_setup(window, cx);
        cx.notify();
    }

    fn show_shot_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(there) = self.shot_setup_window {
            let shown = there.update(cx, |_, window, _| window.activate_window());
            if shown.is_ok() {
                return;
            }
        }
        let editor = cx.entity();
        let size = size(px(860.), px(720.));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                window.display(cx).map(|d| d.id()),
                size,
                cx,
            ))),
            window_min_size: Some(self::size(px(620.), px(420.))),
            titlebar: Some(TitlebarOptions {
                title: Some(t("side.screenshots").into()),
                ..TitlebarOptions::default()
            }),
            ..WindowOptions::default()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| ShotSetUpWindow::new(&editor, window, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = opened.await;
            this.update(cx, |this, cx| match opened {
                Ok((window, _)) => this.shot_setup_window = Some(window),
                Err(e) => this.say_bad(e.to_string(), cx),
            })
            .ok();
        })
        .detach();
    }

    fn change_shots(&mut self, change: impl FnOnce(&mut ShotSetUp), cx: &mut Context<Self>) {
        if let Some(setup) = &mut self.shot_setup {
            change(setup);
        }
        cx.notify();
    }

    /// Looks through a folder in the background: one of a cloud may take its time.
    fn look_at_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        let Some(setup) = &mut self.shot_setup else {
            return;
        };
        setup.folder = Some(folder.clone());
        setup.found = None;
        setup.number += 1;
        let number = setup.number;
        let read = cx
            .background_executor()
            .spawn(async move { Folder::read(&folder) });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |this, cx| {
                this.change_shots(
                    |s| {
                        if s.number == number {
                            s.found = Some(read.map(Arc::new).map_err(|e| e.to_string()));
                        }
                    },
                    cx,
                );
            })
            .ok();
        })
        .detach();
    }

    fn shot_setup_form(&self, setup: &ShotSetUp, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let mut out = vec![
            self.heading(t("shots.folder")).into_any_element(),
            self.hint(t("shots.folder.help")).pb_2().into_any_element(),
        ];
        if self.is_copy() && matches!(setup.of, For::Project) {
            let help = self.hint(t("away.shared_file"));
            out.push(help.pb_2().into_any_element());
        }
        let name = setup.folder.as_ref().map(|f| f.display().to_string());
        out.push(line(
            look,
            t("shots.folder"),
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_wrap()
                .gap_2()
                .items_center()
                .children(name)
                .child(
                    Button::new("shot-folder")
                        .small()
                        .label(t("shots.folder.choose"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.ask_folder(
                                t("shots.folder.choose"),
                                |this, folder, _, cx| this.look_at_folder(folder, cx),
                                window,
                                cx,
                            );
                        })),
                )
                .when(setup.folder.is_some(), |d| {
                    d.child(
                        Button::new("shot-no-folder")
                            .small()
                            .ghost()
                            .label(t("shots.remove"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.change_shots(
                                    |s| {
                                        s.folder = None;
                                        s.found = None;
                                        s.number += 1;
                                    },
                                    cx,
                                );
                            })),
                    )
                }),
        ));
        if setup.folder.is_some() {
            let said = match &setup.found {
                None => (t("shots.looking"), look.text3),
                Some(Err(e)) => (e.clone(), look.error),
                Some(Ok(folder)) => {
                    let n = folder.files().len();
                    let ids = setup.known.ids.iter().map(String::as_str);
                    let of = folder.by_ids(ids).len();
                    let text = if matches!(setup.of, For::Project) {
                        tw("shots.folder.found", &[&n, &of])
                    } else {
                        tw("shots.folder.count", &[&n])
                    };
                    (text, look.text2)
                }
            };
            let (text, colour) = said;
            out.push(line(
                look,
                String::new(),
                div().text_color(colour).child(text),
            ));
        }
        out.push(line(
            look,
            String::new(),
            Checkbox::new("shots-by-name")
                .label(t("shots.by_name"))
                .checked(setup.rules.by_name)
                .on_change(cx.listener(|this, on: &bool, _, cx| {
                    let on = *on;
                    this.change_shots(|s| s.rules.by_name = on, cx);
                })),
        ));
        out.push(self.hint(t("shots.by_name.help")).into_any_element());

        self.shot_list_form(setup, &mut out, cx);

        out.push(self.heading(t("shots.documents")).into_any_element());
        out.push(
            Checkbox::new("shots-documents")
                .label(t("shots.documents.yes"))
                .checked(setup.rules.documents)
                .on_change(cx.listener(|this, on: &bool, _, cx| {
                    let on = *on;
                    this.change_shots(|s| s.rules.documents = on, cx);
                }))
                .into_any_element(),
        );
        out.push(self.hint(t("shots.documents.help")).into_any_element());

        self.shot_projects_form(setup, &mut out, cx);
        out
    }

    /// The table that says which screenshot belongs to what.
    fn shot_list_form(&self, setup: &ShotSetUp, out: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let look = self.look;
        out.push(self.heading(t("shots.list")).into_any_element());
        out.push(self.hint(t("shots.list.help")).pb_2().into_any_element());
        out.push(line(
            look,
            t("query_window.file"),
            div()
                .flex()
                .gap_2()
                .items_center()
                .children(setup.list.as_deref().map(file_name))
                .child(
                    Button::new("shot-list")
                        .small()
                        .label(t("query_window.file.choose"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.choose_shot_list(window, cx);
                        })),
                )
                .when(setup.list.is_some(), |d| {
                    d.child(
                        Button::new("shot-no-list")
                            .small()
                            .ghost()
                            .label(t("shots.remove"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.change_shots(
                                    |s| {
                                        s.list = None;
                                        s.grid = Grid::default();
                                    },
                                    cx,
                                );
                            })),
                    )
                }),
        ));
        let (Some(format), Some(sheet)) = (setup.format(), setup.sheet()) else {
            return;
        };
        if setup.grid.sheets.len() > 1 {
            let tabs = setup.grid.sheets.iter().enumerate();
            let tabs = tabs.map(|(i, s)| (i, s.name.clone())).collect();
            let set = |this: &mut Self, i: usize, cx: &mut Context<Self>| {
                this.change_shots(
                    |s| {
                        s.sheet = i;
                        s.heading = s.sheet().and_then(Format::heading_row);
                        s.guess();
                    },
                    cx,
                );
            };
            let choose = choices("shot-tab", tabs, &setup.sheet, set, cx);
            out.push(line(look, t("query_window.like"), choose));
        }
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
        let set = |this: &mut Self, row: Option<usize>, cx: &mut Context<Self>| {
            this.change_shots(
                |s| {
                    s.heading = row;
                    s.guess();
                },
                cx,
            );
        };
        let choose = choices("shot-headings", rows, &setup.heading, set, cx);
        out.push(line(look, t("query_window.headings"), choose));

        let fields = [
            Field::Ignore,
            Field::Id,
            Field::Source,
            Field::File,
            Field::Screenshot,
        ];
        let fields: Vec<(Field, String)> = fields.iter().map(|f| (*f, field_name(*f))).collect();
        for (i, column) in format.columns.iter().enumerate() {
            let quiet = column.field == Field::Ignore;
            let set = move |this: &mut Self, field: Field, cx: &mut Context<Self>| {
                this.change_shots(|s| s.set_field(i, field), cx);
            };
            let choose = choices(("shot-column", i), fields.clone(), &column.field, set, cx);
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
                            .child(setup.cells(column)),
                    )
                    .into_any_element(),
            );
        }
        let (text, colour) = if format.is_enough_for_list() {
            let listed = format.read_list(&setup.grid, &setup.pictures);
            let n: usize = listed.iter().map(|l| l.pictures.len()).sum();
            let text = tw("shots.list.found", &[&listed.len(), &n]);
            (text, if n == 0 { look.warning } else { look.text2 })
        } else {
            (t("shots.list.missing"), look.error)
        };
        out.push(
            div()
                .pt_2()
                .text_color(colour)
                .child(text)
                .into_any_element(),
        );
    }

    fn choose_shot_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_files(
            t("query_window.file.choose"),
            false,
            |this, files, _, cx| {
                let Some(file) = files.into_iter().next() else {
                    return;
                };
                let read = open_with_pictures(&file);
                if let Some(read) = this.tell(read, cx) {
                    this.change_shots(|s| s.take(file, read), cx);
                }
            },
            window,
            cx,
        );
    }

    fn shot_projects_form(
        &self,
        setup: &ShotSetUp,
        out: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
        let look = self.look;
        out.push(self.heading(t("shots.for")).into_any_element());
        let own = match &setup.of {
            For::Project | For::New => t("query_window.for.project"),
            For::Template(name) => tw("query_window.for.template", &[name]),
        };
        let this = cx.entity().downgrade();
        out.push(
            RadioGroup::vertical("shots-for")
                .child(Radio::new("shots-for-all").label(t("shots.for.all")))
                .child(Radio::new("shots-for-own").label(own))
                .selected_index(Some(usize::from(!setup.is_common())))
                .on_change(move |i, _, cx| {
                    let common = *i == 0;
                    this.update(cx, |this, cx| {
                        this.change_shots(|s| s.common = Some(common), cx);
                    })
                    .ok();
                })
                .into_any_element(),
        );
        out.push(self.hint(t("shots.for.help")).pt_1().into_any_element());
        if setup.is_common() && setup.had.as_ref().is_some_and(|h| *h != setup.rules) {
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
                        Checkbox::new("shots-same")
                            .label(t("shots.same_places"))
                            .checked(setup.same_places)
                            .on_change(cx.listener(|this, on: &bool, _, cx| {
                                let on = *on;
                                this.change_shots(|s| s.same_places = on, cx);
                            })),
                    )
                    .into_any_element(),
            );
        }
    }

    fn shot_setup_buttons(&self, setup: &ShotSetUp, cx: &mut Context<Self>) -> Vec<AnyElement> {
        vec![
            Button::new("shots-done")
                .primary()
                .label(t("query_window.done"))
                .disabled(!setup.is_ready())
                .on_click(cx.listener(|this, _, _, cx| this.finish_shot_setup(true, cx)))
                .into_any_element(),
            Button::new("shots-none")
                .label(t("shots.no_screenshots"))
                .on_click(cx.listener(|this, _, _, cx| this.finish_shot_setup(false, cx)))
                .into_any_element(),
            div().flex_1().into_any_element(),
            Button::new("shots-cancel")
                .ghost()
                .label(t("new.cancel"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.shot_setup = None;
                    cx.notify();
                }))
                .into_any_element(),
        ]
    }

    /// Uses what was chosen; or, if not `some`, there are no screenshots.
    fn finish_shot_setup(&mut self, some: bool, cx: &mut Context<Self>) {
        let Some(mut setup) = self.shot_setup.take() else {
            return;
        };
        if setup.list.is_none() {
            // what all projects have about lists is not lost because this one has none
            setup.rules.list = setup.had.as_ref().and_then(|h| h.list.clone());
        }
        let library = self.library();
        if some && setup.is_common() {
            let done = library.set_screenshot_rules(&setup.rules);
            if self.tell(done, cx).is_none() {
                self.shot_setup = Some(setup);
                return;
            }
        }
        let own = (!setup.is_common()).then(|| setup.rules.clone());
        let place = |p: &Option<PathBuf>| {
            let p = p.as_ref().map(|p| p.to_string_lossy().into_owned());
            p.unwrap_or_default()
        };
        let mut said = Screenshots {
            folder: place(&setup.folder),
            list: place(&setup.list),
            own,
        };
        let done: Result<()> = match &setup.of {
            For::Project => {
                let Some(o) = &mut self.open else {
                    return;
                };
                let path = o.work.path().to_owned();
                let near =
                    |p: &Option<PathBuf>| p.as_ref().map(|p| near(&path, p)).unwrap_or_default();
                said.folder = near(&setup.folder);
                said.list = near(&setup.list);
                if o.work.away().is_some() {
                    // the others have another library
                    said.own = Some(setup.rules.clone());
                }
                if !some {
                    // nor those that would be found by themselves
                    said = Screenshots {
                        own: Some(Rules {
                            by_name: false,
                            documents: false,
                            list: None,
                        }),
                        ..Screenshots::default()
                    };
                }
                let done = o.work.set_screenshots(Some(&said));
                if some {
                    self.settings.screenshots = Some(true);
                    self.settings.side = true;
                    self.show_found_pane(Some(crate::layout::Pane::Screenshots), cx);
                    self.save_settings(cx);
                }
                self.load_screenshots(cx);
                done
            }
            For::New => {
                self.set_new_screenshots(some.then_some(said));
                Ok(())
            }
            For::Template(name) => {
                if !setup.same_places {
                    said.folder.clear();
                    said.list.clear();
                }
                let done = library.templates().and_then(|all| {
                    let Some(mut template) = all.into_iter().find(|t| t.name == *name) else {
                        return Ok(());
                    };
                    template.screenshots = some.then_some(said);
                    library.save_template(&template)
                });
                self.renew_templates(cx);
                done
            }
        };
        if self.tell(done, cx).is_some() && some {
            self.say(t("shots.saved"), cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Path, near};

    #[test]
    fn places_near_a_project() {
        let project = Path::new("/work/zed/zed.omegaq");
        for (place, said) in [
            ("/work/zed/shots", "shots"),
            ("/work/zed/in/list.xlsx", "in/list.xlsx"),
            ("/work/zed", "/work/zed"),
            ("/cloud/shots", "/cloud/shots"),
        ] {
            assert_eq!(near(project, Path::new(place)), said);
        }
    }
}

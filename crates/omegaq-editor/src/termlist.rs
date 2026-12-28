// SPDX-License-Identifier: GPL-3.0-or-later
//! A term list of another program: what each of its columns is, and what its entries would do to a term base.

use std::path::{Path, PathBuf};

use gpui_kit::{
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Error, Language,
    formats::table::{Grid, letters},
    library::{Deed, Resource},
    terms::{
        Base, By,
        import::{Change, Columns, Field, Rules, counts, open_list, plan},
    },
};

use crate::{
    editor::{Editor, Page},
    terms::{file_name, now},
    texts::{language, t, tw},
};

/// How many rows are shown of each column.
const ROWS: usize = 5;

/// Where the entries go.
pub enum To {
    Library(Box<Resource>),
    /// A term base that the open project gets.
    New(PathBuf),
}

pub struct TermList {
    file: PathBuf,
    grid: Grid,
    sheet: usize,
    columns: Columns,
    rules: Rules,
    languages: [Language; 2],
    to: To,
    base: Base,
    plan: Vec<Change>,
    /// Rows without a term in one of the languages.
    none: usize,
    /// Lists that come after this one.
    more: Vec<PathBuf>,
}

impl TermList {
    fn open(
        file: &Path,
        languages: [Language; 2],
        to: To,
        more: Vec<PathBuf>,
    ) -> Result<Self, Error> {
        let grid = open_list(file)?;
        let [from, into] = &languages;
        let base = match &to {
            To::Library(r) => Base::open(&r.path, from, into)?,
            To::New(path) => Base::unwritten(path, from, into)?,
        };
        // the sheet that has the most
        let rows = |i: &usize| grid.sheets[*i].rows.len();
        let sheet = (0..grid.sheets.len()).rev().max_by_key(rows).unwrap_or(0);
        let mut out = Self {
            file: file.to_owned(),
            grid,
            sheet,
            columns: Columns::default(),
            rules: Rules::default(),
            languages,
            to,
            base,
            plan: Vec::new(),
            none: 0,
            more,
        };
        out.guess();
        Ok(out)
    }

    fn guess(&mut self) {
        let [from, to] = &self.languages;
        if let Some(sheet) = self.grid.sheets.get(self.sheet) {
            self.columns = Columns::guess(sheet, from.code(), to.code());
        }
        self.count();
    }

    fn count(&mut self) {
        self.plan.clear();
        self.none = 0;
        let [from, to] = &self.languages;
        if let Some(sheet) = self.grid.sheets.get(self.sheet)
            && self.columns.is_enough()
        {
            let (entries, none) = self.columns.entries(sheet, [from, to]);
            self.plan = plan(&self.base, &entries, self.rules);
            self.none = none;
        }
    }

    /// There is one column with the ID; of the others there may be more: synonyms, several notes.
    fn set(&mut self, column: usize, field: Field) {
        if field == Field::Id {
            for f in &mut self.columns.fields {
                if *f == Field::Id {
                    *f = Field::Ignore;
                }
            }
        }
        if let Some(f) = self.columns.fields.get_mut(column) {
            *f = field;
        }
        self.count();
    }

    /// What would happen, in words.
    fn told(&self) -> String {
        if !self.columns.is_enough() {
            return t("termlist.no_terms");
        }
        let [new, updated, replaced, same] = counts(&self.plan);
        let mut out = Vec::new();
        for (key, n) in [
            ("termlist.new", new),
            ("termlist.updated", updated),
            ("termlist.replaced", replaced),
            ("termlist.same", same),
            ("termlist.none", self.none),
        ] {
            if n > 0 {
                out.push(tw(key, &[&n]));
            }
        }
        if out.is_empty() {
            return t("termlist.empty");
        }
        out.join(" · ")
    }

    fn changes(&self) -> usize {
        counts(&self.plan)[..3].iter().sum()
    }

    fn write(&mut self, person: &str) -> Result<usize, Error> {
        if let To::New(path) = &self.to {
            Base::create(path)?;
            let [from, to] = &self.languages;
            self.base = Base::open(path, from, to)?;
        }
        let at = now();
        self.base.apply(&self.plan, By { person, at: &at })?;
        Ok(self.changes())
    }
}

impl Editor {
    /// Shows the columns of term lists, one after the other.
    pub fn begin_term_lists(
        &mut self,
        mut files: Vec<PathBuf>,
        languages: [Language; 2],
        to: To,
        cx: &mut Context<Self>,
    ) {
        if files.is_empty() {
            return;
        }
        let file = files.remove(0);
        let list = TermList::open(&file, languages, to, files);
        if let Some(list) = self.tell(list, cx) {
            self.term_list = Some(list);
            self.page = Page::TermList;
        }
        cx.notify();
    }

    /// The path of a new term base for a list: beside the project, with the name of the list.
    pub fn base_for_list(folder: &Path, list: &Path) -> PathBuf {
        let name = list.file_stem().unwrap_or_default().to_string_lossy();
        let mut path = folder.join(format!("{name}.tsv"));
        let mut n = 2;
        while path.exists() {
            path = folder.join(format!("{name}-{n}.tsv"));
            n += 1;
        }
        path
    }

    fn write_term_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let person = self.settings.person();
        let library = self.library();
        let Some(list) = &mut self.term_list else {
            return;
        };
        let kept = match &list.to {
            // so that it can be taken back
            To::Library(r) => library.keep(r).map(|_| ()),
            To::New(_) => Ok(()),
        };
        let done = kept.and_then(|()| list.write(&person));
        let Some(n) = self.tell(done, cx) else {
            return;
        };
        let Some(list) = self.term_list.take() else {
            return;
        };
        let name = file_name(&list.file);
        match list.to {
            To::Library(r) => {
                let done = library.note(&r, Deed::Added, &person, Some(n), &name);
                self.tell(done, cx);
                if list.more.is_empty() {
                    self.back_from_list(Some(*r), window, cx);
                } else {
                    self.begin_term_lists(list.more, list.languages, To::Library(r), cx);
                }
            }
            To::New(path) => {
                if let Some(o) = &mut self.open {
                    let writes = o.work.terms_to().is_none();
                    let done = o.work.attach_terms(&path, writes);
                    self.tell(done, cx);
                }
                self.enter_page(Page::Terms, window, cx);
            }
        }
        self.say(tw("bases.added", &[&name, &n]), cx);
        self.load_terms(cx);
    }

    /// Back to where the list came from, without its entries.
    pub fn leave_term_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.term_list.take().map(|l| l.to) {
            Some(To::New(_)) => self.enter_page(Page::Terms, window, cx),
            Some(To::Library(r)) => self.back_from_list(Some(*r), window, cx),
            None => self.back_from_list(None, window, cx),
        }
    }

    fn change_list(&mut self, change: impl FnOnce(&mut TermList), cx: &mut Context<Self>) {
        if let Some(list) = &mut self.term_list {
            change(list);
        }
        cx.notify();
    }

    pub fn term_list_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(list) = &self.term_list else {
            return div().into_any_element();
        };
        let look = self.look;
        let mut parts: Vec<AnyElement> = Vec::new();
        if list.grid.sheets.len() > 1 {
            parts.push(self.sheet_of_list(list, cx));
        }
        let headings = list.columns.first_row;
        parts.push(
            Checkbox::new("list-headings")
                .label(t("read.headings"))
                .checked(headings)
                .on_change(cx.listener(|this, on: &bool, _, cx| {
                    let on = *on;
                    this.change_list(
                        |l| {
                            l.columns.first_row = on;
                            l.count();
                        },
                        cx,
                    );
                }))
                .into_any_element(),
        );
        parts.push(div().h_2().into_any_element());
        let rows = list.grid.sheets.get(list.sheet);
        let rows = rows.map(|s| s.first_rows(ROWS + 1)).unwrap_or_default();
        for (c, field) in list.columns.fields.iter().enumerate() {
            let cell = |r: &Vec<&str>| r.get(c).map(|s| s.trim().to_owned()).unwrap_or_default();
            let heading = rows.first().filter(|_| headings).map(cell);
            let cells = rows.iter().skip(usize::from(headings)).take(ROWS).map(cell);
            let cells: Vec<String> = cells.filter(|c| !c.is_empty()).collect();
            let name = letters(u32::try_from(c).unwrap_or_default());
            let name = match heading.filter(|h| !h.is_empty()) {
                Some(h) => format!("{name} · {h}"),
                None => name,
            };
            let quiet = *field == Field::Ignore;
            parts.push(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .py(px(4.))
                    .border_b_1()
                    .border_color(look.border)
                    .child(
                        div()
                            .w(px(190.))
                            .flex_none()
                            .truncate()
                            .when(quiet, |d| d.text_color(look.text3))
                            .child(name.clone()),
                    )
                    .child(
                        div()
                            .w(px(190.))
                            .flex_none()
                            .child(self.field_of_list(c, *field, &name, list, cx)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(look.text2)
                            .child(cells.join("  |  ")),
                    )
                    .into_any_element(),
            );
        }
        let known = matches!(list.to, To::Library(_));
        if known {
            parts.push(self.heading(t("termlist.known")).into_any_element());
        }
        for (id, on, set) in [
            (
                "termlist.replace",
                list.rules.replace,
                (|r, on| r.replace = on) as fn(&mut Rules, bool),
            ),
            ("termlist.keep", list.rules.keep, |r, on| r.keep = on),
        ]
        .into_iter()
        .filter(|_| known)
        {
            parts.push(
                Checkbox::new(id)
                    .label(t(id))
                    .checked(on)
                    .on_change(cx.listener(move |this, on: &bool, _, cx| {
                        let on = *on;
                        this.change_list(
                            |l| {
                                set(&mut l.rules, on);
                                l.count();
                            },
                            cx,
                        );
                    }))
                    .into_any_element(),
            );
        }
        let bad = !list.columns.is_enough();
        parts.push(
            div()
                .id("list-told")
                .pt_3()
                .role(gpui_kit::Role::Status)
                .when(bad, |d| d.text_color(look.error_text))
                .child(list.told())
                .into_any_element(),
        );
        parts.push(
            div()
                .pt_3()
                .flex()
                .gap_2()
                .child(
                    Button::new("list-write")
                        .primary()
                        .label(tw("termlist.write", &[&list.changes()]))
                        .disabled(list.changes() == 0)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.write_term_list(window, cx)),
                        ),
                )
                .child(
                    Button::new("list-cancel")
                        .label(t("entry.cancel"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.leave_term_list(window, cx)),
                        ),
                )
                .into_any_element(),
        );
        let to = match &list.to {
            To::Library(r) => tw("termlist.to", &[&r.name]),
            To::New(path) => tw("termlist.to.new", &[&file_name(path)]),
        };
        let title = tw("termlist.title", &[&file_name(&list.file)]);
        self.framed_page(title, to, parts, cx).into_any_element()
    }

    fn sheet_of_list(&self, list: &TermList, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity().downgrade();
        let names: Vec<String> = list.grid.sheets.iter().map(|s| s.name.clone()).collect();
        let at = list.sheet;
        let button = Button::new("list-sheet")
            .small()
            .label(names.get(at).cloned().unwrap_or_default())
            .accessibility_label(t("termlist.sheet"))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu: PopupMenu, _, _| {
                for (i, name) in names.iter().enumerate() {
                    let this = this.clone();
                    let item = PopupMenuItem::new(name.clone()).checked(i == at);
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| {
                            this.change_list(
                                |l| {
                                    l.sheet = i;
                                    l.guess();
                                },
                                cx,
                            );
                        })
                        .ok();
                    }));
                }
                menu.scrollable(true).max_h(px(360.))
            });
        div()
            .pb_2()
            .flex()
            .items_center()
            .gap_2()
            .child(t("termlist.sheet"))
            .child(button)
            .into_any_element()
    }

    fn field_of_list(
        &self,
        column: usize,
        now: Field,
        name: &str,
        list: &TermList,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let this = cx.entity().downgrade();
        let both = [0, 1].map(|i| language(list.languages[i].code()));
        let said = move |f: Field| match f {
            Field::Source | Field::SourceDefinition => tw(f.key(), &[&both[0]]),
            Field::Target | Field::TargetDefinition => tw(f.key(), &[&both[1]]),
            f => t(f.key()),
        };
        let label = said(now);
        Button::new(("list-field", column))
            .small()
            .label(label.clone())
            .accessibility_label(format!("{name}: {label}"))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu: PopupMenu, _, _| {
                for f in Field::ALL {
                    let this = this.clone();
                    let item = PopupMenuItem::new(said(f)).checked(f == now);
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| this.change_list(|l| l.set(column, f), cx))
                            .ok();
                    }));
                }
                menu.scrollable(true).max_h(px(420.))
            })
            .into_any_element()
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! How a file is read before it goes in a project: what each column of a table is, or each field of a JSON or XML file.

use std::rc::Rc;

use gpui_kit::{
    component::{
        Sizable as _,
        button::Button,
        checkbox::Checkbox,
        menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Language, Result,
    formats::{
        FieldList, Format, Options,
        fields::{Fields, Role as FieldRole},
        read_file,
        table::{Column, Role, SheetColumns, Table, letters},
    },
};

use crate::{
    editor::Editor,
    pages::Coming,
    texts::{language, t, tw},
};

/// More sheets, columns or fields than these are not shown: nobody would look at them.
const MOST: usize = 60;

/// A sheet as it is shown: its name, whether it is hidden, and the cells of its first rows, by column.
struct Sample {
    name: String,
    hidden: bool,
    columns: Vec<String>,
}

/// The settings of one of the files that are coming.
pub struct Reading {
    /// Its place in [`Coming::files`].
    pub file: usize,
    format: Format,
    /// As the file is read now, with all that is guessed.
    options: Options,
    targets: Vec<Language>,
    sheets: Vec<Sample>,
    /// What the columns seem to be, for a file that is read as a document.
    guess: Option<Table>,
    fields: Option<FieldList>,
}

/// Whether there is something to choose about a file.
pub fn has_settings(format: Format) -> bool {
    matches!(
        format,
        Format::Excel
            | Format::Csv
            | Format::Json
            | Format::Xml
            | Format::Text
            | Format::Html
            | Format::Properties
    )
}

/// The encodings to choose from, for files that do not say theirs.
const ENCODINGS: [&str; 14] = [
    "UTF-8",
    "windows-1252",
    "windows-1250",
    "windows-1251",
    "windows-1253",
    "windows-1254",
    "windows-1255",
    "windows-1256",
    "windows-1257",
    "Shift_JIS",
    "EUC-KR",
    "GB18030",
    "Big5",
    "TIS-620",
];

/// A cell or a field in one short line.
fn short(s: &str, most: usize) -> String {
    let line = s.trim().replace(['\n', '\r', '\t'], " ");
    let mut out: String = line.chars().take(most).collect();
    if out.len() < line.len() {
        out.push('…');
    }
    out
}

fn role_name(role: Role) -> String {
    t(match role {
        Role::Source => "read.source",
        Role::Target => "read.target",
        Role::Replace => "read.replace",
        Role::Id => "read.id",
        Role::Comment => "read.comment",
        Role::MaxLength => "read.max",
        Role::MaxWidth => "read.max_width",
        Role::Style => "read.style",
        Role::Ignore => "read.ignore",
    })
}

fn field_name(role: FieldRole) -> String {
    t(match role {
        FieldRole::Translate => "read.source",
        FieldRole::Id => "read.id",
        FieldRole::Comment => "read.comment",
        FieldRole::MaxLength => "read.max",
        FieldRole::MaxWidth => "read.max_width",
        FieldRole::Style => "read.style",
        FieldRole::Ignore => "read.ignore",
    })
}

fn column_name(c: Option<&Column>) -> String {
    match c {
        Some(c) if c.role == Role::Target && !c.language.is_empty() => {
            tw("read.target.into", &[&language(&c.language)])
        }
        c => role_name(c.map_or(Role::Ignore, |c| c.role)),
    }
}

impl Reading {
    /// Looks at a file, for a project between these languages.
    fn new(
        coming: &Coming,
        file: usize,
        source: &Language,
        targets: &[Language],
    ) -> Result<Option<Self>> {
        let Some((path, Some(facts))) = coming.files.get(file) else {
            return Ok(None);
        };
        let bytes = read_file(path)?;
        let format = facts.format;
        let mut options = facts.options.clone();
        // another record was chosen, and its fields are not known yet
        if let Some(f) = options.fields.as_mut().filter(|f| f.roles.is_empty()) {
            *f = format.fields_for(&bytes, f.record.as_deref())?;
        }
        let options = format.settled(&bytes, &options, source, targets)?;
        let mut out = Self {
            file,
            format,
            targets: targets.to_vec(),
            sheets: Vec::new(),
            guess: None,
            fields: format.fields(&bytes, &options)?,
            options,
        };
        if matches!(format, Format::Excel | Format::Csv) {
            let grid = format.grid(&bytes, &out.options)?;
            out.sheets = grid
                .sheets
                .iter()
                .map(|s| {
                    let rows = s.first_rows(4);
                    let columns = (0..usize::try_from(s.width()).unwrap_or_default()).take(MOST);
                    Sample {
                        name: s.name.clone(),
                        hidden: s.hidden,
                        columns: columns
                            .map(|c| {
                                let cells = rows.iter().filter_map(|r| r.get(c));
                                let cells: Vec<String> = cells
                                    .filter(|c| !c.trim().is_empty())
                                    .map(|c| short(c, 28))
                                    .collect();
                                cells.join("  |  ")
                            })
                            .collect(),
                    }
                })
                .collect();
            if out.options.table.is_none() {
                out.guess = Some(format.table(&bytes, &out.options, source, targets)?);
            }
        }
        Ok(Some(out))
    }

    fn sheet(&mut self, name: &str) -> Option<&mut SheetColumns> {
        let table = self.options.table.as_mut()?;
        if !table.sheets.iter().any(|s| s.name == name) {
            table.sheets.push(SheetColumns {
                name: name.to_owned(),
                translate: false,
                ..SheetColumns::default()
            });
        }
        table.sheets.iter_mut().find(|s| s.name == name)
    }

    /// Says what a column is. There is one source, and one column for each language.
    fn set_column(&mut self, sheet: &str, index: u32, role: Role, to: &str) {
        let Some(sheet) = self.sheet(sheet) else {
            return;
        };
        let alone = matches!(role, Role::Source | Role::Replace);
        sheet.columns.retain(|c| {
            c.index != index
                && !(alone && matches!(c.role, Role::Source | Role::Replace))
                && !(role == Role::Target && c.role == role && c.language == to)
        });
        if role != Role::Ignore {
            sheet.columns.push(Column {
                index,
                role,
                language: to.to_owned(),
            });
        }
        sheet.columns.sort_by_key(|c| c.index);
    }

    fn set_field(&mut self, path: &str, role: FieldRole) {
        let Some(list) = &mut self.fields else {
            return;
        };
        if let Some(f) = list.fields.iter_mut().find(|f| f.path == path) {
            f.role = role;
        }
        self.options.fields = Some(Fields {
            record: list.record.clone(),
            roles: list
                .fields
                .iter()
                .map(|f| (f.path.clone(), f.role))
                .collect(),
        });
    }

    /// Whether the file has a text to translate as it is read now.
    fn is_complete(&self) -> bool {
        if let Some(table) = &self.options.table {
            let source = |s: &SheetColumns| {
                let mut columns = s.columns.iter();
                columns.any(|c| matches!(c.role, Role::Source | Role::Replace))
            };
            return table.sheets.iter().any(|s| s.translate && source(s));
        }
        self.fields
            .as_ref()
            .is_none_or(|l| l.fields.iter().any(|f| f.role == FieldRole::Translate))
    }
}

/// `/menu/**` and `/list[]` in words. XML has neither, and its paths are read as they are.
fn record_name(path: &str) -> String {
    let of = |parent: &str| parent.trim_start_matches('/').to_owned();
    if let Some(parent) = path.strip_suffix("/**") {
        let parent = of(parent);
        return if parent.is_empty() {
            t("read.record.key")
        } else {
            tw("read.record.key_under", &[&parent])
        };
    }
    if let Some(parent) = path.strip_suffix("[]") {
        let parent = of(parent);
        return if parent.is_empty() {
            t("read.record.item")
        } else {
            tw("read.record.item_of", &[&parent])
        };
    }
    path.to_owned()
}

type Choice = (String, bool, Rc<dyn Fn(&mut Reading)>);

impl Editor {
    /// Shows the settings of one of the files that are coming, or hides them.
    pub fn show_reading(&mut self, file: usize, cx: &mut Context<Self>) {
        let shown = self
            .coming
            .as_ref()
            .and_then(|c| c.reading.as_ref())
            .map(|r| r.file);
        if let Some(coming) = &mut self.coming {
            coming.reading = None;
        }
        if shown != Some(file) {
            self.look_at(file, cx);
        }
        cx.notify();
    }

    pub fn look_at(&mut self, file: usize, cx: &mut Context<Self>) {
        let (source, targets) = self.coming_languages(cx);
        let Some(coming) = &self.coming else {
            return;
        };
        let reading = Reading::new(coming, file, &source, &targets);
        let reading = self.tell(reading, cx).flatten();
        if let Some(coming) = &mut self.coming {
            // with what was guessed for a record that was chosen
            if let Some(r) = &reading
                && r.options.fields.is_some()
                && coming
                    .files
                    .get(file)
                    .is_some_and(|(_, f)| f.as_ref().is_some_and(|f| f.options.fields.is_some()))
            {
                coming.set_options(file, r.options.clone());
            }
            coming.reading = reading;
        }
        cx.notify();
    }

    /// Changes the settings that are shown. `again` reads the file once more with them.
    fn set_reading(&mut self, set: &dyn Fn(&mut Reading), again: bool, cx: &mut Context<Self>) {
        let Some(coming) = &mut self.coming else {
            return;
        };
        let Some(reading) = &mut coming.reading else {
            return;
        };
        set(reading);
        let (file, options) = (reading.file, reading.options.clone());
        coming.set_options(file, options);
        if again {
            self.look_at(file, cx);
        }
        cx.notify();
    }

    fn choose(
        &self,
        id: impl Into<ElementId>,
        now: String,
        choices: Vec<Choice>,
        again: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let this = cx.entity().downgrade();
        Button::new(id)
            .xsmall()
            .label(now)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu: PopupMenu, _, _| {
                for (name, on, set) in &choices {
                    let (this, set) = (this.clone(), Rc::clone(set));
                    menu = menu.item(PopupMenuItem::new(name.clone()).checked(*on).on_click(
                        move |_, _, cx| {
                            this.update(cx, |this, cx| this.set_reading(&*set, again, cx))
                                .ok();
                        },
                    ));
                }
                menu.scrollable(true).max_h(px(380.))
            })
            .into_any_element()
    }

    /// The settings of the file whose settings are shown.
    pub fn reading_form(&self, reading: &Reading, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let mut rows: Vec<AnyElement> = Vec::new();
        if reading.format == Format::Excel {
            rows.push(self.excel_choice(reading, cx));
        }
        if let Some(table) = &reading.options.table {
            for (i, sheet) in reading.sheets.iter().enumerate().take(MOST) {
                rows.push(self.sheet_form(i, sheet, reading, table, cx));
            }
            rows.push(self.reading_hint(t("read.new_columns")));
        }
        if let Some(list) = &reading.fields {
            rows.extend(self.fields_form(list, cx));
        }
        if reading.format == Format::Text {
            let on = reading.options.each_line;
            let this = cx.entity().downgrade();
            rows.push(
                Checkbox::new("each-line")
                    .label(t("read.each_line"))
                    .checked(on)
                    .on_change(move |on, _, cx| {
                        let on = *on;
                        this.update(cx, |this, cx| {
                            this.set_reading(&move |r| r.options.each_line = on, false, cx);
                        })
                        .ok();
                    })
                    .into_any_element(),
            );
        }
        if matches!(
            reading.format,
            Format::Text | Format::Csv | Format::Properties | Format::Html
        ) {
            rows.push(self.encoding_choice(reading, cx));
        }
        if !reading.is_complete() {
            rows.push(
                div()
                    .text_color(look.error)
                    .child(t("read.no_source"))
                    .into_any_element(),
            );
        }
        div()
            .mt_1()
            .mb_2()
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .bg(look.raised)
            .rounded(px(4.))
            .children(rows)
            .into_any_element()
    }

    fn reading_hint(&self, text: String) -> AnyElement {
        div()
            .text_size(px(11.))
            .text_color(self.look.text3)
            .child(text)
            .into_any_element()
    }

    fn named_choice(&self, name: String, choice: AnyElement) -> AnyElement {
        div()
            .flex()
            .gap_2()
            .items_center()
            .child(div().text_color(self.look.text2).child(name))
            .child(choice)
            .into_any_element()
    }

    fn excel_choice(&self, reading: &Reading, cx: &mut Context<Self>) -> AnyElement {
        let table = reading.options.table.is_some();
        let guess = reading.guess.clone();
        let names = [t("read.as_table"), t("read.as_document")];
        let choices: Vec<Choice> = vec![
            (
                names[0].clone(),
                table,
                Rc::new(move |r| {
                    r.options.whole_file = false;
                    if r.options.table.is_none() {
                        r.options.table = Some(guess.clone().unwrap_or_default());
                    }
                }),
            ),
            (
                names[1].clone(),
                !table,
                Rc::new(|r| {
                    r.options.whole_file = true;
                    r.options.table = None;
                }),
            ),
        ];
        let now = names[usize::from(!table)].clone();
        let choice = self.choose("read-as", now, choices, true, cx);
        self.named_choice(t("read.as"), choice)
    }

    fn encoding_choice(&self, reading: &Reading, cx: &mut Context<Self>) -> AnyElement {
        let now = reading.options.encoding.clone();
        let choices = ENCODINGS.iter().map(|e| {
            let name = (*e).to_owned();
            let on = now.as_deref() == Some(*e);
            let set: Rc<dyn Fn(&mut Reading)> = Rc::new({
                let name = name.clone();
                move |r| r.options.encoding = Some(name.clone())
            });
            (name, on, set)
        });
        let choices = choices.collect();
        let label = now.unwrap_or_else(|| t("read.encoding.own"));
        let choice = self.choose("read-encoding", label, choices, true, cx);
        self.named_choice(t("read.encoding"), choice)
    }

    fn sheet_form(
        &self,
        at: usize,
        sample: &Sample,
        reading: &Reading,
        table: &Table,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = self.look;
        let how = table.sheets.iter().find(|s| s.name == sample.name);
        let used = how.is_some_and(|h| h.translate);
        let headings = how.is_none_or(|h| h.first_row);
        let this = cx.entity().downgrade();
        let check =
            |id: &'static str, label: String, on: bool, set: fn(&mut SheetColumns, bool)| {
                let (this, name) = (this.clone(), sample.name.clone());
                Checkbox::new((id, at))
                    .label(label)
                    .checked(on)
                    .on_change(move |on, _, cx| {
                        let (on, name) = (*on, name.clone());
                        this.update(cx, |this, cx| {
                            let change = move |r: &mut Reading| {
                                if let Some(s) = r.sheet(&name) {
                                    set(s, on);
                                }
                            };
                            this.set_reading(&change, false, cx);
                        })
                        .ok();
                    })
            };
        let title = if sample.hidden {
            tw("read.hidden", &[&sample.name])
        } else {
            sample.name.clone()
        };
        let mut out = div().flex().flex_col().gap(px(2.)).child(
            div()
                .pt_1()
                .flex()
                .gap_4()
                .items_center()
                // a CSV file has one sheet, which has no name
                .when(!sample.name.is_empty(), |d| {
                    d.child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(check("read-sheet", t("read.sheet"), used, |s, on| {
                            s.translate = on
                        }))
                })
                .when(used, |d| {
                    d.child(check(
                        "read-headings",
                        t("read.headings"),
                        headings,
                        |s, on| {
                            s.first_row = on;
                        },
                    ))
                }),
        );
        if used {
            for (column, cells) in (0_u32..).zip(&sample.columns) {
                let of = how.and_then(|h| h.columns.iter().find(|c| c.index == column));
                let choices = self.column_choices(&sample.name, column, of, &reading.targets);
                let id = SharedString::from(format!("read-{at}-{column}"));
                let choice = self.choose(id, column_name(of), choices, false, cx);
                let color = if of.is_some() { look.text } else { look.text3 };
                out = out.child(
                    div()
                        .flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .w(px(28.))
                                .flex_none()
                                .text_color(look.text3)
                                .child(letters(column)),
                        )
                        .child(div().w(px(210.)).flex_none().child(choice))
                        .child(
                            div()
                                .min_w_0()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_color(color)
                                .child(cells.clone()),
                        ),
                );
            }
        }
        out.into_any_element()
    }

    fn column_choices(
        &self,
        sheet: &str,
        column: u32,
        now: Option<&Column>,
        targets: &[Language],
    ) -> Vec<Choice> {
        let mut all: Vec<(Role, String)> = vec![(Role::Source, String::new())];
        all.extend(targets.iter().map(|l| (Role::Target, l.code().to_owned())));
        if targets.is_empty() {
            all.push((Role::Target, String::new()));
        }
        let others = [
            Role::Replace,
            Role::Id,
            Role::Comment,
            Role::MaxLength,
            Role::MaxWidth,
            Role::Style,
            Role::Ignore,
        ];
        all.extend(others.map(|r| (r, String::new())));
        all.into_iter()
            .map(|(role, to)| {
                let one = Column {
                    index: column,
                    role,
                    language: to.clone(),
                };
                let on = match now {
                    Some(c) => *c == one,
                    None => role == Role::Ignore,
                };
                let sheet = sheet.to_owned();
                let set: Rc<dyn Fn(&mut Reading)> =
                    Rc::new(move |r| r.set_column(&sheet, column, role, &to));
                (column_name(Some(&one)), on, set)
            })
            .collect()
    }

    fn fields_form(&self, list: &FieldList, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let mut out = Vec::new();
        let records = list.records.iter().map(|r| Some(r.clone())).chain([None]);
        let name = |r: Option<&String>| r.map_or_else(|| t("read.record.none"), |r| record_name(r));
        let choices = records.map(|r| {
            let on = r == list.record;
            let label = name(r.as_ref());
            let set: Rc<dyn Fn(&mut Reading)> = Rc::new(move |reading| {
                // the fields of another record are guessed again
                reading.options.fields = Some(Fields {
                    record: r.clone(),
                    roles: Vec::new(),
                });
            });
            (label, on, set)
        });
        let choices = choices.collect();
        let choice = self.choose("read-record", name(list.record.as_ref()), choices, true, cx);
        out.push(self.named_choice(t("read.record"), choice));
        for f in list.fields.iter().take(MOST) {
            let choices = FieldRole::ALL.iter().map(|&role| {
                let path = f.path.clone();
                let set: Rc<dyn Fn(&mut Reading)> = Rc::new(move |r| r.set_field(&path, role));
                (field_name(role), role == f.role, set)
            });
            let id = SharedString::from(format!("read-field-{}", f.path));
            let choice = self.choose(id, field_name(f.role), choices.collect(), false, cx);
            let color = if f.role == FieldRole::Ignore {
                look.text3
            } else {
                look.text
            };
            let path = match f.path.as_str() {
                "." => t("read.field.itself"),
                "@key" => t("read.field.key"),
                "@comment" => t("read.field.comment"),
                p => p.to_owned(),
            };
            out.push(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .w(px(170.))
                            .flex_none()
                            .overflow_hidden()
                            .text_color(look.text2)
                            .child(path),
                    )
                    .child(div().w(px(150.)).flex_none().child(choice))
                    .child(
                        div()
                            .min_w_0()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_color(color)
                            .child(tw("read.example", &[&f.count, &short(&f.example, 70)])),
                    )
                    .into_any_element(),
            );
        }
        for f in list.left_out.iter().take(5) {
            out.push(self.reading_hint(tw(
                "read.left_out",
                &[&f.path, &f.count, &short(&f.example, 40)],
            )));
        }
        out
    }
}

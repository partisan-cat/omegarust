// SPDX-License-Identifier: GPL-3.0-or-later
//! The page of a TM: its entries, looked for and filtered, and one of them to correct. Whatever goes through the whole
//! TM is done beside the window.

use std::{
    collections::BTreeSet,
    ops::Range,
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
};

use gpui_kit::{
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Error, Text,
    library::{Deed, Resource},
    tm::{EntryId, Filter, Listed, Match, Memory, Order, Place, Show, delta::Part, tmx},
};

use crate::{
    editor::{Editor, Page},
    matches::{Stop, shown},
    terms::file_name,
    texts::{language, t, tw},
};

const ROW: Pixels = px(30.);

/// The entry being corrected.
struct Fields {
    was: Match,
    source: Entity<TextareaState>,
    target: Entity<TextareaState>,
}

pub struct TmPage {
    path: PathBuf,
    /// It is of the library, which keeps earlier versions of it.
    resource: Option<Resource>,
    back: Page,
    /// To read the rows in sight.
    memory: Memory,
    words: Entity<InputState>,
    from: Entity<InputState>,
    to: Entity<InputState>,
    place: Place,
    show: Show,
    order: Order,
    person: Option<String>,
    document: Option<String>,
    people: Vec<String>,
    documents: Vec<String>,
    /// All entries of the TM.
    all: usize,
    found: Vec<Listed>,
    /// The search that goes on; an older one that ends later is not wanted any more.
    number: u64,
    searching: bool,
    stop: Stop,
    /// So many changes are being written.
    writing: usize,
    /// An earlier version was kept since the page was opened.
    kept: bool,
    changes: usize,
    scroll: UniformListScrollHandle,
    /// Rows chosen with Ctrl or Shift.
    chosen: BTreeSet<EntryId>,
    anchor: Option<usize>,
    fields: Option<Fields>,
    sure: Option<Going>,
    _subscriptions: Vec<Subscription>,
}

/// Entries that go when the button is pressed a second time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Going {
    /// The chosen ones, or the open one.
    Chosen,
    /// All in sight.
    Shown,
    /// Of each group, all but the newest.
    Older,
}

/// `2026-12-27` as the first moment of that day here, or of the next one.
fn day(text: &str, next: bool) -> Option<i64> {
    let day: jiff::civil::Date = text.trim().parse().ok()?;
    let day = if next { day.tomorrow().ok()? } else { day };
    let zoned = day.to_zoned_datetime(jiff::tz::TimeZone::system()).ok()?;
    Some(zoned.timestamp().as_millisecond())
}

/// A time as a day and a clock here.
pub fn moment(ms: i64) -> String {
    let at = jiff::Timestamp::from_millisecond(ms).unwrap_or_default();
    at.to_zoned_datetime(jiff::tz::TimeZone::system())
        .strftime("%Y-%m-%d %H:%M")
        .to_string()
}

impl TmPage {
    fn filter(&self, cx: &App) -> Filter {
        let read = |s: &Entity<InputState>| s.read(cx).value().to_string();
        Filter {
            words: read(&self.words),
            place: self.place,
            person: self.person.clone(),
            document: self.document.clone(),
            from: day(&read(&self.from), false),
            before: day(&read(&self.to), true),
            show: self.show,
            order: self.order,
        }
    }

    /// The entries that a button is about.
    fn going(&self, what: Going) -> Vec<EntryId> {
        match what {
            Going::Chosen if self.chosen.is_empty() => {
                self.fields.iter().map(|f| f.was.id).collect()
            }
            Going::Chosen => self.chosen.iter().copied().collect(),
            Going::Shown => self.found.iter().map(|l| l.id).collect(),
            Going::Older => {
                let older = self.found.iter().filter(|l| l.with_above);
                older.map(|l| l.id).collect()
            }
        }
    }
}

impl Editor {
    /// Opens the entries of a TM: one of the library, or any other.
    pub fn open_tm(
        &mut self,
        path: PathBuf,
        resource: Option<Resource>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opened = Memory::open(&path);
        let Some(memory) = self.tell(opened, cx) else {
            return;
        };
        let mut boxed =
            |placeholder: String| cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let words = boxed(t("tm.search"));
        let (from, to) = (boxed(t("tm.day")), boxed(t("tm.day")));
        let subscriptions = [&words, &from, &to].map(|state| {
            cx.subscribe(state, |this, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    this.search_tm(cx);
                }
            })
        });
        words.update(cx, |s, cx| s.focus(window, cx));
        self.tm_page = Some(TmPage {
            path,
            resource,
            back: self.page,
            memory,
            words,
            from,
            to,
            place: Place::Both,
            show: Show::All,
            order: Order::Came,
            person: None,
            document: None,
            people: Vec::new(),
            documents: Vec::new(),
            all: 0,
            found: Vec::new(),
            number: 0,
            searching: false,
            stop: Stop::default(),
            writing: 0,
            kept: false,
            changes: 0,
            scroll: UniformListScrollHandle::new(),
            chosen: BTreeSet::new(),
            anchor: None,
            fields: None,
            sure: None,
            _subscriptions: subscriptions.into(),
        });
        self.page = Page::TmEntries;
        self.count_tm(cx);
        self.search_tm(cx);
    }

    /// How many entries there are, and by whom.
    fn count_tm(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &mut self.tm_page else {
            return;
        };
        let read = p
            .memory
            .len()
            .and_then(|n| Ok((n, p.memory.people_and_documents()?)));
        match read {
            Ok((n, [people, documents])) => {
                (p.all, p.people, p.documents) = (n, people, documents);
            }
            Err(e) => self.say_bad(e.to_string(), cx),
        }
    }

    /// Looks for the entries that the filter takes, beside the window.
    fn search_tm(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &mut self.tm_page else {
            return;
        };
        let filter = p.filter(cx);
        p.number += 1;
        // the one before stops
        p.stop = Stop::default();
        p.searching = true;
        p.sure = None;
        let (number, path, stop) = (p.number, p.path.clone(), Arc::clone(&p.stop.0));
        let found = cx
            .background_executor()
            .spawn(async move { Memory::open(&path)?.list(&filter, &stop) });
        cx.spawn(async move |this, cx| {
            let found = found.await;
            this.update(cx, |this, cx| {
                if this.tm_page.as_ref().is_none_or(|p| p.number != number) {
                    return;
                }
                let found = this.tell(found, cx);
                if let Some(p) = &mut this.tm_page {
                    p.searching = false;
                    p.found = found.unwrap_or_default();
                    p.anchor = None;
                    let there: BTreeSet<EntryId> = p.found.iter().map(|l| l.id).collect();
                    p.chosen.retain(|id| there.contains(id));
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Shows an entry in the fields.
    pub fn open_entry_of_tm(&mut self, id: EntryId, window: &mut Window, cx: &mut Context<Self>) {
        let read = self.tm_page.as_ref().map(|p| p.memory.get(id));
        let Some(Some(was)) = read.and_then(|r| self.tell(r, cx)) else {
            return;
        };
        let mut boxed = |text: &Text| {
            let text = text.spelled();
            cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(2, 12)
                    .default_value(text)
            })
        };
        let (source, target) = (boxed(&was.entry.source), boxed(&was.entry.target));
        if let Some(p) = &mut self.tm_page {
            p.sure = None;
            p.fields = Some(Fields {
                was,
                source,
                target,
            });
        }
        cx.notify();
    }

    fn click_entry_of_tm(
        &mut self,
        at: usize,
        with: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = &mut self.tm_page else {
            return;
        };
        let Some(id) = p.found.get(at).map(|l| l.id) else {
            return;
        };
        p.sure = None;
        if with.secondary(cx) {
            if p.chosen.is_empty()
                && let Some(f) = &p.fields
            {
                p.chosen.insert(f.was.id);
            }
            if !p.chosen.remove(&id) {
                p.chosen.insert(id);
            }
            p.anchor = Some(at);
            return cx.notify();
        }
        if with.shift {
            let from = p.anchor.unwrap_or(at);
            let range = from.min(at)..=from.max(at);
            let ids = p.found.get(range).unwrap_or_default().iter().map(|l| l.id);
            p.chosen = ids.collect();
            return cx.notify();
        }
        p.chosen.clear();
        p.anchor = Some(at);
        self.save_entry_of_tm(cx);
        self.open_entry_of_tm(id, window, cx);
    }

    /// Changes the TM beside the window, after an earlier version was kept, and shows it again.
    fn change_tm(
        &mut self,
        entries: usize,
        said: String,
        change: impl FnOnce(&mut Memory) -> Result<(), Error> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let library = self.library();
        let Some(p) = &mut self.tm_page else {
            return;
        };
        p.writing += 1;
        // counted now: the page can be left before it is done
        p.changes += entries;
        p.sure = None;
        let keep = p.resource.clone().filter(|_| !p.kept);
        p.kept = true;
        let path = p.path.clone();
        let done = cx.background_executor().spawn(async move {
            if let Some(r) = keep {
                library.keep(&r)?;
            }
            change(&mut Memory::open(&path)?)
        });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            this.update(cx, |this, cx| {
                let there = this.tell(done, cx).is_some();
                if let Some(p) = &mut this.tm_page {
                    p.writing = p.writing.saturating_sub(1);
                    if !there {
                        p.changes = p.changes.saturating_sub(entries);
                    }
                }
                if there {
                    this.say(said, cx);
                    this.count_tm(cx);
                    this.search_tm(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn save_entry_of_tm(&mut self, cx: &mut Context<Self>) {
        let person = self.settings.person();
        let Some(f) = self.tm_page.as_mut().and_then(|p| p.fields.as_mut()) else {
            return;
        };
        let read = |s: &Entity<TextareaState>| s.read(cx).value().to_string();
        if [&f.source, &f.target]
            .into_iter()
            .zip([&f.was.entry.source, &f.was.entry.target])
            .all(|(state, was)| read(state) == was.spelled())
        {
            return;
        }
        let old = &f.was.entry;
        let source = Text::from_spelled(&read(&f.source), &old.source);
        // its own tags are known too, not only those of the source
        let mut known = old.source.clone();
        known.push_text(&old.target);
        let target = Text::from_spelled(&read(&f.target), &known);
        if source == old.source && target == old.target {
            return;
        }
        if source.is_blank() || target.is_blank() {
            return self.say_bad(Error::new("tm.both_texts", &[]).to_string(), cx);
        }
        let id = f.was.id;
        (f.was.entry.source, f.was.entry.target) = (source.clone(), target.clone());
        let at = jiff::Timestamp::now().as_millisecond();
        f.was.entry.changed_by.clone_from(&person);
        f.was.entry.changed_at = at;
        self.change_tm(
            1,
            t("tm.saved"),
            move |m| m.change(id, &source, &target, &person, at),
            cx,
        );
    }

    /// Takes entries out, the second time that it is asked for.
    fn remove_from_tm(&mut self, what: Going, cx: &mut Context<Self>) {
        let Some(p) = &mut self.tm_page else {
            return;
        };
        if p.sure != Some(what) {
            p.sure = Some(what);
            return cx.notify();
        }
        let ids = p.going(what);
        let open = p.fields.as_ref().map(|f| f.was.id);
        if open.is_some_and(|id| ids.contains(&id)) {
            p.fields = None;
        }
        p.chosen.clear();
        let n = ids.len();
        self.change_tm(n, tw("tm.removed", &[&n]), move |m| m.remove_all(&ids), cx);
    }

    fn export_from_tm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &self.tm_page else {
            return;
        };
        let folder = p.path.parent().map(PathBuf::from).unwrap_or_default();
        let name = file_name(&p.path.with_extension("tmx"));
        let ids: Vec<EntryId> = p.found.iter().map(|l| l.id).collect();
        let path = p.path.clone();
        self.ask_new_file(
            &folder,
            &name,
            move |_, to, _, cx| {
                let written = to.clone();
                let done = cx.background_executor().spawn(async move {
                    let memory = Memory::open(&path)?;
                    let mut bytes = Vec::new();
                    let n = tmx::export_some(&memory, &ids, &mut bytes)?;
                    omegaq_core::files::write_whole(&to, &bytes)?;
                    Ok::<_, Error>(n)
                });
                cx.spawn(async move |this, cx| {
                    let done = done.await;
                    this.update(cx, |this, cx| {
                        if let Some(n) = this.tell(done, cx) {
                            let said = tw("tms.exported", &[&written.display(), &n]);
                            this.say_with_file(said, &written, cx);
                        }
                    })
                    .ok();
                })
                .detach();
            },
            window,
            cx,
        );
    }

    /// Closes the page; the library writes down what was done.
    pub fn close_tm(&mut self, cx: &mut Context<Self>) -> Option<Page> {
        self.save_entry_of_tm(cx);
        let p = self.tm_page.take()?;
        p.stop.0.store(true, Ordering::Relaxed);
        if let Some(r) = p.resource.filter(|_| p.changes > 0) {
            let by = self.settings.person();
            let done = self
                .library()
                .note(&r, Deed::Edited, &by, Some(p.changes), "");
            self.tell(done, cx);
        }
        // the open project may use it
        if p.changes > 0 {
            self.load_matches(cx);
        }
        Some(p.back)
    }

    pub fn leave_tm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.close_tm(cx) {
            Some(Page::Library) => self.library_again(window, cx),
            // what was found may have been corrected meanwhile
            Some(Page::TmReplace) => {
                self.page = Page::TmReplace;
                self.look_in_tms(cx);
            }
            back => {
                self.page = back.unwrap_or(Page::Start);
                cx.notify();
            }
        }
    }

    // ------------------------------------------------------------------ the page

    fn tm_filters(&self, p: &TmPage, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let again = |this: &mut Self, cx: &mut Context<Self>, change: &dyn Fn(&mut TmPage)| {
            if let Some(p) = &mut this.tm_page {
                change(p);
            }
            this.search_tm(cx);
        };
        let place = Self::pick_one(
            ("tm-place", 0),
            t("tm.place"),
            p.place,
            Place::ALL.map(|v| (v, t(&format!("tm.place.{}", v.name())))),
            move |this, v, cx| again(this, cx, &|p| p.place = v),
            cx,
        );
        let show = Self::pick_one(
            ("tm-show", 0),
            t("entries.show"),
            p.show,
            Show::ALL.map(|v| (v, t(&format!("tm.show.{}", v.name())))),
            move |this, v, cx| again(this, cx, &|p| p.show = v),
            cx,
        );
        let order = Self::pick_one(
            ("tm-order", 0),
            t("tm.order"),
            p.order,
            Order::ALL.map(|v| (v, t(&format!("tm.order.{}", v.name())))),
            move |this, v, cx| again(this, cx, &|p| p.order = v),
            cx,
        );
        let list = |id: &'static str,
                    [tip, all_of]: [&str; 2],
                    all: &[String],
                    now: Option<&String>,
                    set: fn(&mut TmPage, Option<usize>),
                    cx: &mut Context<Self>| {
            let every = std::iter::once((None, t(all_of)));
            let some = all.iter().enumerate().map(|(i, s)| (Some(i), s.clone()));
            let now = now.and_then(|n| all.iter().position(|s| s == n));
            (!all.is_empty()).then(|| {
                Self::pick_one(
                    (id, 0),
                    t(tip),
                    now,
                    every.chain(some),
                    move |this, i, cx| again(this, cx, &|p| set(p, i)),
                    cx,
                )
            })
        };
        let person = list(
            "tm-person",
            ["entries.person", "entries.person.all"],
            &p.people,
            p.person.as_ref(),
            |p, i| p.person = i.and_then(|i| p.people.get(i).cloned()),
            cx,
        );
        let document = list(
            "tm-document",
            ["tm.document", "tm.document.all"],
            &p.documents,
            p.document.as_ref(),
            |p, i| p.document = i.and_then(|i| p.documents.get(i).cloned()),
            cx,
        );
        let wrong = |s: &Entity<InputState>, next| {
            let text = s.read(cx).value();
            !text.trim().is_empty() && day(&text, next).is_none()
        };
        let look = self.look;
        let date = |state: &Entity<InputState>, key: &str, wrong: bool| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .text_color(if wrong { look.error_text } else { look.text2 })
                        .child(t(key)),
                )
                .child(
                    div()
                        .w(px(104.))
                        .child(Input::new(state).small().aria_label(t(key))),
                )
        };
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .items_center()
            .child(
                div()
                    .w(px(280.))
                    .child(Input::new(&p.words).small().aria_label(t("tm.search"))),
            )
            .child(place)
            .child(show)
            .children(person)
            .children(document)
            .child(date(&p.from, "tm.from", wrong(&p.from, false)))
            .child(date(&p.to, "tm.to", wrong(&p.to, true)))
            .child(order)
    }

    fn tm_row(
        &self,
        p: &TmPage,
        at: usize,
        right: [bool; 2],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let look = self.look;
        let l = *p.found.get(at)?;
        let m = p.memory.get(l.id).ok().flatten()?;
        let open = p.fields.as_ref().is_some_and(|f| f.was.id == l.id);
        let on = p.chosen.contains(&l.id) || (open && p.chosen.is_empty());
        let show = self.settings.show();
        let e = &m.entry;
        let text = |text: &Text, right: bool| {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .when(right, |d| d.text_right())
                .child(shown([(Part::Same, text)], show, look))
        };
        let (by, when) = if e.changed_at > 0 {
            (&e.changed_by, e.changed_at)
        } else {
            (&e.created_by, e.created_at)
        };
        let when = if when > 0 {
            moment(when)
        } else {
            String::new()
        };
        let said = tw("tm.row", &[&e.source.spelled(), &e.target.spelled()]);
        Some(
            div()
                .id(("tm-entry", at))
                .role(gpui_kit::Role::Row)
                .aria_label(said)
                .aria_selected(on)
                .w_full()
                .h(ROW)
                .px_2()
                .flex()
                .items_center()
                .gap_3()
                .border_color(look.border)
                .when(!l.with_above, |d| d.border_t_1())
                .text_size(px(13.))
                .cursor_pointer()
                .when(on, |d| d.bg(look.selected))
                .when(!on, |d| d.hover(|d| d.bg(look.raised)))
                .child(text(&e.source, right[0]))
                .child(text(&e.target, right[1]))
                .child(
                    div()
                        .w(px(120.))
                        .flex_none()
                        .truncate()
                        .text_size(px(11.))
                        .text_color(look.text2)
                        .child(by.clone()),
                )
                .child(
                    div()
                        .w(px(104.))
                        .flex_none()
                        .text_size(px(11.))
                        .text_color(look.text3)
                        .child(when),
                )
                .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                    this.click_entry_of_tm(at, e.modifiers(), window, cx);
                }))
                .into_any_element(),
        )
    }

    fn tm_fields(&self, p: &TmPage, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let Some(f) = &p.fields else {
            return div()
                .text_color(look.text3)
                .child(t("tm.choose"))
                .into_any_element();
        };
        let e = &f.was.entry;
        let names = [p.memory.source_language(), p.memory.target_language()];
        let [from, to] = names.map(|l| language(l.code()));
        let field = |name: String, state: &Entity<TextareaState>| {
            div()
                .pb_2()
                .child(div().pb_1().text_color(look.text2).child(name.clone()))
                .child(Textarea::new(state).aria_label(name))
        };
        let known = |s: &Option<String>| s.clone().filter(|s| !s.is_empty());
        let made = |by: &str, at: i64| {
            let at = if at > 0 { moment(at) } else { String::new() };
            let all = [by, &at].map(str::to_owned);
            let all: Vec<String> = all.into_iter().filter(|s| !s.is_empty()).collect();
            (!all.is_empty()).then(|| all.join(", "))
        };
        let facts = [
            ("tm.about.name", known(&Some(e.context.name.clone()))),
            ("tm.document", known(&Some(e.document.clone()))),
            ("tm.about.before", known(&e.context.before)),
            ("tm.about.after", known(&e.context.after)),
            ("tm.about.made", made(&e.created_by, e.created_at)),
            ("tm.about.changed", made(&e.changed_by, e.changed_at)),
        ];
        let more = e.more.iter().map(|(k, v)| (k.clone(), v.clone()));
        let facts = facts.into_iter().filter_map(|(k, v)| Some((t(k), v?)));
        let facts = facts.chain(more).map(|(name, value)| {
            div()
                .py(px(2.))
                .child(div().text_size(px(11.)).text_color(look.text3).child(name))
                .child(div().child(value))
        });
        let facts: Vec<_> = facts.collect();
        let tagged = !e.source.tags().is_empty() || !e.target.tags().is_empty();
        div()
            .child(field(from, &f.source))
            .child(field(to, &f.target))
            .when(tagged, |d| d.child(self.hint(t("tm.tags")).pb_2()))
            .child(
                div().flex().gap_2().pb_3().child(
                    Button::new("tm-save")
                        .small()
                        .primary()
                        .label(t("entry.save"))
                        .disabled(p.writing > 0)
                        .on_click(cx.listener(|this, _, _, cx| this.save_entry_of_tm(cx))),
                ),
            )
            .children(facts)
            .into_any_element()
    }

    pub fn tm_entries_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let Some(p) = &self.tm_page else {
            return div().into_any_element();
        };
        let right = [p.memory.source_language(), p.memory.target_language()]
            .map(omegaq_core::Language::is_rtl);
        let list = uniform_list(
            "tm-entries",
            p.found.len(),
            cx.processor(move |this, range: Range<usize>, _, cx| {
                let Some(p) = &this.tm_page else {
                    return Vec::new();
                };
                range
                    .map(|at| {
                        this.tm_row(p, at, right, cx)
                            .unwrap_or_else(|| div().h(ROW).into_any_element())
                    })
                    .collect()
            }),
        )
        .track_scroll(&p.scroll)
        .flex_1()
        .min_h_0();
        let count = if p.searching {
            t("tm.searching")
        } else if p.found.len() == p.all {
            tw("bases.entries", &[&p.all])
        } else {
            tw("tm.of", &[&p.found.len(), &p.all])
        };
        let button = |what: Going, id: &'static str, key: &str| {
            let sure = p.sure == Some(what);
            let label = if sure {
                tw("tm.delete.sure", &[&p.going(what).len()])
            } else {
                t(key)
            };
            Button::new(id)
                .small()
                .label(label)
                .disabled(p.writing > 0)
                .when(sure, |b| b.danger())
                .on_click(cx.listener(move |this, _, _, cx| this.remove_from_tm(what, cx)))
        };
        let some = !p.found.is_empty() && !p.searching;
        let older = (some && p.show == Show::Duplicates)
            .then(|| button(Going::Older, "tm-older", "tm.delete.older"));
        let narrow = p.found.len() < p.all;
        let shown_ones =
            (some && narrow).then(|| button(Going::Shown, "tm-shown", "tm.delete.shown"));
        let chosen = (!p.chosen.is_empty() || p.fields.is_some())
            .then(|| button(Going::Chosen, "tm-chosen", "tm.delete.chosen"));
        let kept = p.sure.map(|_| {
            self.hint(t(if p.resource.is_some() {
                "entries.kept"
            } else {
                "entries.not_kept"
            }))
        });
        let [from, to] =
            [p.memory.source_language(), p.memory.target_language()].map(|l| language(l.code()));
        let bar = div()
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
                            .flex()
                            .items_end()
                            .gap_3()
                            .child(
                                div()
                                    .text_size(px(20.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(p.memory.name().to_owned()),
                            )
                            .child(
                                div()
                                    .pb(px(3.))
                                    .text_color(look.text2)
                                    .child(tw("tm.languages", &[&from, &to])),
                            ),
                    )
                    .child(
                        Button::new("tm-back")
                            .small()
                            .label(t("page.back.one"))
                            .on_click(cx.listener(|this, _, window, cx| this.leave_tm(window, cx))),
                    ),
            )
            .child(self.tm_filters(p, cx))
            .child(
                div()
                    .pt_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_color(look.text2).child(count))
                    .child(div().flex_1())
                    .children(kept)
                    .children(older)
                    .children(chosen)
                    .children(shown_ones)
                    .child(
                        Button::new("tm-export")
                            .small()
                            .label(t("tm.export"))
                            .disabled(!some)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.export_from_tm(window, cx)),
                            ),
                    ),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(look.editor)
            .child(bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .when(some, |d| d.child(list))
                            .when(!some && !p.searching, |d| {
                                d.child(div().p_3().text_color(look.text3).child(t("tm.none")))
                            }),
                    )
                    .child(
                        div()
                            .id("tm-fields")
                            .w(px(360.))
                            .flex_none()
                            .overflow_y_scroll()
                            .p_3()
                            .border_l_1()
                            .border_color(look.border)
                            .bg(look.panel)
                            .child(self.tm_fields(p, cx)),
                    ),
            )
            .into_any_element()
    }
}

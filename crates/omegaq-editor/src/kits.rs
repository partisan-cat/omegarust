// SPDX-License-Identifier: GPL-3.0-or-later
//! Translation kits: making them, and taking them back; and the segments that have two versions then.

use std::{collections::HashSet, path::Path, sync::atomic::Ordering};

use gpui_kit::{
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        input::{Input, InputEvent, InputState},
        radio::{Radio, RadioGroup},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Text,
    actions::When,
    files::file_name,
    formats::read_file,
    kit::{self, Files, Kit, Part, Wish},
    project::waiting::{Two, Waiting},
    review::Kind,
    tm::delta::{Part as Piece, difference},
    workflow::{Role, Step},
};

use crate::{
    editor::{Editor, Page},
    matches::shown,
    texts::{language, t, tw},
    tmlist::moment,
    wizard::{RATES, rate_name},
};

const KINDS: [(Kind, &str); 3] = [
    (Kind::Xliff12, "kits.kind.12"),
    (Kind::Xliff20, "kits.kind.20"),
    (Kind::Xliff22, "kits.kind.22"),
];
/// So many segments with two versions are on a page.
const SHOWN: usize = 50;

/// The kit that is being filled in.
pub struct KitForm {
    person: Entity<InputState>,
    step: Step,
    parts: HashSet<Part>,
    kind: Kind,
    lowest: u8,
    /// Somebody pressed Remove once.
    sure: Option<String>,
    _typed: Subscription,
}

/// The page with the segments that have two versions.
#[derive(Default)]
pub struct TwoPage {
    all: Vec<Two>,
    /// Somebody pressed "Keep all" (`false`) or "Take all" (`true`) once.
    sure: Option<bool>,
}

/// The documents of the project that can go into a kit, and their slices; with the person of a slice.
fn parts_of(o: &crate::editor::Open) -> Vec<(Part, Option<String>)> {
    let code = o.work.language().code();
    let mut out = Vec::new();
    for d in o.work.documents() {
        let part = |slice: Option<String>| Part {
            document: d.id,
            name: d.name.clone(),
            slice,
        };
        out.push((part(None), None));
        for s in o.work.slices(d.id) {
            let person = s.people.get(code).cloned();
            out.push((part(Some(s.name.clone())), person));
        }
    }
    out
}

impl Editor {
    // ------------------------------------------------------------------ making one

    pub fn begin_kits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &self.open else {
            return;
        };
        // what is open goes into the kit, if nobody says anything else
        let document = o.work.document().map(|d| Part {
            document: d.id,
            name: d.name.clone(),
            slice: o.work.slice().map(|(s, _)| s.name.clone()),
        });
        let person = cx.new(|cx| InputState::new(window, cx));
        let typed = cx.subscribe(&person, |_, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                cx.notify();
            }
        });
        let step = match o.work.role {
            Role::Works(step) => step,
            Role::Lqa => Step::Translator,
        };
        self.kit_form = Some(KitForm {
            person,
            step,
            parts: document.into_iter().collect(),
            kind: Kind::Xliff12,
            lowest: 75,
            sure: None,
            _typed: typed,
        });
    }

    fn change_kit(&mut self, change: impl FnOnce(&mut KitForm), cx: &mut Context<Self>) {
        if let Some(form) = &mut self.kit_form {
            change(form);
        }
        cx.notify();
    }

    /// A document goes in whole or in slices, and not in both.
    fn tick_part(&mut self, part: &Part, on: bool, cx: &mut Context<Self>) {
        let part = part.clone();
        self.change_kit(
            |form| {
                if on {
                    let whole = part.slice.is_none();
                    form.parts
                        .retain(|p| p.document != part.document || (!whole && p.slice.is_some()));
                    form.parts.insert(part);
                } else {
                    form.parts.remove(&part);
                }
            },
            cx,
        );
    }

    /// The slices of a person, and nothing else.
    fn kit_for(&mut self, person: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(o), Some(form)) = (&self.open, &mut self.kit_form) else {
            return;
        };
        let theirs = parts_of(o).into_iter();
        let theirs = theirs.filter(|(_, p)| p.as_deref() == Some(person));
        form.parts = theirs.map(|(part, _)| part).collect();
        let name = person.to_owned();
        (form.person).update(cx, |s, cx| s.set_value(name, window, cx));
        cx.notify();
    }

    fn ask_kit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_typed(cx);
        let (Some(o), Some(form)) = (&self.open, &self.kit_form) else {
            return;
        };
        let person = form.person.read(cx).value().trim().to_owned();
        let parts = parts_of(o).into_iter().map(|(part, _)| part);
        let wish = Wish {
            person,
            step: form.step,
            language: o.work.language().clone(),
            parts: parts.filter(|p| form.parts.contains(p)).collect(),
            kind: form.kind,
            lowest: form.lowest,
        };
        let folder = o.work.path().parent().unwrap_or(Path::new("")).to_owned();
        let with: [&dyn std::fmt::Display; 3] = [&o.work.name(), &wish.language, &wish.person];
        let name = file_name(&tw("kits.file", &with));
        self.ask_new_file(
            &folder,
            &name,
            move |this, to, _, cx| this.make_kit(&wish, to, cx),
            window,
            cx,
        );
    }

    fn make_kit(&mut self, wish: &Wish, to: std::path::PathBuf, cx: &mut Context<Self>) {
        let Some(o) = &self.open else {
            return;
        };
        let project = o.work.path().to_owned();
        let ready = o.work.prepare_kit(wish);
        let Some(ready) = self.tell(ready, cx) else {
            return;
        };
        let (done, stop) = self.begin_busy(ready.size(), cx);
        let made = cx.background_executor().spawn({
            let to = to.clone();
            async move {
                let made = ready.run(&|| {
                    done.fetch_add(1, Ordering::Relaxed);
                    !stop.load(Ordering::Relaxed)
                })?;
                if let Some(made) = &made {
                    omegaq_core::files::write_whole(&to, &made.bytes)?;
                }
                Ok::<_, omegaq_core::Error>(made)
            }
        });
        cx.spawn(async move |this, cx| {
            let made = made.await;
            this.update(cx, |this, cx| {
                this.busy = None;
                let made = this.tell(made, cx).flatten();
                let o = this.open.as_mut().filter(|o| o.work.path() == project);
                if let (Some(made), Some(o)) = (made, o) {
                    let kept = o.work.keep_kit(&made.kit);
                    let with: [&dyn std::fmt::Display; 5] = [
                        &made.kit.person,
                        &made.kit.segments,
                        &made.matches,
                        &made.terms,
                        &to.display(),
                    ];
                    this.say_with_file(tw("kits.made", &with), &to, cx);
                    this.tell(kept, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // ------------------------------------------------------------------ taking one back

    /// Asks for a kit that came back; `id` is which one it is, if that is known.
    fn ask_returned(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.save_typed(cx);
        self.ask_files(
            t("kits.back.ask"),
            true,
            move |this, files, window, cx| {
                let mut all = Files::default();
                for file in &files {
                    let read = read_file(file).and_then(|bytes| kit::read(&bytes));
                    let Some(read) = this.tell(read, cx) else {
                        return;
                    };
                    all.kit = all.kit.or(read.kit);
                    all.rows.extend(read.rows);
                }
                if let Some(id) = &id {
                    all.kit = Some(id.clone());
                }
                this.take_kit(&all, window, cx);
            },
            window,
            cx,
        );
    }

    /// Whether a file is a kit of this project that came back, or a part of one.
    pub fn returned_kit(&self, file: &Path) -> Option<Files> {
        let end = file.extension()?.to_string_lossy().to_lowercase();
        if !matches!(end.as_str(), "zip" | "xlf" | "xliff") {
            return None;
        }
        let files = kit::read(&read_file(file).ok()?).ok()?;
        let kits = self.open.as_ref()?.work.kits().ok()?;
        let known = kits.iter().any(|k| Some(&k.id) == files.kit.as_ref());
        known.then_some(files)
    }

    pub fn take_kit(&mut self, files: &Files, window: &mut Window, cx: &mut Context<Self>) {
        self.save_typed(cx);
        let Some(o) = &mut self.open else {
            return;
        };
        let kits = o.work.kits().unwrap_or_default().into_iter();
        let mut kits = kits.filter(|k| Some(&k.id) == files.kit.as_ref());
        let Some(kit) = kits.next() else {
            return self.say_bad(t("kits.unknown"), cx);
        };
        let done = o.work.take_kit(&kit, files);
        let Some((taken, finished)) = self.tell(done, cx) else {
            return;
        };
        self.after_others(window, cx);
        let with: [&dyn std::fmt::Display; 4] =
            [&kit.person, &taken.rows, &taken.changed, &taken.confirmed];
        let mut said = vec![tw("kits.taken", &with)];
        for (n, key) in [
            (taken.left, "review.taken.left"),
            (taken.missing, "review.taken.missing"),
        ] {
            if n > 0 {
                said.push(tw(key, &[&n]));
            }
        }
        let two = taken.newer.len();
        if two > 0 {
            said.push(tw("two.new", &[&two]));
        }
        if taken.left + taken.missing + two > 0 {
            self.say_bad(said.join(" "), cx);
        } else {
            self.say(said.join(" "), cx);
        }
        let when = When::done(kit.step);
        self.happened(
            when,
            &finished,
            std::slice::from_ref(&kit.language),
            window,
            cx,
        );
        if two > 0 {
            let o = self.open.as_ref();
            let other = o.filter(|o| *o.work.language() != kit.language);
            if let Some(at) = other.map(|o| o.work.document_index()) {
                self.show_document(at, kit.language.clone(), window, cx);
            }
            self.enter_page(Page::TwoVersions, window, cx);
        }
        cx.notify();
    }

    /// The rows and their matches, when something else than typing has changed segments.
    fn after_others(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.page;
        self.rows_changed(None, window, cx);
        self.load_matches(cx);
        if page != Page::Grid {
            // the keys go on working on the page
            self.page = page;
            self.focus.focus(window, cx);
        }
    }

    // ------------------------------------------------------------------ the page of the kits

    pub fn kits_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let (Some(o), Some(form)) = (&self.open, &self.kit_form) else {
            return div().into_any_element();
        };
        let look = self.look;
        let mut out: Vec<AnyElement> = Vec::new();
        let label = |key: &str| {
            div()
                .w(px(130.))
                .flex_none()
                .text_color(look.text2)
                .child(t(key))
        };
        let row = || div().pt_2().flex().gap_2().items_center();
        let parts = parts_of(o);
        let mut people: Vec<String> = parts.iter().filter_map(|(_, p)| p.clone()).collect();
        people.sort();
        people.dedup();
        out.push(
            row()
                .flex_wrap()
                .child(label("kits.for"))
                .child(
                    div()
                        .w(px(220.))
                        .child(Input::new(&form.person).small().aria_label(t("kits.for"))),
                )
                .children(people.into_iter().enumerate().map(|(i, name)| {
                    let label = name.clone();
                    Button::new(("kit-person", i))
                        .small()
                        .ghost()
                        .label(label)
                        .tooltip(t("kits.for.slices"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.kit_for(&name, window, cx);
                        }))
                }))
                .into_any_element(),
        );
        let steps = Step::ALL.map(|s| Self::role_name(Role::Works(s)));
        let at = Step::ALL.iter().position(|s| *s == form.step);
        let this = cx.entity().downgrade();
        out.push(
            row()
                .child(label("kits.step"))
                .child(
                    RadioGroup::horizontal("kit-step")
                        .children(
                            steps
                                .into_iter()
                                .enumerate()
                                .map(|(i, l)| Radio::new(("kit-step", i)).label(l)),
                        )
                        .selected_index(at)
                        .on_change(move |i, _, cx| {
                            let step = Step::ALL.get(*i).copied().unwrap_or(Step::Translator);
                            this.update(cx, |this, cx| {
                                this.change_kit(|form| form.step = step, cx);
                            })
                            .ok();
                        }),
                )
                .into_any_element(),
        );
        out.push(self.kit_parts(form, parts, cx));
        out.push(
            row()
                .child(label("kits.matches"))
                .child(Self::pick_one(
                    ("kit-lowest", 0),
                    t("kits.matches"),
                    form.lowest,
                    RATES.map(|r| (r, rate_name(r))),
                    |this, lowest, cx| this.change_kit(|form| form.lowest = lowest, cx),
                    cx,
                ))
                .into_any_element(),
        );
        out.push(
            row()
                .child(label("kits.kind"))
                .child(Self::pick_one(
                    ("kit-kind", 0),
                    t("kits.kind"),
                    form.kind,
                    KINDS.map(|(k, key)| (k, t(key))),
                    |this, kind, cx| this.change_kit(|form| form.kind = kind, cx),
                    cx,
                ))
                .into_any_element(),
        );
        let ready = !form.person.read(cx).value().trim().is_empty() && !form.parts.is_empty();
        out.push(
            div()
                .pt_4()
                .flex()
                .gap_2()
                .child(
                    Button::new("kit-make")
                        .primary()
                        .label(t("kits.make"))
                        .disabled(!ready || self.busy.is_some())
                        .on_click(cx.listener(|this, _, window, cx| this.ask_kit(window, cx))),
                )
                .child(
                    Button::new("kit-back")
                        .label(t("kits.back"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.ask_returned(None, window, cx);
                        })),
                )
                .into_any_element(),
        );
        out.extend(self.progress_bar(cx));
        let kits = o.work.kits().unwrap_or_default();
        if !kits.is_empty() {
            out.push(self.heading(t("kits.made.title")).pt_4().into_any_element());
        }
        for (i, kit) in kits.into_iter().enumerate() {
            out.push(self.kit_line(form, i, kit, cx));
        }
        let title = tw("kits.title", &[&language(o.work.language().code())]);
        self.framed_page(title, t("kits.help"), out, cx)
            .into_any_element()
    }

    fn kit_parts(
        &self,
        form: &KitForm,
        parts: Vec<(Part, Option<String>)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = self.look;
        let whole = |form: &KitForm, p: &Part| {
            p.slice.is_some()
                && form
                    .parts
                    .iter()
                    .any(|x| x.document == p.document && x.slice.is_none())
        };
        let rows = parts.into_iter().enumerate().map(|(i, (part, person))| {
            let in_it = form.parts.contains(&part);
            let covered = whole(form, &part);
            let label = match (&part.slice, &person) {
                (Some(slice), Some(person)) => {
                    format!("{} · {person}", tw("kits.slice", &[slice]))
                }
                (Some(slice), None) => tw("kits.slice", &[slice]),
                (None, _) => part.name.clone(),
            };
            let slice = part.slice.is_some();
            div().when(slice, |d| d.pl(px(24.))).child(
                Checkbox::new(("kit-part", i))
                    .label(label)
                    .checked(in_it || covered)
                    .on_change(cx.listener(move |this, on: &bool, _, cx| {
                        this.tick_part(&part, *on || covered, cx);
                    })),
            )
        });
        let rows: Vec<_> = rows.collect();
        div()
            .pt_3()
            .flex()
            .gap_2()
            .child(
                div()
                    .w(px(130.))
                    .flex_none()
                    .text_color(look.text2)
                    .child(t("kits.documents")),
            )
            .child(div().flex().flex_col().gap_1().children(rows))
            .into_any_element()
    }

    fn kit_line(&self, form: &KitForm, i: usize, kit: Kit, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let parts: Vec<String> = kit.parts.iter().map(Part::label).collect();
        let about = tw(
            "kits.line",
            &[&moment(kit.at), &kit.segments, &parts.join(", ")],
        );
        let back = match &kit.back {
            None => t("kits.line.away"),
            Some(b) => {
                let with: [&dyn std::fmt::Display; 3] = [&moment(b.at), &b.changed, &b.confirmed];
                let mut said = tw("kits.line.back", &with);
                if b.aside > 0 {
                    said.push(' ');
                    said += &tw("kits.line.two", &[&b.aside]);
                }
                said
            }
        };
        let sure = form.sure.as_ref() == Some(&kit.id);
        let (id, other) = (kit.id.clone(), kit.id.clone());
        let step = Self::role_name(Role::Works(kit.step));
        div()
            .py_2()
            .border_b_1()
            .border_color(look.border)
            .flex()
            .gap_3()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(format!(
                        "{} · {step} · {}",
                        kit.person,
                        language(kit.language.code())
                    )))
                    .child(self.hint(about))
                    .child(
                        div()
                            .text_color(if kit.back.is_some() {
                                look.text2
                            } else {
                                look.text3
                            })
                            .child(back),
                    ),
            )
            .child(
                Button::new(("kit-line-back", i))
                    .small()
                    .label(t("kits.line.take"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.ask_returned(Some(id.clone()), window, cx);
                    })),
            )
            .child(
                Button::new(("kit-forget", i))
                    .small()
                    .map(|b| if sure { b.danger() } else { b.ghost() })
                    .label(if sure {
                        t("kits.forget.sure")
                    } else {
                        t("new.files.remove")
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if sure && let Some(o) = &mut this.open {
                            let done = o.work.forget_kit(&other);
                            this.tell(done, cx);
                        }
                        let now = (!sure).then(|| other.clone());
                        this.change_kit(|form| form.sure = now, cx);
                    })),
            )
            .into_any_element()
    }

    // ------------------------------------------------------------------ two versions

    pub fn begin_versions(&mut self, cx: &mut Context<Self>) {
        let all = self.open.as_ref().map(|o| o.work.two_versions());
        let all = all.and_then(|all| self.tell(all, cx)).unwrap_or_default();
        self.two = TwoPage { all, sure: None };
    }

    /// What is under the grid when segments have two versions.
    pub fn versions_status(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let n = self.open.as_ref()?.work.with_two().len();
        if n == 0 {
            return None;
        }
        let said = tw("two.status", &[&n]);
        Some(
            div()
                .id("versions-status")
                .role(gpui_kit::Role::Button)
                .aria_label(said.clone())
                .cursor_pointer()
                .text_color(self.look.warning)
                .child(said)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.enter_page(Page::TwoVersions, window, cx);
                }))
                .into_any_element(),
        )
    }

    fn choose_versions(
        &mut self,
        these: &[Waiting],
        theirs: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(o) = &mut self.open else {
            return;
        };
        let done = o.work.choose(these, theirs);
        let Some((left, why)) = self.tell(done, cx) else {
            return;
        };
        self.after_others(window, cx);
        self.begin_versions(cx);
        if let Some(why) = why {
            self.say_bad(tw("two.left", &[&left, &why]), cx);
        }
        cx.notify();
    }

    pub fn two_versions_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(o) = &self.open else {
            return div().into_any_element();
        };
        let look = self.look;
        let mut out: Vec<AnyElement> = Vec::new();
        if self.two.all.is_empty() {
            let none = div().py_3().text_color(look.text3).child(t("two.none"));
            out.push(none.into_any_element());
        }
        for (i, two) in self.two.all.iter().take(SHOWN).enumerate() {
            out.push(self.versions_line(i, two, cx));
        }
        let more = self.two.all.len().saturating_sub(SHOWN);
        if more > 0 {
            out.push(
                self.hint(tw("two.more", &[&more]))
                    .pt_2()
                    .into_any_element(),
            );
        }
        if self.two.all.len() > 1 {
            let all = |theirs: bool, key: &str| {
                let sure = self.two.sure == Some(theirs);
                Button::new(("versions-all", usize::from(theirs)))
                    .map(|b| if sure { b.danger() } else { b })
                    .label(if sure { t("two.all.sure") } else { t(key) })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if !sure {
                            this.two.sure = Some(theirs);
                            return cx.notify();
                        }
                        let these: Vec<Waiting> =
                            this.two.all.iter().map(|t| t.waiting.clone()).collect();
                        this.choose_versions(&these, theirs, window, cx);
                    }))
            };
            out.push(
                div()
                    .pt_4()
                    .flex()
                    .gap_2()
                    .child(all(false, "two.all.here"))
                    .child(all(true, "two.all.theirs"))
                    .into_any_element(),
            );
        }
        let title = tw("two.title", &[&language(o.work.language().code())]);
        self.framed_page(title, t("two.help"), out, cx)
            .into_any_element()
    }

    fn versions_line(&self, i: usize, two: &Two, cx: &mut Context<Self>) -> AnyElement {
        let (look, show) = (self.look, self.settings.show());
        let w = &two.waiting;
        let here = two.here.as_ref();
        let now = here
            .and_then(|(s, _)| s.target().cloned())
            .unwrap_or_default();
        let plain = |text: &Text| shown([(Piece::Same, text)], show, look);
        let changed = difference(&w.text, &now);
        let source = match here {
            Some((s, _)) => plain(&s.source).into_any_element(),
            None => div().child(w.source.clone()).into_any_element(),
        };
        let by = here.and_then(|(s, _)| {
            let last = s.confirmed.iter().flatten().max_by_key(|c| c.at)?;
            Some(tw("two.here.by", &[&last.by, &moment(last.at)]))
        });
        let theirs = tw(
            if w.confirmed {
                "two.theirs.confirmed"
            } else {
                "two.theirs"
            },
            &[&w.by, &moment(w.at)],
        );
        let place = match here {
            Some((_, n)) => tw("two.place", &[&w.document, n]),
            None => tw("two.gone", &[&w.document]),
        };
        let side = |head: String, text: AnyElement, button: Option<Button>| {
            div()
                .flex_1()
                .min_w_0()
                .p_2()
                .rounded(px(4.))
                .bg(look.panel)
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_size(px(11.)).text_color(look.text3).child(head))
                .child(div().flex_1().child(text))
                .children(button.map(|b| div().pt_1().flex().child(b)))
        };
        let choose = |theirs: bool, key: &str| {
            let one = w.clone();
            Button::new((if theirs { "take-theirs" } else { "keep-here" }, i))
                .small()
                .label(t(key))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.choose_versions(std::slice::from_ref(&one), theirs, window, cx);
                }))
        };
        let go = here.map(|(s, _)| {
            let (id, document) = (s.id, w.document.clone());
            Button::new(("versions-go", i))
                .small()
                .ghost()
                .label(t("two.go"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let o = this.open.as_ref();
                    let at = o.and_then(|o| {
                        let mut all = o.work.documents().iter();
                        all.position(|d| d.name == document)
                    });
                    if let Some(at) = at {
                        this.leave_page(window, cx);
                        this.go_to_segment(at, id, window, cx);
                    }
                }))
        });
        let pieces = changed.pieces.iter().map(|(p, t)| (*p, t));
        div()
            .py_3()
            .border_b_1()
            .border_color(look.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().text_color(look.text3).child(place))
                    .children(go),
            )
            .child(div().pb_2().child(source))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(side(
                        by.unwrap_or_else(|| t("two.here")),
                        plain(&now).into_any_element(),
                        Some(choose(false, "two.keep")),
                    ))
                    .child(side(
                        theirs,
                        shown(pieces, show, look).into_any_element(),
                        here.map(|_| choose(true, "two.take")),
                    )),
            )
            .into_any_element()
    }
}

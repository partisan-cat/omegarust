// SPDX-License-Identifier: GPL-3.0-or-later
//! How long translations may be: the page with the text styles and the rules of a project, and what stands under a
//! translation about its width.

use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use gpui_kit::{
    component::{
        Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Text,
    files::write_whole,
    limits::{About, From as Of, Gives, LimitRule, Limits, Measured, Measurer, Room, Style},
};

use crate::{
    editor::{Editor, Open},
    look::Look,
    texts::{language, t, tw},
};

/// A text style, being written.
struct StyleForm {
    name: Entity<InputState>,
    /// The size, the width of the box and its lines.
    numbers: [Entity<InputState>; 3],
    /// The font, and the fonts of some languages.
    style: Style,
}

/// A rule, being written.
struct RuleForm {
    pattern: Entity<InputState>,
    limit: Entity<InputState>,
    rule: LimitRule,
}

/// The page, while it is open.
pub struct LimitsPage {
    styles: Vec<StyleForm>,
    rules: Vec<RuleForm>,
    /// A text to try the styles on.
    sample: Entity<InputState>,
    /// The styles as they are written now, with their fonts.
    measurer: Option<Measurer>,
    /// For each rule: so many segments of the document in sight, and one of them.
    fits: Vec<(usize, String)>,
    subscriptions: Vec<Subscription>,
}

/// The folders where fonts are looked for, besides their own path.
fn folders(project: &Path) -> Vec<PathBuf> {
    project
        .parent()
        .map(Path::to_path_buf)
        .into_iter()
        .collect()
}

impl Open {
    /// Reads the fonts of the text styles, for the open language.
    pub fn load_measurer(&mut self) -> omegaq_core::Result<()> {
        let limits = self.work.limits()?;
        self.measurer = (!limits.styles.is_empty()).then(|| {
            let folders = folders(self.work.path());
            Arc::new(Measurer::open(&limits, self.work.language(), &folders))
        });
        Ok(())
    }
}

/// What stands under a translation about its width: the text, and whether it is too much or nearly.
pub fn width_note(measured: &Measured, look: Look) -> (String, Rgba) {
    let m = match measured {
        Measured::NoStyle(style) => return (tw("limits.no_style", &[style]), look.warning),
        Measured::NoFont(_, font) => {
            return (tw("limits.no_font", &[&file_name(font)]), look.warning);
        }
        Measured::Known(m) => m,
    };
    let mut said = match m.max_width {
        Some(max) => tw("limits.px.of", &[&m.width, &max]),
        None => tw("limits.px", &[&m.width]),
    };
    if m.over_by() > 0 {
        said = format!("{said} (+{})", m.over_by());
    }
    match m.max_lines {
        Some(max) if max > 1 || m.lines > max => {
            said = format!("{said}, {}", tw("limits.lines.of", &[&m.lines, &max]));
        }
        None if m.lines > 1 => said = format!("{said}, {}", tw("limits.lines", &[&m.lines])),
        _ => {}
    }
    if !m.lacks.is_empty() {
        let letters: String = m.lacks.iter().collect();
        said = format!("{said}, {}", tw("limits.lacks", &[&letters]));
    }
    let near = |max: u32| u64::from(m.width) * 10 >= u64::from(max) * 9;
    let colour = if m.is_over() || !m.lacks.is_empty() {
        look.error_text
    } else if m.max_lines == Some(1) && m.max_width.is_some_and(near) {
        look.warning
    } else {
        look.text2
    };
    (said, colour)
}

fn file_name(font: &str) -> String {
    let name = font.rsplit(['/', '\\']).next();
    name.unwrap_or_default().to_owned()
}

impl LimitsPage {
    fn new(window: &mut Window, cx: &mut Context<Editor>) -> Self {
        let mut page = Self {
            styles: Vec::new(),
            rules: Vec::new(),
            sample: cx.new(|cx| InputState::new(window, cx).placeholder(t("limits.try.example"))),
            measurer: None,
            fits: Vec::new(),
            subscriptions: Vec::new(),
        };
        let sample = page.sample.clone();
        page.watch(&sample, cx);
        page
    }

    /// What is typed is tried at once.
    fn watch(&mut self, input: &Entity<InputState>, cx: &mut Context<Editor>) {
        let new = cx.subscribe(input, |this, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                this.renew_limits(cx);
            }
        });
        self.subscriptions.push(new);
    }

    fn input(
        &mut self,
        value: String,
        example: &str,
        window: &mut Window,
        cx: &mut Context<Editor>,
    ) -> Entity<InputState> {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(value)
                .placeholder(example.to_owned())
        });
        self.watch(&input, cx);
        input
    }

    fn add_style(&mut self, style: Style, window: &mut Window, cx: &mut Context<Editor>) {
        let of = |n: Option<u32>| n.map(|n| n.to_string()).unwrap_or_default();
        let any = t("limits.any");
        let form = StyleForm {
            name: self.input(style.name.clone(), &t("limits.name.example"), window, cx),
            numbers: [
                self.input(style.size.to_string(), "", window, cx),
                self.input(of(style.width), &any, window, cx),
                self.input(of(style.lines), &any, window, cx),
            ],
            style,
        };
        self.styles.push(form);
    }

    fn add_rule(&mut self, rule: LimitRule, window: &mut Window, cx: &mut Context<Editor>) {
        let limit = rule.limit.map(|n| n.to_string()).unwrap_or_default();
        let form = RuleForm {
            pattern: self.input(rule.pattern.clone(), "", window, cx),
            limit: self.input(limit, "", window, cx),
            rule,
        };
        self.rules.push(form);
    }

    fn set(&mut self, limits: Limits, window: &mut Window, cx: &mut Context<Editor>) {
        for style in limits.styles {
            self.add_style(style, window, cx);
        }
        for rule in limits.rules {
            self.add_rule(rule, window, cx);
        }
    }

    /// The styles and rules as they are written now.
    fn written(&self, cx: &App) -> Limits {
        let value = |s: &Entity<InputState>| s.read(cx).value().trim().to_owned();
        // what is no number is 0, which is told as wrong
        let number = |s: &Entity<InputState>| {
            let value = value(s);
            (!value.is_empty()).then(|| value.parse().unwrap_or(0))
        };
        let styles = self.styles.iter().map(|f| Style {
            name: value(&f.name),
            size: number(&f.numbers[0]).unwrap_or(0),
            width: number(&f.numbers[1]),
            lines: number(&f.numbers[2]),
            ..f.style.clone()
        });
        let rules = self.rules.iter().map(|f| LimitRule {
            pattern: value(&f.pattern),
            limit: number(&f.limit).filter(|_| f.rule.gives != Gives::Style),
            ..f.rule.clone()
        });
        Limits {
            // one that was only begun
            styles: styles
                .filter(|s| !(s.name.is_empty() && s.font.is_empty()))
                .collect(),
            rules: rules.collect(),
        }
    }
}

/// Puts what was chosen on the page.
type Set<T> = Rc<dyn Fn(&mut LimitsPage, T)>;

/// The same, in one of the rules.
fn of_rule<T: 'static>(i: usize, set: fn(&mut LimitRule, T)) -> Set<T> {
    Rc::new(move |page, value| {
        if let Some(form) = page.rules.get_mut(i) {
            set(&mut form.rule, value);
        }
    })
}

impl Editor {
    pub fn begin_limits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let read = self.open.as_ref().map(|o| o.work.limits());
        let Some(limits) = read.and_then(|r| self.tell(r, cx)) else {
            return;
        };
        let mut page = LimitsPage::new(window, cx);
        page.set(limits, window, cx);
        self.limits = Some(page);
        self.renew_limits(cx);
    }

    /// Tries what is written now: how many segments each rule is for, and the fonts.
    fn renew_limits(&mut self, cx: &mut Context<Self>) {
        let (Some(page), Some(o)) = (&mut self.limits, &self.open) else {
            return;
        };
        let written = page.written(cx);
        let document = o
            .work
            .document()
            .map(|d| d.name.clone())
            .unwrap_or_default();
        let fits = written.rules.iter().map(|rule| {
            let one = Limits {
                styles: Vec::new(),
                rules: vec![rule.clone()],
            };
            let finder = one.finder();
            let mut count = 0;
            let mut example = String::new();
            for s in o.work.segments().iter().filter(|s| !s.header) {
                let about = About {
                    document: &document,
                    name: &s.name,
                    context: &s.context,
                    notes: &s.notes,
                };
                let mut room = Room::default();
                finder.room(about, &mut room);
                if !room.is_empty() || finder.characters(about).is_some() {
                    count += 1;
                    if example.is_empty() {
                        let name = if s.name.is_empty() {
                            &s.context
                        } else {
                            &s.name
                        };
                        example = name.chars().take(40).collect();
                    }
                }
            }
            (count, example)
        });
        page.fits = fits.collect();
        let folders = folders(o.work.path());
        page.measurer = (!written.styles.is_empty())
            .then(|| Measurer::open(&written, o.work.language(), &folders));
        cx.notify();
    }

    /// Keeps what is written on the page. Whether the page can be left.
    pub fn keep_limits(&mut self, cx: &mut Context<Self>) -> bool {
        let (Some(page), Some(o)) = (&self.limits, &mut self.open) else {
            return true;
        };
        let limits = page.written(cx);
        let done = limits.check().and_then(|()| {
            if o.work.limits()? != limits {
                o.work.set_limits(&limits)?;
            }
            o.load_measurer()
        });
        if self.tell(done, cx).is_none() {
            return false;
        }
        self.limits = None;
        if self.quality.is_some() {
            self.run_quality(cx);
        }
        true
    }

    fn change_limits(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut LimitsPage)) {
        if let Some(page) = &mut self.limits {
            change(page);
        }
        self.renew_limits(cx);
    }

    /// A button with a list to choose from.
    fn choice<T: Clone + PartialEq + 'static>(
        id: impl Into<ElementId>,
        name: String,
        now: &T,
        all: Vec<(T, String)>,
        set: Set<T>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = all.iter().find(|(v, _)| v == now).map(|(_, l)| l.clone());
        let label = label.unwrap_or_else(|| t("limits.choose"));
        let (this, now) = (cx.entity().downgrade(), now.clone());
        Button::new(id)
            .small()
            .label(label.clone())
            .accessibility_label(format!("{name}: {label}"))
            .tooltip(name)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu: PopupMenu, _, _| {
                for (value, label) in all.clone() {
                    let (this, set) = (this.clone(), Rc::clone(&set));
                    let on = value == now;
                    menu = menu.item(PopupMenuItem::new(label).checked(on).on_click(
                        move |_, _, cx| {
                            let (set, value) = (Rc::clone(&set), value.clone());
                            this.update(cx, |this, cx| {
                                this.change_limits(cx, |page| set(page, value));
                            })
                            .ok();
                        },
                    ));
                }
                menu.scrollable(true).max_h(px(460.))
            })
            .into_any_element()
    }

    /// Asks for the font of a style; with a code, for the font that this language has instead.
    fn choose_font(
        &mut self,
        at: usize,
        code: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_files(
            t("limits.font.choose"),
            false,
            move |this, files, _, cx| {
                let Some(file) = files.first() else {
                    return;
                };
                let font = file.to_string_lossy().into_owned();
                this.change_limits(cx, |page| {
                    if let Some(form) = page.styles.get_mut(at) {
                        match code {
                            Some(code) => {
                                form.style.fonts.insert(code, font);
                            }
                            None => form.style.font = font,
                        }
                    }
                });
            },
            window,
            cx,
        );
    }

    pub fn limits_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let (Some(page), Some(o)) = (&self.limits, &self.open) else {
            return div().into_any_element();
        };
        let look = self.look;
        let mut parts: Vec<AnyElement> = Vec::new();
        parts.push(self.heading(t("limits.styles")).into_any_element());
        parts.push(self.hint(t("limits.styles.help")).into_any_element());
        for (i, form) in page.styles.iter().enumerate() {
            parts.push(self.style_form(i, form, o.work.language().code(), page, cx));
        }
        parts.push(
            div()
                .pt_2()
                .flex()
                .gap_2()
                .child(
                    Button::new("style-add")
                        .small()
                        .label(t("limits.styles.add"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(page) = &mut this.limits {
                                let style = Style {
                                    size: 16,
                                    ..Style::default()
                                };
                                page.add_style(style, window, cx);
                            }
                            this.renew_limits(cx);
                        })),
                )
                .into_any_element(),
        );
        if !page.styles.is_empty() {
            parts.push(
                div()
                    .pt_3()
                    .child(div().pb_1().text_color(look.text2).child(t("limits.try")))
                    .child(Input::new(&page.sample).small().aria_label(t("limits.try")))
                    .into_any_element(),
            );
        }
        parts.push(self.heading(t("limits.rules")).into_any_element());
        parts.push(self.hint(t("limits.rules.help")).into_any_element());
        for (i, form) in page.rules.iter().enumerate() {
            parts.push(self.limit_rule_form(i, form, page, cx));
        }
        parts.push(
            div()
                .pt_2()
                .flex()
                .child(
                    Button::new("limit-rule-add")
                        .small()
                        .label(t("limits.rules.add"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(page) = &mut this.limits {
                                let first = page.styles.first();
                                let first = first.map(|s| s.name.read(cx).value().to_string());
                                let rule = LimitRule {
                                    gives: if first.is_some() {
                                        Gives::Style
                                    } else {
                                        Gives::Characters
                                    },
                                    style: first.unwrap_or_default(),
                                    ..LimitRule::default()
                                };
                                page.add_rule(rule, window, cx);
                            }
                            this.renew_limits(cx);
                        })),
                )
                .into_any_element(),
        );
        parts.push(self.limits_buttons(cx));
        parts.push(self.hint(t("limits.files.help")).pt_1().into_any_element());
        self.framed_page(t("limits.title"), t("limits.help"), parts, cx)
            .into_any_element()
    }

    fn limits_buttons(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .pt_4()
            .flex()
            .gap_2()
            .child(
                Button::new("limits-done")
                    .small()
                    .primary()
                    .label(t("page.back"))
                    .on_click(cx.listener(|this, _, window, cx| this.leave_page(window, cx))),
            )
            .child(
                Button::new("limits-in")
                    .small()
                    .label(t("limits.open"))
                    .on_click(cx.listener(|this, _, window, cx| this.open_limits(window, cx))),
            )
            .child(
                Button::new("limits-out")
                    .small()
                    .label(t("limits.save"))
                    .on_click(cx.listener(|this, _, window, cx| this.save_limits(window, cx))),
            )
            .into_any_element()
    }

    /// A field with its name above it.
    fn small_field(&self, key: &str, wide: Option<f32>, field: impl IntoElement) -> Div {
        div()
            .when_some(wide, |d, w| d.w(px(w)).flex_none())
            .when(wide.is_none(), |d| d.flex_1().min_w_0())
            .child(self.hint(t(key)))
            .child(field)
    }

    fn style_form(
        &self,
        i: usize,
        form: &StyleForm,
        code: &str,
        page: &LimitsPage,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = self.look;
        let input = |state: &Entity<InputState>, key: &str| {
            Input::new(state)
                .small()
                .aria_label(t(key))
                .into_any_element()
        };
        let font = |id: &'static str, font: &str, code: Option<String>, cx: &mut Context<Self>| {
            let label = if font.is_empty() {
                t("limits.font.none")
            } else {
                file_name(font)
            };
            let tip = if font.is_empty() {
                t("limits.font.choose")
            } else {
                font.to_owned()
            };
            Button::new((id, i))
                .small()
                .label(label)
                .tooltip(tip)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.choose_font(i, code.clone(), window, cx);
                }))
        };
        let own = form.style.fonts.get(code).cloned();
        // the text to try, or how it is with the font
        let name = form.name.read(cx).value().trim().to_owned();
        let sample = page.sample.read(cx).value();
        let room = Room {
            style: Some(name.clone()),
            width: None,
        };
        let measured = page.measurer.as_ref();
        let measured = measured.filter(|_| !name.is_empty());
        let measured = measured.and_then(|m| m.measure(&Text::from(sample.as_ref()), &room));
        let note = measured
            .filter(|m| match m {
                Measured::Known(_) => !sample.is_empty(),
                Measured::NoFont(_, font) => !font.is_empty(),
                Measured::NoStyle(_) => true,
            })
            .map(|m| width_note(&m, look));
        let name_of_language = language(code);
        div()
            .py_2()
            .border_b_1()
            .border_color(look.border)
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap_2()
                    .child(self.small_field("limits.name", None, input(&form.name, "limits.name")))
                    .child(self.small_field(
                        "limits.font",
                        Some(220.),
                        font("font", &form.style.font, None, cx),
                    ))
                    .children(
                        ["limits.size", "limits.width", "limits.box_lines"]
                            .into_iter()
                            .zip(&form.numbers)
                            .map(|(key, state)| {
                                self.small_field(key, Some(84.), input(state, key))
                            }),
                    )
                    .child(
                        Button::new(("style-remove", i))
                            .small()
                            .ghost()
                            .icon(Icon::empty().path("icons/x.svg"))
                            .accessibility_label(tw("limits.styles.remove", &[&name]))
                            .tooltip(tw("limits.styles.remove", &[&name]))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.change_limits(cx, |page| {
                                    page.styles.remove(i);
                                });
                            })),
                    ),
            )
            .child(
                div()
                    .pt_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(match &own {
                        Some(own) => div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(self.hint(tw("limits.font.for", &[&name_of_language])))
                            .child(font("font-own", own, Some(code.to_owned()), cx))
                            .child({
                                let code = code.to_owned();
                                Button::new(("font-same", i))
                                    .xsmall()
                                    .ghost()
                                    .label(t("limits.font.same"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let code = code.clone();
                                        this.change_limits(cx, |page| {
                                            if let Some(form) = page.styles.get_mut(i) {
                                                form.style.fonts.remove(&code);
                                            }
                                        });
                                    }))
                            }),
                        None => div().child({
                            let code = code.to_owned();
                            Button::new(("font-other", i))
                                .xsmall()
                                .ghost()
                                .label(tw("limits.font.other", &[&name_of_language]))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.choose_font(i, Some(code.clone()), window, cx);
                                }))
                        }),
                    })
                    .child(div().flex_1())
                    .children(note.map(|(said, colour)| div().text_color(colour).child(said))),
            )
            .into_any_element()
    }

    fn limit_rule_form(
        &self,
        i: usize,
        form: &RuleForm,
        page: &LimitsPage,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = self.look;
        let rule = &form.rule;
        let gives = Gives::ALL.map(|g| (g, t(&format!("limits.gives.{}", g.name()))));
        let gives = Self::choice(
            ("rule-gives", i),
            t("limits.rule.gives"),
            &rule.gives,
            gives.to_vec(),
            of_rule(i, |r, g| r.gives = g),
            cx,
        );
        let from = Of::ALL.map(|f| (f, t(&format!("limits.from.{}", f.name()))));
        let from = Self::choice(
            ("rule-from", i),
            t("limits.rule.from"),
            &rule.from,
            from.to_vec(),
            of_rule(i, |r, f| r.from = f),
            cx,
        );
        let styles = page.styles.iter().map(|s| {
            let name = s.name.read(cx).value().trim().to_owned();
            (name.clone(), name)
        });
        let styles: Vec<_> = styles.filter(|(n, _)| !n.is_empty()).collect();
        let style = (rule.gives == Gives::Style).then(|| {
            let name = t("limits.rule.style");
            let set = of_rule(i, |r, s| r.style = s);
            Self::choice(("rule-style", i), name, &rule.style, styles, set, cx)
        });
        let mut documents = vec![(String::new(), t("limits.documents.all"))];
        if let Some(o) = &self.open {
            let all = o.work.documents().iter();
            documents.extend(all.map(|d| (d.name.clone(), d.name.clone())));
        }
        let several = documents.len() > 2 || !rule.document.is_empty();
        let document = several.then(|| {
            let name = t("limits.documents");
            let set = of_rule(i, |r, d| r.document = d);
            Self::choice(
                ("rule-document", i),
                name,
                &rule.document,
                documents,
                set,
                cx,
            )
        });
        let input = |state: &Entity<InputState>, key: &str| {
            Input::new(state)
                .small()
                .aria_label(t(key))
                .into_any_element()
        };
        let own = LimitRule {
            pattern: form.pattern.read(cx).value().trim().to_owned(),
            limit: form.limit.read(cx).value().trim().parse().ok(),
            ..rule.clone()
        };
        let (count, example) = page.fits.get(i).cloned().unwrap_or_default();
        let (said, colour) = match own.check() {
            Err(e) => (e.to_string(), look.warning),
            Ok(()) if example.is_empty() => (tw("limits.fits", &[&count]), look.text3),
            Ok(()) => (tw("limits.fits.as", &[&count, &example]), look.text3),
        };
        let usual = own.pattern.is_empty() && rule.from != Of::All && rule.gives != Gives::Style;
        let said = if usual {
            format!("{} {said}", t("limits.usual"))
        } else {
            said
        };
        div()
            .py_2()
            .border_b_1()
            .border_color(look.border)
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap_2()
                    .child(self.small_field("limits.rule.gives", Some(150.), gives))
                    .children(style.map(|s| self.small_field("limits.rule.style", Some(130.), s)))
                    .when(rule.gives != Gives::Style, |d| {
                        let key = if rule.from == Of::All {
                            "limits.rule.number"
                        } else {
                            "limits.rule.number.found"
                        };
                        d.child(self.small_field(key, Some(130.), input(&form.limit, key)))
                    })
                    .child(self.small_field("limits.rule.from", Some(170.), from))
                    .when(rule.from != Of::All, |d| {
                        let key = "limits.rule.pattern";
                        d.child(self.small_field(key, None, input(&form.pattern, key)))
                    })
                    .when(rule.from == Of::All, |d| d.child(div().flex_1()))
                    .child(
                        Button::new(("limit-rule-remove", i))
                            .small()
                            .ghost()
                            .icon(Icon::empty().path("icons/x.svg"))
                            .accessibility_label(t("limits.rules.remove"))
                            .tooltip(t("limits.rules.remove"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.change_limits(cx, |page| {
                                    page.rules.remove(i);
                                });
                            })),
                    ),
            )
            .child(
                div()
                    .pt_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(document)
                    .child(self.hint(said).text_color(colour)),
            )
            .into_any_element()
    }

    /// Styles and rules from a file, also the Java version's `text-styles.json`. They come after those that are there;
    /// a style takes the place of one with its name.
    fn open_limits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_files(
            t("limits.open"),
            false,
            |this, files, window, cx| {
                let read = files.first().map(|f| Limits::read(f));
                let Some(new) = read.and_then(|r| this.tell(r, cx)) else {
                    return;
                };
                let Some(mut all) = this.limits.as_ref().map(|page| page.written(cx)) else {
                    return;
                };
                let same = |a: &Style, b: &Style| a.name.to_lowercase() == b.name.to_lowercase();
                all.styles
                    .retain(|s| !new.styles.iter().any(|n| same(s, n)));
                all.rules.retain(|r| !new.rules.contains(r));
                all.styles.extend(new.styles);
                all.rules.extend(new.rules);
                let mut page = LimitsPage::new(window, cx);
                page.set(all, window, cx);
                this.limits = Some(page);
                this.renew_limits(cx);
            },
            window,
            cx,
        );
    }

    fn save_limits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(o), Some(page)) = (&self.open, &self.limits) else {
            return;
        };
        let folder = o.work.path().parent().unwrap_or(Path::new("")).to_owned();
        let json = page.written(cx).written();
        self.ask_new_file(
            &folder,
            "text-styles.json",
            move |this, path: PathBuf, _, cx| {
                let done = write_whole(&path, json.as_bytes());
                if this.tell(done, cx).is_some() {
                    this.say_with_file(tw("export.done", &[&path.display()]), &path, cx);
                }
            },
            window,
            cx,
        );
    }
}

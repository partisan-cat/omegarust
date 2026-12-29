// SPDX-License-Identifier: GPL-3.0-or-later
//! A new project, in four steps that can be gone through in any order; and templates, which fill all of them in.

use std::{path::PathBuf, time::Duration};

use gpui_kit::{
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
        radio::{Radio, RadioGroup},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Language,
    actions::{Action, When},
    customer::customer,
    files::file_name,
    library::{
        Kind, Library, Made, Making, Pretranslation, Resource, Template, name_of, step_name,
    },
    project::{Details, Overwrite},
    queries::QuerySheet,
    screenshots::Screenshots,
    workflow::{Role, Step},
};

use crate::{
    actions::Whose,
    commands::Command,
    dashboard::read_moment,
    editor::Editor,
    pages::Coming,
    platforms::PlatformRows,
    querywindow::For,
    start::{languages, names},
    texts::{language, t, tw},
    work::Work,
};

/// A step of the form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Project,
    Documents,
    Resources,
    Work,
}

impl Part {
    const ALL: [Self; 4] = [Self::Project, Self::Documents, Self::Resources, Self::Work];

    fn name(self) -> String {
        t(match self {
            Self::Project => "new.part.project",
            Self::Documents => "new.part.documents",
            Self::Resources => "new.part.resources",
            Self::Work => "new.part.work",
        })
    }

    fn after(self, by: isize) -> Option<Self> {
        let at = Self::ALL.iter().position(|p| *p == self)?;
        Self::ALL.get(at.checked_add_signed(by)?).copied()
    }
}

/// The new project being filled in.
pub struct NewProject {
    part: Part,
    name: Entity<InputState>,
    source: Entity<InputState>,
    targets: Entity<InputState>,
    /// Client, subject, domain and description.
    details: [Entity<InputState>; 4],
    deadline: Entity<InputState>,
    pub platforms: PlatformRows,
    /// Where it goes; `None`: beside its first document.
    path: Option<PathBuf>,
    /// How new TMs and term bases are called.
    patterns: [Entity<InputState>; 3],
    /// What the fields of the form do not hold.
    template: Template,
    templates: Vec<Template>,
    /// Somebody pressed Delete once.
    deleting: bool,
    /// The TMs and term bases of the library.
    library: [Vec<Resource>; 2],
    _subscriptions: Vec<Subscription>,
}

/// The name for a template that is being saved.
pub struct TemplateName {
    state: Entity<InputState>,
    _subscription: Subscription,
}

/// The lowest rates to choose from.
pub const RATES: [u8; 7] = [102, 101, 100, 95, 85, 75, 60];
pub const CONFIRM: [u8; 4] = [0, 102, 101, 100];

pub fn rate_name(rate: u8) -> String {
    match rate {
        0 => t("fill.confirm.none"),
        102 => t("fill.rate.102"),
        101 => t("fill.rate.101"),
        100 => t("fill.rate.100"),
        rate => tw("fill.rate.fuzzy", &[&rate]),
    }
}

impl Editor {
    /// The library: the folder that the person chose, or one among their documents.
    pub fn library(&self) -> Library {
        let chosen = self.settings.library.clone();
        Library::new(chosen.unwrap_or_else(|| {
            let documents = dirs::document_dir().or_else(dirs::home_dir);
            let name = customer().map_or("OmegaQ", |c| &c.name);
            documents
                .unwrap_or_default()
                .join(format!("{name} Library"))
        }))
    }

    pub fn begin_new_project(
        &mut self,
        files: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let library = self.library();
        let read = [Kind::Tm, Kind::Terms].map(|kind| library.list(kind));
        let resources = read.map(|r| self.tell(r, cx).unwrap_or_default());
        let templates = self.tell(library.templates(), cx).unwrap_or_default();
        let mut new =
            |placeholder: String| cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let mut project = NewProject {
            part: Part::Project,
            name: new(t("new.name")),
            source: new(t("new.source.example")),
            targets: new(t("new.targets.example")),
            details: [(); 4].map(|()| new(String::new())),
            deadline: new(t("details.deadline.example")),
            platforms: PlatformRows::default(),
            path: None,
            patterns: [(); 3].map(|()| new(String::new())),
            template: Template {
                tms: self.settings.new_tms.clone(),
                terms: self.settings.new_terms.clone(),
                ..Template::default()
            },
            templates,
            deleting: false,
            library: resources,
            _subscriptions: Vec::new(),
        };
        let boxes = [
            &project.name,
            &project.source,
            &project.targets,
            &project.deadline,
        ];
        let boxes = boxes.into_iter().chain(&project.patterns);
        let again = boxes.map(|state| {
            cx.subscribe(state, |_, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    cx.notify();
                }
            })
        });
        project._subscriptions = again.collect();
        let of = &project.template;
        let patterns = [&of.tms, &of.terms, &of.master];
        for (state, making) in project.patterns.iter().zip(patterns) {
            state.update(cx, |s, cx| s.set_value(making.pattern.clone(), window, cx));
        }
        project.name.update(cx, |s, cx| s.focus(window, cx));
        self.new_project = Some(project);
        self.saving_template = None;
        self.coming = Some(Coming::new(window, cx));
        self.new_files(files, window, cx);
        // what a customer begins with; the documents know better which languages they have
        if let Some(mut usual) = customer().and_then(|c| c.project.clone())
            && let Some(new) = &self.new_project
        {
            if !new.source.read(cx).value().is_empty() {
                usual.source.clear();
            }
            if !new.targets.read(cx).value().is_empty() {
                usual.targets.clear();
            }
            usual.name.clear();
            self.fill_in(usual, window, cx);
        }
        // what the documents did not say is as in the last project
        if let Some(new) = &self.new_project {
            for (state, last) in [
                (&new.source, &self.settings.source),
                (&new.targets, &self.settings.targets),
            ] {
                if state.read(cx).value().is_empty() {
                    state.update(cx, |s, cx| s.set_value(last.clone(), window, cx));
                }
            }
        }
        cx.notify();
    }

    /// Adds documents to the new project; what they say about their languages fills the empty boxes.
    pub fn new_files(&mut self, files: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.new_languages(cx);
        let (Some(new), Some(coming)) = (&self.new_project, &mut self.coming) else {
            return;
        };
        let (known_source, known_targets) = known;
        let before = coming.files.len();
        for file in files {
            let stem = file.file_stem().map(|n| n.to_string_lossy().into_owned());
            let Some(facts) = coming.add(file, &known_source, &known_targets, cx) else {
                continue;
            };
            let (source, target) = (facts.source.clone(), facts.target.clone());
            // an English PO says that it is in English: nobody translates into that
            let known: Option<Language> = match &source {
                Some(source) => Some(source.clone()),
                None => self.settings.source.parse().ok(),
            };
            let target = target.filter(|t| known.as_ref().is_none_or(|s| !s.same_base(t)));
            let mut fill = |state: &Entity<InputState>, text: Option<String>| {
                if let Some(text) = text
                    && state.read(cx).value().is_empty()
                {
                    state.update(cx, |s, cx| s.set_value(text, window, cx));
                }
            };
            fill(&new.name, stem);
            fill(&new.source, source.map(|l| l.to_string()));
            fill(&new.targets, target.map(|l| l.to_string()));
        }
        if let Some(table) = coming.first_table(before) {
            self.look_at(table, cx);
        }
        self.renew_sample(window, cx);
        cx.notify();
    }

    /// The languages typed for a new project, or those of the last one.
    pub fn new_languages(&self, cx: &App) -> (Language, Vec<Language>) {
        let typed = |state: Option<&Entity<InputState>>, last: &str| {
            let value = state.map(|s| s.read(cx).value()).unwrap_or_default();
            let of = languages(&value).unwrap_or_default();
            if of.is_empty() {
                languages(last).unwrap_or_default()
            } else {
                of
            }
        };
        let new = self.new_project.as_ref();
        let source = typed(new.map(|n| &n.source), &self.settings.source);
        let targets = typed(new.map(|n| &n.targets), &self.settings.targets);
        let source = source.into_iter().next();
        (source.unwrap_or_else(Language::english), targets)
    }

    fn project_path(&self, cx: &App) -> Option<PathBuf> {
        let new = self.new_project.as_ref()?;
        if new.path.is_some() {
            return new.path.clone();
        }
        let folder = self.coming.as_ref()?.files.first()?.0.parent()?;
        Some(folder.join(project_file(&new.name.read(cx).value())))
    }

    // ------------------------------------------------------------------ templates

    /// All that is filled in, but for the name and the documents.
    fn new_template(&self, cx: &App) -> Option<Template> {
        let (new, coming) = (self.new_project.as_ref()?, self.coming.as_ref()?);
        let of = |state: &Entity<InputState>| state.read(cx).value().trim().to_owned();
        let codes = |typed: &str| -> Vec<String> {
            let all = languages(typed).unwrap_or_default().into_iter();
            all.map(|l| l.to_string()).collect()
        };
        let [client, subject, domain, description] = &new.details;
        let making = |making: &Making, pattern: &Entity<InputState>| Making {
            new: making.new,
            pattern: of(pattern),
        };
        let mut out = Template {
            details: Details {
                client: of(client),
                subject: of(subject),
                domain: of(domain),
                description: of(description),
            },
            platforms: new.platforms.read(cx),
            source: codes(&of(&new.source)).pop().unwrap_or_default(),
            targets: codes(&of(&new.targets)),
            tms: making(&new.template.tms, &new.patterns[0]),
            terms: making(&new.template.terms, &new.patterns[1]),
            master: making(&new.template.master, &new.patterns[2]),
            ..new.template.clone()
        };
        coming.give(&mut out);
        Some(out)
    }

    /// Begins a new project with a template of the library.
    pub fn new_from_template(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.close_project(window, cx);
        self.begin_new_project(Vec::new(), window, cx);
        self.take_template(name, window, cx);
    }

    fn take_template(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(new) = &mut self.new_project else {
            return;
        };
        new.deleting = false;
        let Some(template) = new.templates.iter().find(|t| t.name == name).cloned() else {
            return;
        };
        self.fill_in(template, window, cx);
    }

    /// Fills in what a template says.
    fn fill_in(&mut self, template: Template, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(new), Some(coming)) = (&mut self.new_project, &mut self.coming) else {
            return;
        };
        let mut set = |state: &Entity<InputState>, text: &str| {
            state.update(cx, |s, cx| s.set_value(text.to_owned(), window, cx));
        };
        if !template.source.is_empty() {
            set(&new.source, &template.source);
        }
        if !template.targets.is_empty() {
            set(&new.targets, &template.targets.join(", "));
        }
        let d = &template.details;
        for (state, text) in
            new.details
                .iter()
                .zip([&d.client, &d.subject, &d.domain, &d.description])
        {
            set(state, text);
        }
        set(&new.patterns[0], &template.tms.pattern);
        set(&new.patterns[1], &template.terms.pattern);
        set(&new.patterns[2], &template.master.pattern);
        new.platforms = PlatformRows::new(&template.platforms, window, cx);
        coming.take(&template, cx);
        new.template = template;
        self.renew_sample(window, cx);
        self.try_cuts(cx);
        cx.notify();
    }

    fn delete_template(&mut self, cx: &mut Context<Self>) {
        let library = self.library();
        let Some(new) = &mut self.new_project else {
            return;
        };
        if !std::mem::replace(&mut new.deleting, true) {
            return cx.notify();
        }
        new.deleting = false;
        let done = library.delete_template(&new.template.name);
        if self.tell(done, cx).is_some()
            && let Some(new) = &mut self.new_project
        {
            let name = std::mem::take(&mut new.template.name);
            new.templates.retain(|t| t.name != name);
        }
        cx.notify();
    }

    /// Asks for the name of a template: of the new project, or of the open one.
    fn begin_saving_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let new = self.new_project.as_ref();
        let old = new.map(|n| n.template.name.clone()).unwrap_or_default();
        let state = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("template.name"))
                .default_value(old)
        });
        state.update(cx, |s, cx| s.focus(window, cx));
        let subscription = cx.subscribe(&state, |this, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                this.save_template(cx);
            }
            cx.notify();
        });
        self.saving_template = Some(TemplateName {
            state,
            _subscription: subscription,
        });
        cx.notify();
    }

    fn save_template(&mut self, cx: &mut Context<Self>) {
        let Some(name) = &self.saving_template else {
            return;
        };
        let name = name.state.read(cx).value().trim().to_owned();
        let library = self.library();
        let template = if self.new_project.is_some() {
            Ok(self.new_template(cx).unwrap_or_default())
        } else if let Some(o) = &self.open {
            o.work.template(&library)
        } else {
            return;
        };
        let done = template.and_then(|template| {
            let template = Template {
                name: name.clone(),
                ..template
            };
            library.save_template(&template)?;
            Ok(library.templates().unwrap_or_default())
        });
        let Some(all) = self.tell(done, cx) else {
            return;
        };
        if let Some(new) = &mut self.new_project {
            new.templates = all;
            new.template.name.clone_from(&name);
        }
        self.saving_template = None;
        self.say(tw("template.saved", &[&name]), cx);
    }

    /// The button that keeps a template, or the box for its name.
    pub fn template_saver(&self, cx: &mut Context<Self>) -> Div {
        let row = div().flex().gap_2().items_center();
        let Some(saving) = &self.saving_template else {
            return row.child(
                Button::new("save-template")
                    .label(t("template.save"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.begin_saving_template(window, cx);
                    })),
            );
        };
        let empty = saving.state.read(cx).value().trim().is_empty();
        row.child(
            div()
                .w(px(220.))
                .child(Input::new(&saving.state).aria_label(t("template.name"))),
        )
        .child(
            Button::new("template-now")
                .label(t("template.save.now"))
                .disabled(empty)
                .on_click(cx.listener(|this, _, _, cx| this.save_template(cx))),
        )
        .child(
            Button::new("template-not")
                .ghost()
                .label(t("new.cancel"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.saving_template = None;
                    cx.notify();
                })),
        )
    }

    // ------------------------------------------------------------------ making it

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(new) = &self.new_project else {
            return;
        };
        let name = new.name.read(cx).value().trim().to_owned();
        let source = languages(&new.source.read(cx).value());
        let targets = languages(&new.targets.read(cx).value());
        let path = self.project_path(cx);
        let files = self.coming.as_ref().map(|c| c.ready());
        let Some(files) = files.and_then(|f| self.tell(f, cx)) else {
            return;
        };
        let (Some(source), Some(targets)) = (self.tell(source, cx), self.tell(targets, cx)) else {
            return;
        };
        let missing = if files.is_empty() {
            Some(("new.missing.files", Part::Documents))
        } else if name.is_empty() {
            Some(("new.missing.name", Part::Project))
        } else if source.len() != 1 {
            Some(("new.missing.source", Part::Project))
        } else if targets.is_empty() {
            Some(("new.missing.targets", Part::Project))
        } else {
            None
        };
        if let Some((missing, part)) = missing {
            if let Some(new) = &mut self.new_project {
                new.part = part;
            }
            return self.say_bad(t(missing), cx);
        }
        let (Some(path), Some(source), Some(template)) =
            (path, source.first(), self.new_template(cx))
        else {
            return;
        };
        let deadline = self
            .new_project
            .as_ref()
            .map(|n| n.deadline.read(cx).value());
        let deadline = deadline.and_then(|d| read_moment(&d));
        let person = self.settings.person();
        let library = self.library();
        let done = Work::create(&path, &name, source, &targets, &person, &files);
        let Some(mut work) = self.tell(done, cx) else {
            return;
        };
        self.settings.source = source.to_string();
        let codes: Vec<&str> = targets.iter().map(Language::code).collect();
        self.settings.targets = codes.join(", ");
        self.settings.new_tms = template.tms.clone();
        self.settings.new_terms = template.terms.clone();
        let done = work
            .set_deadline(deadline)
            .and_then(|()| work.set_up(&template, &library));
        self.start_work(work, window, cx);
        let Some(done) = self.tell(done, cx) else {
            return;
        };
        let mut said = made_words(&done.made);
        if template.actions.iter().any(|a| a.when == When::Import) {
            let wrong = done.wrong.iter().map(ToString::to_string);
            self.automation.before = said.iter().cloned().chain(wrong).collect();
        }
        self.say_all(said.clone(), &done.wrong, cx);
        if let Some(how) = template.pretranslate {
            said.extend(done.wrong.iter().map(ToString::to_string));
            self.fill_languages(targets.clone(), how, Overwrite::Nothing, said, cx);
        }
        let all = self.open.as_ref().map(|o| {
            let documents = o.work.documents().iter();
            documents.map(|d| d.id).collect::<Vec<_>>()
        });
        self.happened(When::Import, &all.unwrap_or_default(), &targets, window, cx);
    }

    /// Says what was done, and what could not be.
    pub fn say_all(
        &mut self,
        mut said: Vec<String>,
        wrong: &[omegaq_core::Error],
        cx: &mut Context<Self>,
    ) {
        said.extend(wrong.iter().map(ToString::to_string));
        if !wrong.is_empty() {
            self.say_bad(said.join("\n"), cx);
        } else if !said.is_empty() {
            self.say(said.join("\n"), cx);
        }
        // several names take longer to read
        if let Some(note) = &mut self.note {
            note.until += Duration::from_secs(10);
        }
    }

    // ------------------------------------------------------------------ the form

    pub fn new_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let Some(new) = &self.new_project else {
            return div().into_any_element();
        };
        let tabs = Part::ALL.into_iter().enumerate().map(|(i, part)| {
            let on = part == new.part;
            div()
                .id(("new-part", i))
                .role(gpui_kit::Role::Tab)
                .aria_label(part.name())
                .pb(px(6.))
                .border_b_2()
                .border_color(if on { look.accent } else { look.editor })
                .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
                .text_color(if on { look.text } else { look.text2 })
                .hover(|d| d.text_color(look.text))
                .cursor_pointer()
                .child(format!("{}  {}", i + 1, part.name()))
                .on_click(cx.listener(move |this, _, _, cx| this.go_to_part(part, cx)))
        });
        let tabs: Vec<_> = tabs.collect();
        let inside = match new.part {
            Part::Project => self.part_project(new, cx),
            Part::Documents => {
                let mut all = self.coming_form(cx);
                all.insert(0, div().pt_3().into_any_element());
                all
            }
            Part::Resources => self.part_resources(new, cx),
            Part::Work => self.part_work(new, cx),
        };
        let go = |id: &'static str, key: &str, to: Option<Part>, cx: &mut Context<Self>| {
            Button::new(id)
                .label(t(key))
                .disabled(to.is_none())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(to) = to {
                        this.go_to_part(to, cx);
                    }
                }))
        };
        div()
            .child(div().pt_4().flex().gap_5().children(tabs))
            .children(inside)
            .child(
                div()
                    .pt_5()
                    .flex()
                    .gap_2()
                    .child(go("new-back", "new.back", new.part.after(-1), cx))
                    .child(go("new-next", "new.next", new.part.after(1), cx))
                    .child(
                        Button::new("create")
                            .primary()
                            .label(t("new.create"))
                            .on_click(cx.listener(|this, _, window, cx| this.create(window, cx))),
                    )
                    .child(
                        Button::new("cancel")
                            .label(t("new.cancel"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.new_project = None;
                                this.coming = None;
                                this.saving_template = None;
                                this.focus.focus(window, cx);
                                cx.notify();
                            })),
                    ),
            )
            .child(self.template_saver(cx).pt_3())
            .into_any_element()
    }

    fn go_to_part(&mut self, part: Part, cx: &mut Context<Self>) {
        if let Some(new) = &mut self.new_project {
            new.part = part;
            new.deleting = false;
        }
        cx.notify();
    }

    fn field(&self, name: String) -> Div {
        div()
            .pt_3()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_color(self.look.text2).child(name))
    }

    fn part_project(&self, new: &NewProject, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if !new.templates.is_empty() {
            out.push(self.template_line(new, cx).into_any_element());
        }
        let text = |state: &Entity<InputState>, key: &str| {
            self.field(t(key))
                .child(Input::new(state).aria_label(t(key)))
        };
        out.push(text(&new.name, "new.name").into_any_element());
        for (state, key, id, several) in [
            (&new.source, "new.source", "pick-source", false),
            (&new.targets, "new.targets", "pick-targets", true),
        ] {
            out.push(
                self.field(t(key))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .items_center()
                            .child(Input::new(state).aria_label(t(key)))
                            .child(Self::language_list(id, state, several)),
                    )
                    .child(self.hint(names(&state.read(cx).value())))
                    .into_any_element(),
            );
        }
        let keys = ["client", "subject", "domain", "description"];
        let details = new.details.iter().zip(keys);
        let details = details.map(|(state, key)| {
            let name = t(&format!("details.{key}"));
            self.field(name.clone())
                .w(px(310.))
                .child(Input::new(state).small().aria_label(name))
        });
        out.push(
            div()
                .flex()
                .flex_wrap()
                .gap_x_4()
                .children(details)
                .into_any_element(),
        );
        let deadline = new.deadline.read(cx).value().trim().to_owned();
        let bad = !deadline.is_empty() && read_moment(&deadline).is_none();
        out.push(
            self.field(t("details.deadline"))
                .w(px(310.))
                .child(
                    Input::new(&new.deadline)
                        .small()
                        .aria_label(t("details.deadline")),
                )
                .when(bad, |d| {
                    d.child(
                        self.hint(t("details.deadline.bad"))
                            .text_color(self.look.error_text),
                    )
                })
                .into_any_element(),
        );
        let place = self.project_path(cx).map(|p| p.display().to_string());
        let place = place.unwrap_or_else(|| t("new.place.none"));
        out.push(
            self.field(t("new.place"))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .items_center()
                        .child(div().min_w_0().child(place))
                        .child(
                            Button::new("place")
                                .small()
                                .label(t("new.place.change"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.change_place(window, cx);
                                })),
                        ),
                )
                .child(self.hint(t("new.place.help")))
                .into_any_element(),
        );
        out
    }

    fn template_line(&self, new: &NewProject, cx: &mut Context<Self>) -> Div {
        let this = cx.entity().downgrade();
        let all: Vec<String> = new.templates.iter().map(|t| t.name.clone()).collect();
        let now = new.template.name.clone();
        let chosen = !now.is_empty();
        let label = if chosen {
            now.clone()
        } else {
            t("template.none")
        };
        let list = Button::new("template")
            .label(label)
            .accessibility_label(t("template.title"))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu: PopupMenu, _, _| {
                for name in &all {
                    let (this, name) = (this.clone(), name.clone());
                    menu = menu.item(
                        PopupMenuItem::new(name.clone())
                            .checked(name == now)
                            .on_click(move |_, window, cx| {
                                this.update(cx, |this, cx| this.take_template(&name, window, cx))
                                    .ok();
                            }),
                    );
                }
                menu.scrollable(true).max_h(px(360.))
            });
        let sure = new.deleting;
        self.field(t("template.title"))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(list)
                    .when(chosen, |d| {
                        d.child(
                            Button::new("template-delete")
                                .small()
                                .map(|b| if sure { b.danger() } else { b.ghost() })
                                .label(t(if sure {
                                    "template.delete.sure"
                                } else {
                                    "template.delete"
                                }))
                                .on_click(cx.listener(|this, _, _, cx| this.delete_template(cx))),
                        )
                    }),
            )
            .child(self.hint(t("template.help")))
    }

    fn part_resources(&self, new: &NewProject, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let source = languages(&new.source.read(cx).value()).unwrap_or_default();
        let source = source.into_iter().next().unwrap_or_else(Language::english);
        let targets = languages(&new.targets.read(cx).value()).unwrap_or_default();
        let mut out = Vec::new();
        for (i, kind) in Kind::ALL.into_iter().enumerate() {
            let (making, used, keys) = match kind {
                Kind::Tm => (
                    &new.template.tms,
                    &new.template.use_tms,
                    ["new.tms", "new.tms.new", "new.tms.use", "new.tms.none"],
                ),
                Kind::Terms => (
                    &new.template.terms,
                    &new.template.use_terms,
                    [
                        "new.terms",
                        "new.terms.new",
                        "new.terms.use",
                        "new.terms.none",
                    ],
                ),
            };
            let [title, making_key, use_key, none_key] = keys;
            out.push(self.heading(t(title)).into_any_element());
            out.push(
                Checkbox::new(("new-resource", i))
                    .label(t(making_key))
                    .checked(making.new)
                    .on_change(cx.listener(move |this, on: &bool, _, cx| {
                        if let Some(new) = &mut this.new_project {
                            let making = match kind {
                                Kind::Tm => &mut new.template.tms,
                                Kind::Terms => &mut new.template.terms,
                            };
                            making.new = *on;
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            if making.new {
                out.push(self.pattern_box(new, i, cx));
            }
            let fitting = new.library[i]
                .iter()
                .filter(|r| targets.iter().any(|l| r.fits(&source, l)) || used.contains(&r.name));
            let rows = fitting.enumerate().map(|(n, r)| {
                let name = r.name.clone();
                let mut label = r.name.clone();
                if let Ok(l) = r.about.target.parse::<Language>() {
                    label = format!("{label} · {}", language(l.code()));
                }
                if !r.about.client.is_empty() {
                    label = format!("{label} · {}", r.about.client);
                }
                Checkbox::new((SharedString::from(use_key), n))
                    .label(label)
                    .checked(used.contains(&r.name))
                    .on_change(cx.listener(move |this, on: &bool, _, cx| {
                        if let Some(new) = &mut this.new_project {
                            let used = match kind {
                                Kind::Tm => &mut new.template.use_tms,
                                Kind::Terms => &mut new.template.use_terms,
                            };
                            used.retain(|u| *u != name);
                            if *on {
                                used.push(name.clone());
                            }
                        }
                        cx.notify();
                    }))
            });
            let rows: Vec<_> = rows.collect();
            let none = rows.is_empty();
            out.push(
                div()
                    .pt_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_color(look.text2).child(t(use_key)))
                    .children(rows)
                    .when(none, |d| d.child(self.hint(t(none_key))))
                    .into_any_element(),
            );
            if kind == Kind::Tm {
                out.extend(self.master_part(new, cx));
            }
        }
        out.extend(self.platforms_part(&new.platforms, cx));
        out.push(self.library_line(cx).into_any_element());
        out
    }

    fn master_part(&self, new: &NewProject, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        out.push(self.heading(t("new.master")).into_any_element());
        out.push(
            Checkbox::new("new-master")
                .label(t("new.master.use"))
                .checked(new.template.master.new)
                .on_change(cx.listener(|this, on: &bool, _, cx| {
                    if let Some(new) = &mut this.new_project {
                        new.template.master.new = *on;
                    }
                    cx.notify();
                }))
                .into_any_element(),
        );
        if new.template.master.new {
            out.push(self.pattern_box(new, 2, cx));
        }
        out.push(self.hint(t("new.master.help")).into_any_element());
        out
    }

    /// How new TMs or term bases are called, and what comes of it.
    fn pattern_box(&self, new: &NewProject, i: usize, cx: &App) -> AnyElement {
        let (source, targets) = self.new_languages(cx);
        let project = new.name.read(cx).value().trim().to_owned();
        let client = new.details[0].read(cx).value().trim().to_owned();
        let pattern = new.patterns[i].read(cx).value().trim().to_owned();
        let mut called = targets
            .iter()
            .map(|l| name_of(&pattern, &project, &source, l, &client));
        let first: Vec<String> = called.by_ref().take(3).collect();
        let more = if called.next().is_some() { "..." } else { "" };
        div()
            .pt_1()
            .pl(px(24.))
            .child(
                div().w(px(320.)).child(
                    Input::new(&new.patterns[i])
                        .small()
                        .aria_label(t("new.pattern")),
                ),
            )
            .child(self.hint(tw("new.pattern.help", &[&(first.join(", ") + more)])))
            .into_any_element()
    }

    /// What the new project will do by itself.
    pub fn new_actions(&self) -> Option<Vec<Action>> {
        Some(self.new_project.as_ref()?.template.actions.clone())
    }

    pub fn set_new_actions(&mut self, all: Vec<Action>) {
        if let Some(new) = &mut self.new_project {
            new.template.actions = all;
        }
    }

    /// Where the library is, and a button to choose another folder.
    pub fn library_line(&self, cx: &mut Context<Self>) -> Div {
        self.field(t("library.folder"))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .min_w_0()
                            .child(self.library().root().display().to_string()),
                    )
                    .child(self.library_button(cx)),
            )
            .child(self.hint(t("library.folder.help")))
    }

    pub fn library_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("library-folder")
            .small()
            .label(t("new.place.change"))
            .on_click(cx.listener(|this, _, window, cx| this.choose_library(window, cx)))
    }

    fn choose_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("library.folder").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = paths.await
                && let Some(folder) = paths.pop()
            {
                this.update(cx, |this, cx| {
                    this.settings.library = Some(folder);
                    this.save_settings(cx);
                    let library = this.library();
                    let read = [Kind::Tm, Kind::Terms].map(|kind| library.list(kind));
                    let read = read.map(|r| this.tell(r, cx).unwrap_or_default());
                    let templates = this.tell(library.templates(), cx).unwrap_or_default();
                    if let Some(new) = &mut this.new_project {
                        (new.library, new.templates) = (read, templates);
                    }
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    fn part_work(&self, new: &NewProject, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let mut out = Vec::new();
        let steps = Step::ALL.map(|s| tw("new.track.from", &[&Self::role_name(Role::Works(s))]));
        let labels = [t("new.track.none")].into_iter().chain(steps);
        let from = &new.template.track_from;
        let now = Step::ALL.iter().position(|&s| step_name(s) == from);
        out.push(self.heading(t("new.track")).into_any_element());
        out.push(
            RadioGroup::vertical("track-from")
                .children(
                    labels
                        .enumerate()
                        .map(|(i, l)| Radio::new(("track", i)).label(l)),
                )
                .selected_index(Some(now.map_or(0, |n| n + 1)))
                .on_change(cx.listener(|this, i: &usize, _, cx| {
                    let step = i.checked_sub(1).and_then(|i| Step::ALL.get(i));
                    if let Some(new) = &mut this.new_project {
                        new.template.track_from = step.map_or("", |&s| step_name(s)).to_owned();
                    }
                    cx.notify();
                }))
                .into_any_element(),
        );
        out.push(self.hint(t("new.track.help")).into_any_element());

        out.push(self.heading(t("roles.title")).into_any_element());
        out.push(
            Checkbox::new("new-open-to-earlier")
                .label(t("roles.open"))
                .checked(new.template.open_to_earlier)
                .on_change(cx.listener(|this, on: &bool, _, cx| {
                    if let Some(new) = &mut this.new_project {
                        new.template.open_to_earlier = *on;
                    }
                    cx.notify();
                }))
                .into_any_element(),
        );
        out.push(self.hint(t("roles.open.help")).into_any_element());
        out.push(
            Checkbox::new("new-lqa-corrects")
                .label(t("roles.lqa"))
                .checked(new.template.lqa.corrects)
                .on_change(cx.listener(|this, on: &bool, _, cx| {
                    if let Some(new) = &mut this.new_project {
                        new.template.lqa.corrects = *on;
                    }
                    cx.notify();
                }))
                .into_any_element(),
        );
        out.push(self.hint(t("roles.lqa.help")).into_any_element());

        out.push(self.heading(t("new.fill")).into_any_element());
        let how = new.template.pretranslate;
        out.push(
            Checkbox::new("fill-new")
                .label(t("new.fill.now"))
                .checked(how.is_some())
                .on_change(cx.listener(|this, on: &bool, _, cx| {
                    if let Some(new) = &mut this.new_project {
                        new.template.pretranslate = on.then(Pretranslation::default);
                    }
                    cx.notify();
                }))
                .into_any_element(),
        );
        if let Some(how) = how {
            let set = |this: &mut Self, how, cx: &mut Context<Self>| {
                if let Some(new) = &mut this.new_project {
                    new.template.pretranslate = Some(how);
                }
                cx.notify();
            };
            out.push(self.fill_choices(0, how, set, cx).into_any_element());
        }
        out.push(self.hint(t("new.fill.help")).pt_1().into_any_element());

        out.push(self.heading(t("auto.title")).into_any_element());
        out.push(self.hint(t("auto.new.help")).into_any_element());
        out.extend(self.action_list(Whose::New, cx));

        out.push(self.heading(t("queries.title")).into_any_element());
        let said = match &new.template.queries {
            None => t("queries.new.none"),
            Some(q) => {
                let file = if let Some(cloud) = &q.cloud {
                    cloud.name.clone()
                } else if q.file.is_empty() {
                    t("queries.new.no_file")
                } else {
                    q.file.clone()
                };
                let how = if q.own.is_some() {
                    t("queries.new.own")
                } else {
                    t("queries.new.common")
                };
                format!("{file} · {how}")
            }
        };
        out.push(div().text_color(look.text2).child(said).into_any_element());
        out.push(
            div()
                .pt_1()
                .flex()
                .gap_2()
                .child(
                    Button::new("new-queries")
                        .small()
                        .label(Command::QuerySheet.short())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_query_window(For::New, window, cx);
                        })),
                )
                .when(new.template.queries.is_some(), |d| {
                    d.child(
                        Button::new("new-no-queries")
                            .small()
                            .ghost()
                            .label(t("queries.new.remove"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_new_query_sheet(None);
                                cx.notify();
                            })),
                    )
                })
                .into_any_element(),
        );

        out.push(self.heading(t("side.screenshots")).into_any_element());
        let said = match &new.template.screenshots {
            None => t("shots.new.none"),
            Some(s) => {
                let places = [&s.folder, &s.list].map(String::as_str);
                let places: Vec<&str> = places.into_iter().filter(|p| !p.is_empty()).collect();
                if places.is_empty() {
                    t("shots.new.later")
                } else {
                    places.join(" · ")
                }
            }
        };
        out.push(div().text_color(look.text2).child(said).into_any_element());
        out.push(
            div()
                .pt_1()
                .flex()
                .gap_2()
                .child(
                    Button::new("new-shots")
                        .small()
                        .label(Command::ScreenshotSetup.short())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_shot_setup(For::New, window, cx);
                        })),
                )
                .into_any_element(),
        );

        out.push(self.heading(t("new.checks")).into_any_element());
        let mut said = Vec::new();
        said.push(t(if new.template.qa.is_some() {
            "new.qa.template"
        } else {
            "new.qa.usual"
        }));
        if !new.template.limits.is_empty() {
            said.push(t("new.limits.template"));
        }
        said.push(t("new.checks.later"));
        out.push(
            div()
                .text_color(look.text2)
                .child(said.join(" "))
                .into_any_element(),
        );
        out
    }

    /// The query sheet of the project that is being made.
    pub fn new_query_sheet(&self) -> Option<&QuerySheet> {
        self.new_project.as_ref()?.template.queries.as_ref()
    }

    pub fn new_screenshots(&self) -> Option<&Screenshots> {
        self.new_project.as_ref()?.template.screenshots.as_ref()
    }

    pub fn set_new_screenshots(&mut self, said: Option<Screenshots>) {
        if let Some(new) = &mut self.new_project {
            new.template.screenshots = said;
        }
    }

    pub fn set_new_query_sheet(&mut self, sheet: Option<QuerySheet>) {
        if let Some(new) = &mut self.new_project {
            new.template.queries = sheet;
        }
    }

    fn change_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(new) = &self.new_project else {
            return;
        };
        let name = project_file(&new.name.read(cx).value());
        let place = self.project_path(cx);
        let place = place.unwrap_or_else(|| {
            let documents = dirs::document_dir().unwrap_or_default();
            documents.join(&name)
        });
        let folder = place.parent().map(PathBuf::from).unwrap_or_default();
        let name = place.file_name().unwrap_or_default().to_string_lossy();
        self.ask_new_file(
            &folder,
            &name,
            |this, path, _, cx| {
                if let Some(new) = &mut this.new_project {
                    new.path = Some(path.with_extension("omegaq"));
                }
                cx.notify();
            },
            window,
            cx,
        );
    }
}

/// The TMs and term bases that a project got, in words.
pub fn made_words(made: &[Made]) -> Vec<String> {
    let mut out = Vec::new();
    for (key, was_there) in [("new.made", false), ("new.used", true)] {
        let of = made.iter().filter(|m| m.was_there == was_there);
        let of: Vec<&str> = of.map(|m| m.name.as_str()).collect();
        if !of.is_empty() {
            out.push(tw(key, &[&of.join(", ")]));
        }
    }
    out
}

/// The file of a project with this name.
fn project_file(name: &str) -> String {
    let name = name.trim();
    let name = if name.trim_matches(['.', ' ']).is_empty() {
        "project"
    } else {
        name
    };
    format!("{}.omegaq", file_name(name))
}

#[cfg(test)]
mod tests {
    // not the toolkit's macro of that name
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn names_that_can_be_files() {
        assert_eq!(project_file(" a: b/c? "), "a_ b_c_.omegaq");
        assert_eq!(project_file("..."), "project.omegaq");
        assert_eq!(project_file("Juego 2"), "Juego 2.omegaq");
    }

    #[test]
    fn the_steps_go_on_and_back() {
        assert_eq!(Part::Project.after(-1), None);
        assert_eq!(Part::Project.after(1), Some(Part::Documents));
        assert_eq!(Part::Work.after(1), None);
    }
}

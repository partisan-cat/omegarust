// SPDX-License-Identifier: GPL-3.0-or-later
//! The page of the library: its TMs, term bases and templates; what each one is, who uses it, what was done to it, and
//! how it was before.

use std::path::{Path, PathBuf};

use gpui_kit::{
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Error, Language,
    library::{About, Deed, Event, Kind, Library, Resource, Template, User, Version},
    terms::{
        Base,
        import::{Columns, is_list, open_list},
    },
    tm::{Memory, tmx},
};

use crate::{
    commands::Command,
    editor::{Editor, Page},
    querywindow::For,
    start::{languages, names},
    termlist::To,
    terms::file_name,
    texts::{language, t, tw},
    tmlist::moment,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Tms,
    Terms,
    Templates,
}

impl Tab {
    const ALL: [Self; 3] = [Self::Tms, Self::Terms, Self::Templates];

    fn name(self) -> &'static str {
        match self {
            Self::Tms => "library.tms",
            Self::Terms => "library.terms",
            Self::Templates => "library.templates",
        }
    }

    fn kind(self) -> Option<Kind> {
        match self {
            Self::Tms => Some(Kind::Tm),
            Self::Terms => Some(Kind::Terms),
            Self::Templates => None,
        }
    }
}

/// A TM or term base in the list.
struct Line {
    resource: Resource,
    /// `None` while they are counted, or when the file cannot be read.
    entries: Option<usize>,
}

/// What is said about a TM or term base in the fields, in this order.
const FIELDS: [&str; 6] = [
    "source",
    "target",
    "client",
    "subject",
    "domain",
    "description",
];

/// The one that is open in the list.
struct Chosen {
    resource: Resource,
    name: Entity<InputState>,
    fields: [Entity<InputState>; FIELDS.len()],
    /// `None` while they are looked for.
    users: Option<Vec<User>>,
    history: Vec<Event>,
    versions: Vec<Version>,
    _typed: Vec<Subscription>,
}

/// The form for a new one, empty or from a file.
struct New {
    file: Option<PathBuf>,
    name: Entity<InputState>,
    source: Entity<InputState>,
    target: Entity<InputState>,
    _typed: Vec<Subscription>,
}

/// What a second press on a button does.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Sure {
    Delete,
    ForGood(PathBuf),
    Restore(PathBuf),
    Template,
}

#[derive(Default)]
pub struct LibraryPage {
    tab: Tab,
    query: Option<Entity<InputState>>,
    lines: Vec<Line>,
    deleted: Vec<Resource>,
    templates: Vec<Template>,
    /// Which reading of the folder it is.
    number: u64,
    chosen: Option<Chosen>,
    template: Option<(String, Entity<InputState>)>,
    new: Option<New>,
    sure: Option<Sure>,
    /// Something is being done beside the window.
    busy: bool,
    _typed: Option<Subscription>,
}

/// The entries of a TM or term base.
fn count(r: &Resource) -> Option<usize> {
    match r.kind {
        Kind::Tm => Memory::open(&r.path).and_then(|m| m.len()).ok(),
        Kind::Terms => {
            let [from, to] = r.about.languages().ok()?;
            Some(Base::open(&r.path, &from, &to).ok()?.entries.len())
        }
    }
}

/// The first languages of a TMX file, to propose them.
fn languages_of(file: &Path) -> [String; 2] {
    if is_list(file).unwrap_or_default() {
        let grid = open_list(file).unwrap_or_default();
        let guess = grid.sheets.first().map(|s| Columns::guess(s, "", ""));
        let found = guess.map(|g| g.languages).unwrap_or_default();
        return found.map(Option::unwrap_or_default);
    }
    let read = std::fs::File::open(file).ok();
    let found = read.and_then(|f| tmx::languages(f).ok());
    found
        .map(|(source, targets)| [source, targets.into_iter().next().unwrap_or_default()])
        .unwrap_or_default()
}

/// A size, for people.
pub fn size(bytes: u64) -> String {
    match bytes {
        0..=1_048_575 => tw("library.kb", &[&bytes.div_ceil(1024)]),
        1_048_576..=10_737_418_239 => tw("library.mb", &[&bytes.div_ceil(1_048_576)]),
        _ => tw("library.gb", &[&(bytes / 1_073_741_824)]),
    }
}

impl Editor {
    pub fn begin_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(t("library.search")));
        let typed = cx.subscribe(&query, |_, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                cx.notify();
            }
        });
        self.shelves = LibraryPage {
            tab: self.shelves.tab,
            query: Some(query),
            _typed: Some(typed),
            ..LibraryPage::default()
        };
        self.read_library(cx);
    }

    /// Back on the page from the entries of one.
    pub fn library_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Page::Library;
        self.read_library(cx);
        let open = self.shelves.chosen.take().map(|c| c.resource);
        if let Some(r) = open {
            self.choose_resource(r, window, cx);
        }
    }

    /// Reads what the folder has now.
    fn read_library(&mut self, cx: &mut Context<Self>) {
        let library = self.library();
        let templates = library.templates();
        self.shelves.templates = self.tell(templates, cx).unwrap_or_default();
        self.shelves.number += 1;
        self.shelves.sure = None;
        let Some(kind) = self.shelves.tab.kind() else {
            return cx.notify();
        };
        let all = library.list(kind);
        let all = self.tell(all, cx).unwrap_or_default();
        let deleted = library.deleted(kind);
        self.shelves.deleted = self.tell(deleted, cx).unwrap_or_default();
        let old = std::mem::take(&mut self.shelves.lines);
        let known = |r: &Resource| {
            let old = old.iter().find(|l| l.resource.path == r.path);
            old.and_then(|l| l.entries)
        };
        self.shelves.lines = all
            .iter()
            .map(|r| Line {
                entries: known(r),
                resource: r.clone(),
            })
            .collect();
        let number = self.shelves.number;
        let counted = cx
            .background_executor()
            .spawn(async move { all.iter().map(count).collect::<Vec<_>>() });
        cx.spawn(async move |this, cx| {
            let counted = counted.await;
            this.update(cx, |this, cx| {
                if this.shelves.number == number {
                    for (line, n) in this.shelves.lines.iter_mut().zip(counted) {
                        line.entries = n;
                    }
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Opens one in the list, or closes it.
    fn choose_resource(&mut self, r: Resource, window: &mut Window, cx: &mut Context<Self>) {
        self.shelves.sure = None;
        self.shelves.new = None;
        let library = self.library();
        let read = library
            .history(&r)
            .and_then(|h| Ok((h, library.versions(&r)?)));
        let (history, versions) = self.tell(read, cx).unwrap_or_default();
        let mut boxed = |text: &str| {
            let text = text.to_owned();
            cx.new(|cx| InputState::new(window, cx).default_value(text))
        };
        let a = &r.about;
        let name = boxed(&r.name);
        let fields = [
            &a.source,
            &a.target,
            &a.client,
            &a.subject,
            &a.domain,
            &a.description,
        ]
        .map(|s| boxed(s));
        let mut typed = vec![cx.subscribe_in(
            &name,
            window,
            |this, _, e: &InputEvent, window, cx| match e {
                InputEvent::PressEnter { .. } => this.rename_resource(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            },
        )];
        for state in &fields {
            typed.push(cx.subscribe(state, |this, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    this.describe_resource(cx);
                }
            }));
        }
        // the open project says itself what it uses
        let open = self
            .open
            .as_ref()
            .map(|o| (o.work.path().to_owned(), o.work.uses(r.kind, &r.path)));
        let projects = self.closed_projects();
        let asked = r.clone();
        let users = cx
            .background_executor()
            .spawn(async move { library.users(&asked, &projects) });
        let path = r.path.clone();
        cx.spawn(async move |this, cx| {
            let mut users = users.await;
            if let Some((path, Ok(languages))) = open
                && !languages.is_empty()
            {
                users.insert(0, User::Project { path, languages });
            }
            this.update(cx, |this, cx| {
                let there = this.shelves.chosen.as_mut();
                if let Some(c) = there.filter(|c| c.resource.path == path) {
                    c.users = Some(users);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        self.shelves.chosen = Some(Chosen {
            resource: r,
            name,
            fields,
            users: None,
            history,
            versions,
            _typed: typed,
        });
        cx.notify();
    }

    /// The projects opened on this computer, but for the one that is open now.
    fn closed_projects(&self) -> Vec<PathBuf> {
        let open = self.open.as_ref().map(|o| o.work.path().to_owned());
        let mut out: Vec<PathBuf> = Vec::new();
        for p in self.settings.known.iter().chain(&self.settings.recent) {
            if Some(p) != open.as_ref() && p.is_file() && !out.contains(p) {
                out.push(p.clone());
            }
        }
        out
    }

    /// Keeps what the fields say.
    fn describe_resource(&mut self, cx: &mut Context<Self>) {
        let Some(c) = &mut self.shelves.chosen else {
            return;
        };
        let [source, target, client, subject, domain, description] = c
            .fields
            .each_ref()
            .map(|s| s.read(cx).value().trim().to_owned());
        let a = &mut c.resource.about;
        // the languages of a TM are in the TM
        if c.resource.kind == Kind::Terms {
            let right = |code: &str| code.is_empty() || code.parse::<Language>().is_ok();
            if right(&source) && right(&target) {
                (a.source, a.target) = (source, target);
            }
        }
        (a.client, a.subject, a.domain, a.description) = (client, subject, domain, description);
        let done = c.resource.describe();
        let new = c.resource.clone();
        if let Some(line) = self
            .shelves
            .lines
            .iter_mut()
            .find(|l| l.resource.path == new.path)
        {
            line.resource = new;
        }
        self.tell(done, cx);
        cx.notify();
    }

    /// Does something to the one that is open in the list, beside the window. The open project lets go of its TMs until
    /// then.
    fn library_deed(
        &mut self,
        said: String,
        deed: impl FnOnce(&Library) -> Result<Option<Resource>, Error> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shelves.busy {
            return;
        }
        self.shelves.busy = true;
        self.shelves.sure = None;
        let old = self.shelves.chosen.as_ref().map(|c| c.resource.clone());
        self.free_matches(cx);
        let library = self.library();
        let done = cx
            .background_executor()
            .spawn(async move { deed(&library) });
        cx.spawn_in(window, async move |this, cx| {
            let done = done.await;
            this.update_in(cx, |this, window, cx| {
                this.shelves.busy = false;
                if let Some(new) = this.tell(done, cx) {
                    // a new name: the open project hears of it here
                    if let (Some(old), Some(new), Some(o)) = (&old, &new, &this.open)
                        && !old.path.exists()
                    {
                        let done = o.work.resource_moved(old.kind, &old.path, &new.path);
                        this.tell(done, cx);
                    }
                    this.shelves.chosen = None;
                    this.read_library(cx);
                    if let Some(new) = new {
                        this.choose_resource(new, window, cx);
                    }
                    this.say(said, cx);
                }
                this.load_matches(cx);
                this.load_terms(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn rename_resource(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = &self.shelves.chosen else {
            return;
        };
        let r = c.resource.clone();
        let name = c.name.read(cx).value().trim().to_owned();
        if name == r.name {
            return;
        }
        let (by, projects) = (self.settings.person(), self.closed_projects());
        let said = tw("library.renamed", &[&r.name, &name]);
        self.library_deed(
            said,
            move |l| l.rename(&r, &name, &by, &projects).map(Some),
            window,
            cx,
        );
    }

    fn copy_resource(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.shelves.chosen.as_ref().map(|c| c.resource.clone()) else {
            return;
        };
        let there = |name: &String| {
            let mut lines = self.shelves.lines.iter();
            lines.any(|l| l.resource.name.to_lowercase() == name.to_lowercase())
        };
        // a name that is free; the person can change it at once
        let name = (1..)
            .map(|n| match n {
                1 => tw("library.copy.name", &[&r.name]),
                n => format!("{} {n}", tw("library.copy.name", &[&r.name])),
            })
            .find(|name| !there(name))
            .unwrap_or_default();
        let by = self.settings.person();
        let said = tw("library.copied", &[&name]);
        self.library_deed(said, move |l| l.copy(&r, &name, &by).map(Some), window, cx);
    }

    /// Does what the second press on a button asks for; the first one only asks.
    fn library_sure(&mut self, sure: Sure, window: &mut Window, cx: &mut Context<Self>) {
        if self.shelves.sure.as_ref() != Some(&sure) {
            self.shelves.sure = Some(sure);
            return cx.notify();
        }
        self.shelves.sure = None;
        let by = self.settings.person();
        let open = self.shelves.chosen.as_ref().map(|c| c.resource.clone());
        match (sure, open) {
            (Sure::Delete, Some(r)) => {
                let said = tw("library.deleted", &[&r.name]);
                self.library_deed(said, move |l| l.delete(&r, &by).map(|()| None), window, cx);
            }
            (Sure::Restore(path), Some(r)) => {
                let versions = self.shelves.chosen.as_ref().map(|c| c.versions.clone());
                let version = versions.and_then(|v| v.into_iter().find(|v| v.path == path));
                let Some(version) = version else {
                    return;
                };
                let said = tw("library.restored", &[&r.name, &moment(version.at)]);
                self.library_deed(
                    said,
                    move |l| l.restore(&r, &version, &by).map(|()| Some(r)),
                    window,
                    cx,
                );
            }
            (Sure::ForGood(path), _) => {
                let gone = self.shelves.deleted.iter().find(|r| r.path == path);
                if let Some(r) = gone {
                    let done = self.library().delete_for_good(r);
                    self.tell(done, cx);
                    self.read_library(cx);
                }
            }
            (Sure::Template, _) => {
                if let Some((name, _)) = self.shelves.template.take() {
                    let done = self.library().delete_template(&name);
                    self.tell(done, cx);
                    self.read_library(cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// Back from the columns of a term list.
    pub fn back_from_list(
        &mut self,
        r: Option<Resource>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.enter_page(Page::Library, window, cx);
        self.read_library(cx);
        if let Some(r) = r {
            self.show_tab(Tab::Terms, cx);
            self.choose_resource(r, window, cx);
        }
    }

    fn put_resource_back(&mut self, r: &Resource, window: &mut Window, cx: &mut Context<Self>) {
        let done = self.library().put_back(r, &self.settings.person());
        if let Some(r) = self.tell(done, cx) {
            self.read_library(cx);
            self.choose_resource(r, window, cx);
            self.load_matches(cx);
            self.load_terms(cx);
        }
    }

    // ------------------------------------------------------------------ new ones

    /// Files that were dropped on the page or chosen there.
    pub fn take_resource(
        &mut self,
        files: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(file) = files.into_iter().next() else {
            return;
        };
        let ending = file.extension().map(|e| e.to_string_lossy().to_lowercase());
        let tab = match ending.as_deref() {
            Some("tmx" | "omegatm") => Tab::Tms,
            _ if Base::is_one(&file) => Tab::Terms,
            Some("xlsx" | "xlsm") => Tab::Terms,
            _ => {
                let error = Error::new("library.not_one", &[&file.display()]);
                return self.say_bad(error.to_string(), cx);
            }
        };
        self.show_tab(tab, cx);
        self.begin_resource(Some(file), window, cx);
    }

    fn begin_resource(
        &mut self,
        file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.shelves.chosen = None;
        let usual = [
            self.settings.source.clone(),
            languages(&self.settings.targets)
                .ok()
                .and_then(|all| all.first().map(ToString::to_string))
                .unwrap_or_default(),
        ];
        let found = file.as_deref().map(languages_of).unwrap_or_default();
        let [source, target] = [0, 1].map(|i| {
            if found[i].is_empty() {
                usual[i].clone()
            } else {
                found[i].clone()
            }
        });
        let name = file
            .as_ref()
            .and_then(|f| f.file_stem())
            .map(|n| n.to_string_lossy().into_owned());
        let mut boxed = |text: String, example: &str| {
            let example = t(example);
            cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(text)
                    .placeholder(example)
            })
        };
        let name = boxed(name.unwrap_or_default(), "library.name");
        let source = boxed(source, "new.source.example");
        let target = boxed(target, "library.target.example");
        let typed = [&name, &source, &target].map(|state| {
            cx.subscribe_in(
                state,
                window,
                |this, _, e: &InputEvent, window, cx| match e {
                    InputEvent::PressEnter { .. } => this.make_resource(window, cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            )
        });
        name.update(cx, |s, cx| s.focus(window, cx));
        self.shelves.new = Some(New {
            file,
            name,
            source,
            target,
            _typed: typed.into(),
        });
        cx.notify();
    }

    fn make_resource(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(new), Some(kind)) = (&self.shelves.new, self.shelves.tab.kind()) else {
            return;
        };
        let read = |s: &Entity<InputState>| s.read(cx).value().trim().to_owned();
        let name = read(&new.name);
        let file = new.file.clone();
        let is_tm = file.as_ref().is_some_and(|f| has_ending(f, "omegatm"));
        let both = read(&new.source)
            .parse::<Language>()
            .and_then(|s| Ok((s, read(&new.target).parse::<Language>()?)));
        // a TM of OmegaQ knows its own
        let both = if is_tm { None } else { Some(both) };
        let both = match both {
            None => None,
            Some(both) => {
                let Some(both) = self.tell(both, cx) else {
                    return;
                };
                Some(both)
            }
        };
        if name.is_empty() {
            return self.say_bad(Error::new("library.no_name", &[]).to_string(), cx);
        }
        let by = self.settings.person();
        let said = tw("library.made", &[&name]);
        if let Some(file) = file.as_ref().filter(|_| kind == Kind::Terms)
            && is_list(file).unwrap_or_default()
            && let Some((source, target)) = &both
        {
            let about = About {
                created_by: by,
                ..About::default()
            };
            let made = self.library().create(kind, &name, source, target, about);
            if let Some(r) = self.tell(made, cx) {
                self.shelves.new = None;
                let both = [source.clone(), target.clone()];
                self.begin_term_lists(vec![file.clone()], both, To::Library(Box::new(r)), cx);
            }
            return;
        }
        self.library_deed(
            said,
            move |l| {
                let about = About {
                    created_by: by.clone(),
                    ..About::default()
                };
                let Some(file) = file else {
                    let Some((source, target)) = both else {
                        return Ok(None);
                    };
                    return l.create(kind, &name, &source, &target, about).map(Some);
                };
                if has_ending(&file, "tmx") {
                    let Some((source, target)) = both else {
                        return Ok(None);
                    };
                    let r = l.create(kind, &name, &source, &target, about)?;
                    bring_tmx(l, &r, &file, &by)?;
                    return Ok(Some(r));
                }
                let mut r = l.bring(kind, &file, &name, &by)?;
                if let Some((source, target)) = both {
                    (r.about.source, r.about.target) = (source.to_string(), target.to_string());
                    r.describe()?;
                }
                Ok(Some(r))
            },
            window,
            cx,
        );
        self.shelves.new = None;
    }

    /// Puts the entries of files in the one that is open.
    fn add_to_resource(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_files(
            t("library.add"),
            true,
            |this, files, window, cx| {
                let open = this.shelves.chosen.as_ref();
                let Some(r) = open.map(|c| c.resource.clone()) else {
                    return;
                };
                let mut files = files;
                if r.kind == Kind::Terms {
                    let lists = |f: &PathBuf| is_list(f).unwrap_or_default();
                    let (lists, others) = files.into_iter().partition(lists);
                    files = others;
                    let lists: Vec<PathBuf> = lists;
                    if !lists.is_empty() {
                        let both = this.tell(r.about.languages(), cx);
                        if let Some(both) = both {
                            this.begin_term_lists(
                                lists,
                                both,
                                To::Library(Box::new(r.clone())),
                                cx,
                            );
                        }
                    }
                    if files.is_empty() {
                        return;
                    }
                }
                let by = this.settings.person();
                let said = tw("library.added", &[&r.name]);
                this.library_deed(
                    said,
                    move |l| {
                        l.keep(&r)?;
                        for file in &files {
                            match r.kind {
                                Kind::Tm => bring_tmx(l, &r, file, &by)?,
                                Kind::Terms => {
                                    let [from, to] = r.about.languages()?;
                                    let new = Base::open(file, &from, &to)?;
                                    let mut base = Base::open(&r.path, &from, &to)?;
                                    let n = base.take_in(&new.entries)?;
                                    l.note(&r, Deed::Added, &by, Some(n), &file_name(file))?;
                                }
                            }
                        }
                        Ok(Some(r))
                    },
                    window,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    fn export_resource(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.shelves.chosen.as_ref().map(|c| c.resource.clone()) else {
            return;
        };
        let folder = dirs::document_dir().unwrap_or_default();
        let ending = match r.kind {
            Kind::Tm => "tmx",
            Kind::Terms => "tbx",
        };
        let by = self.settings.person();
        self.ask_new_file(
            &folder,
            &format!("{}.{ending}", r.name),
            move |this, to, window, cx| {
                let said = tw("export.done", &[&to.display()]);
                this.library_deed(
                    said,
                    move |l| {
                        let n = match r.kind {
                            Kind::Tm => {
                                let mut bytes = Vec::new();
                                let n = tmx::export(&Memory::open(&r.path)?, &mut bytes)?;
                                omegaq_core::files::write_whole(&to, &bytes)?;
                                n
                            }
                            Kind::Terms => {
                                let [from, to_language] = r.about.languages()?;
                                let base = Base::open(&r.path, &from, &to_language)?;
                                base.save_as(&to)?;
                                base.entries.len()
                            }
                        };
                        l.note(&r, Deed::Exported, &by, Some(n), &file_name(&to))?;
                        Ok(Some(r))
                    },
                    window,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    /// The entries of the one that is open.
    fn open_resource(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.shelves.chosen.as_ref().map(|c| c.resource.clone()) else {
            return;
        };
        match r.kind {
            Kind::Tm => self.open_tm(r.path.clone(), Some(r), window, cx),
            Kind::Terms => match r.about.languages() {
                Ok(both) => {
                    let path = r.path.clone();
                    self.browse(&path, Some((r, both)), window, cx);
                }
                Err(e) => self.say_bad(e.to_string(), cx),
            },
        }
    }

    /// The open project uses the one that is open here, for its language in sight.
    fn use_resource(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(c), Some(o)) = (&self.shelves.chosen, &mut self.open) else {
            return;
        };
        let r = c.resource.clone();
        let done = match r.kind {
            Kind::Tm => o
                .work
                .needs_memory()
                .and_then(|writes| o.work.attach(&r.path, writes)),
            Kind::Terms => {
                let writes = o.work.terms_to().is_none();
                o.work.attach_terms(&r.path, writes)
            }
        };
        if self.tell(done, cx).is_some() {
            self.say(tw("library.used", &[&r.name]), cx);
            self.load_matches(cx);
            self.load_terms(cx);
            self.choose_resource(r, window, cx);
        }
    }

    fn show_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.shelves.tab = tab;
        self.shelves.chosen = None;
        self.shelves.template = None;
        self.shelves.new = None;
        self.shelves.lines.clear();
        self.shelves.deleted.clear();
        self.read_library(cx);
    }

    // ------------------------------------------------------------------ the page

    pub fn library_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let page = &self.shelves;
        let Some(query) = &page.query else {
            return div().into_any_element();
        };
        let tabs = Tab::ALL.into_iter().enumerate().map(|(i, tab)| {
            let on = tab == page.tab;
            div()
                .id(("library-tab", i))
                .role(gpui_kit::Role::Tab)
                .aria_label(t(tab.name()))
                .aria_selected(on)
                .pb_1()
                .border_b_2()
                .border_color(if on { look.accent } else { look.editor })
                .text_color(if on { look.text } else { look.text2 })
                .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
                .cursor_pointer()
                .hover(|d| d.text_color(look.text))
                .child(t(tab.name()))
                .on_click(cx.listener(move |this, _, _, cx| this.show_tab(tab, cx)))
        });
        let tabs: Vec<_> = tabs.collect();
        let mut parts = vec![
            div()
                .pt_2()
                .flex()
                .gap_4()
                .children(tabs)
                .into_any_element(),
            div()
                .pt_3()
                .pb_2()
                .flex()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .child(Input::new(query).small().aria_label(t("library.search"))),
                )
                .when(page.tab.kind().is_some(), |d| {
                    d.child(
                        Button::new("library-new")
                            .small()
                            .primary()
                            .label(t("library.new"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.begin_resource(None, window, cx);
                            })),
                    )
                    .child(
                        Button::new("library-import")
                            .small()
                            .label(t("library.import"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.ask_files(
                                    t("library.import"),
                                    false,
                                    |this, files, window, cx| {
                                        this.take_resource(files, window, cx);
                                    },
                                    window,
                                    cx,
                                );
                            })),
                    )
                })
                .into_any_element(),
        ];
        if page.tab == Tab::Tms && page.lines.len() > 1 {
            parts.push(
                div()
                    .pb_2()
                    .flex()
                    .child(
                        Button::new("library-replace")
                            .small()
                            .label(t("tmreplace.open"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.enter_page(Page::TmReplace, window, cx);
                            })),
                    )
                    .into_any_element(),
            );
        }
        if let Some(new) = &page.new {
            parts.push(self.new_resource(new, cx));
        }
        let words = query.read(cx).value().trim().to_lowercase();
        if page.tab == Tab::Templates {
            parts.extend(self.template_lines(&words, cx));
        } else {
            parts.extend(self.resource_lines(&words, cx));
            parts.extend(self.deleted_lines(cx));
        }
        let root = self.library().root().display().to_string();
        self.framed_page(t("library.title"), root, parts, cx)
            .into_any_element()
    }

    fn new_resource(&self, new: &New, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let is_tm = new.file.as_ref().is_some_and(|f| has_ending(f, "omegatm"));
        let field = |key: &str, state: &Entity<InputState>, pick: Option<AnyElement>| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .py(px(3.))
                .child(div().w(px(120.)).text_color(look.text2).child(t(key)))
                .child(
                    div()
                        .w(px(300.))
                        .child(Input::new(state).small().aria_label(t(key))),
                )
                .children(pick)
        };
        let title = new.file.as_ref().map_or_else(
            || t("library.new.title"),
            |f| tw("library.new.from", &[&file_name(f)]),
        );
        let pick = |id: &'static str, state: &Entity<InputState>| {
            Some(Self::language_list(id, state, false).into_any_element())
        };
        let both = format!(
            "{}, {}",
            names(&new.source.read(cx).value()),
            names(&new.target.read(cx).value())
        );
        div()
            .mb_3()
            .p_3()
            .rounded(px(4.))
            .border_1()
            .border_color(look.outline)
            .child(div().pb_1().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(field("library.name", &new.name, None))
            .when(!is_tm, |d| {
                d.child(field(
                    "library.source",
                    &new.source,
                    pick("library-source", &new.source),
                ))
                .child(field(
                    "library.target",
                    &new.target,
                    pick("library-target", &new.target),
                ))
                .child(self.hint(both).pl(px(128.)))
            })
            .child(
                div()
                    .pt_2()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("library-make")
                            .small()
                            .primary()
                            .label(t("library.make"))
                            .disabled(self.shelves.busy)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.make_resource(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("library-not")
                            .small()
                            .label(t("entry.cancel"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.shelves.new = None;
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }

    fn resource_lines(&self, words: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let page = &self.shelves;
        let has = |r: &Resource| {
            let a = &r.about;
            let both = [&a.source, &a.target].map(|c| language(c));
            [&r.name, &a.client, &a.subject, &a.domain, &a.description]
                .into_iter()
                .chain(&both)
                .any(|s| s.to_lowercase().contains(words))
        };
        let mut out = Vec::new();
        for (i, line) in page.lines.iter().enumerate() {
            let r = &line.resource;
            if !words.is_empty() && !has(r) {
                continue;
            }
            let chosen = page.chosen.as_ref();
            let open = chosen.is_some_and(|c| c.resource.path == r.path);
            let own = r.clone();
            let both = match r.about.languages() {
                Ok([from, to]) => tw(
                    "tm.languages",
                    &[&language(from.code()), &language(to.code())],
                ),
                Err(_) => t("library.no_languages"),
            };
            let entries = line.entries.map(|n| tw("bases.entries", &[&n]));
            out.push(
                div()
                    .id(("resource", i))
                    .role(gpui_kit::Role::Button)
                    .aria_label(r.name.clone())
                    .aria_expanded(open)
                    .py(px(7.))
                    .px_2()
                    .border_t_1()
                    .border_color(look.border)
                    .flex()
                    .items_center()
                    .gap_3()
                    .cursor_pointer()
                    .when(open, |d| d.bg(look.selected))
                    .when(!open, |d| d.hover(|d| d.bg(look.raised)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(r.name.clone()),
                    )
                    .child(
                        div()
                            .w(px(250.))
                            .flex_none()
                            .truncate()
                            .text_color(look.text2)
                            .child(both),
                    )
                    .child(
                        div()
                            .w(px(120.))
                            .flex_none()
                            .truncate()
                            .text_color(look.text2)
                            .child(r.about.client.clone()),
                    )
                    .child(
                        div()
                            .w(px(110.))
                            .flex_none()
                            .text_right()
                            .text_color(look.text2)
                            .children(entries),
                    )
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                        let chosen = this.shelves.chosen.as_ref();
                        let open = chosen.is_some_and(|c| c.resource.path == own.path);
                        if e.click_count() == 2 {
                            if !open {
                                this.choose_resource(own.clone(), window, cx);
                            }
                            this.open_resource(window, cx);
                        } else if open {
                            this.shelves.chosen = None;
                            cx.notify();
                        } else {
                            this.choose_resource(own.clone(), window, cx);
                        }
                    }))
                    .into_any_element(),
            );
            if let Some(c) = chosen.filter(|_| open) {
                out.push(self.resource_details(c, cx));
            }
        }
        if out.is_empty() {
            let key = if page.lines.is_empty() {
                "library.empty"
            } else {
                "library.nothing"
            };
            out.push(
                div()
                    .py_3()
                    .text_color(look.text3)
                    .child(t(key))
                    .into_any_element(),
            );
        }
        out
    }

    fn resource_details(&self, c: &Chosen, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let r = &c.resource;
        let busy = self.shelves.busy;
        let is_tm = r.kind == Kind::Tm;
        let button = |id: &'static str, key: &str| Button::new(id).small().label(t(key));
        let deleting = self.shelves.sure == Some(Sure::Delete);
        let used = c.users.as_ref().is_some_and(|u| !u.is_empty());
        let fits = self.open.as_ref().is_some_and(|o| {
            let uses = o.work.uses(r.kind, &r.path).unwrap_or_default();
            r.fits(o.work.source_language(), o.work.language()) && !uses.contains(o.work.language())
        });
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(
                button("library-open", "library.open")
                    .primary()
                    .on_click(cx.listener(|this, _, window, cx| this.open_resource(window, cx))),
            )
            .when(fits, |d| {
                d.child(
                    button("library-use", "library.use")
                        .on_click(cx.listener(|this, _, window, cx| this.use_resource(window, cx))),
                )
            })
            .child(
                button("library-add", "library.add")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.add_to_resource(window, cx))),
            )
            .child(
                button("library-export", "library.export")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.export_resource(window, cx))),
            )
            .child(
                button("library-copy", "library.copy")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.copy_resource(window, cx))),
            )
            .child(div().flex_1())
            .child(
                button(
                    "library-delete",
                    if deleting {
                        "library.delete.sure"
                    } else {
                        "library.delete"
                    },
                )
                .disabled(busy)
                .when(deleting, |b| b.danger())
                .on_click(cx.listener(|this, _, window, cx| {
                    this.library_sure(Sure::Delete, window, cx);
                })),
            );
        let other = c.name.read(cx).value().trim() != r.name;
        let name = div()
            .pt_3()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .w(px(120.))
                    .flex_none()
                    .text_color(look.text2)
                    .child(t("library.name")),
            )
            .child(
                div()
                    .flex_1()
                    .child(Input::new(&c.name).small().aria_label(t("library.name"))),
            )
            .when(other, |d| {
                d.child(
                    button("library-rename", "library.rename")
                        .disabled(busy)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.rename_resource(window, cx)),
                        ),
                )
            });
        let fields = FIELDS.iter().zip(&c.fields).filter_map(|(key, state)| {
            let of_languages = ["source", "target"].contains(key);
            if of_languages && is_tm {
                return None;
            }
            let label = if of_languages {
                t(&format!("library.{key}"))
            } else {
                t(&format!("details.{key}"))
            };
            let code = state.read(cx).value();
            let said = (of_languages && !code.trim().is_empty())
                .then(|| div().text_color(look.text3).child(names(&code)));
            Some(
                div()
                    .py(px(2.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(120.))
                            .flex_none()
                            .text_color(look.text2)
                            .child(label.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(state).small().aria_label(label)),
                    )
                    .children(said),
            )
        });
        let fields: Vec<_> = fields.collect();
        div()
            .px_2()
            .pt_2()
            .pb_4()
            .bg(look.panel)
            .child(buttons)
            .when(deleting && used, |d| {
                d.child(
                    div()
                        .pt_2()
                        .text_color(look.warning)
                        .child(t("library.delete.used")),
                )
            })
            .child(name)
            .children(fields)
            .children(self.users_part(c))
            .children(self.history_part(c))
            .children(self.versions_part(c, cx))
            .into_any_element()
    }

    fn small_heading(&self, key: &str) -> Div {
        div()
            .pt_3()
            .pb_1()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(self.look.text2)
            .child(t(key))
    }

    fn users_part(&self, c: &Chosen) -> Vec<Div> {
        let mut out = vec![self.small_heading("library.users")];
        let Some(users) = &c.users else {
            out.push(self.hint(t("library.users.looking")));
            return out;
        };
        out.extend(users.iter().map(|u| {
            div().py(px(1.)).child(match u {
                User::Template(name) => tw("library.users.template", &[name]),
                User::Project { path, languages } => {
                    let all: Vec<String> = languages.iter().map(|l| language(l.code())).collect();
                    let name = path.file_stem().unwrap_or_default().to_string_lossy();
                    tw("library.users.project", &[&name, &all.join(", ")])
                }
            })
        }));
        if users.is_empty() {
            out.push(div().child(t("library.users.none")));
        }
        out.push(self.hint(t("library.users.help")));
        out
    }

    fn history_part(&self, c: &Chosen) -> Vec<Div> {
        /// So many deeds are shown.
        const DEEDS: usize = 12;
        if c.history.is_empty() {
            return Vec::new();
        }
        let look = self.look;
        let mut out = vec![self.small_heading("library.history")];
        out.extend(c.history.iter().take(DEEDS).map(|e| {
            let deed = t(&format!("library.deed.{}", e.deed.name()));
            let detail = match e.deed {
                // which version it was, as it is said below
                Deed::Restored => tmx::time(&e.detail).map_or_else(String::new, moment),
                _ => e.detail.clone(),
            };
            let entries = e.entries.map(|n| tw("bases.entries", &[&n]));
            let more: Vec<String> = [Some(detail), entries]
                .into_iter()
                .flatten()
                .filter(|s| !s.is_empty())
                .collect();
            div()
                .py(px(1.))
                .flex()
                .gap_3()
                .child(
                    div()
                        .w(px(108.))
                        .flex_none()
                        .text_color(look.text3)
                        .child(moment(e.at)),
                )
                .child(
                    div()
                        .w(px(120.))
                        .flex_none()
                        .truncate()
                        .text_color(look.text2)
                        .child(e.by.clone()),
                )
                .child(div().child(deed))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(look.text2)
                        .child(more.join(", ")),
                )
        }));
        out
    }

    fn versions_part(&self, c: &Chosen, cx: &mut Context<Self>) -> Vec<Div> {
        if c.versions.is_empty() {
            return Vec::new();
        }
        let look = self.look;
        let mut out = vec![
            self.small_heading("library.versions"),
            self.hint(t("library.versions.help")),
        ];
        out.extend(c.versions.iter().enumerate().map(|(i, v)| {
            let sure = Sure::Restore(v.path.clone());
            let asked = self.shelves.sure.as_ref() == Some(&sure);
            div()
                .py(px(2.))
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .w(px(108.))
                        .flex_none()
                        .text_color(look.text2)
                        .child(moment(v.at)),
                )
                .child(
                    div()
                        .w(px(80.))
                        .flex_none()
                        .text_color(look.text3)
                        .child(size(v.size)),
                )
                .child(
                    Button::new(("library-version", i))
                        .xsmall()
                        .label(t(if asked {
                            "library.restore.sure"
                        } else {
                            "library.restore"
                        }))
                        .disabled(self.shelves.busy)
                        .when(asked, |b| b.danger())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.library_sure(sure.clone(), window, cx);
                        })),
                )
        }));
        out
    }

    fn deleted_lines(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.shelves.deleted.is_empty() {
            return Vec::new();
        }
        let look = self.look;
        let mut out = vec![
            self.heading(t("library.gone")).into_any_element(),
            self.hint(t("library.gone.help")).pb_1().into_any_element(),
        ];
        for (i, r) in self.shelves.deleted.iter().enumerate() {
            let sure = Sure::ForGood(r.path.clone());
            let asked = self.shelves.sure.as_ref() == Some(&sure);
            let own = r.clone();
            out.push(
                div()
                    .py(px(5.))
                    .border_t_1()
                    .border_color(look.border)
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().truncate().child(r.name.clone()))
                    .child(
                        Button::new(("library-back", i))
                            .small()
                            .label(t("project.put_back"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.put_resource_back(&own, window, cx);
                            })),
                    )
                    .child(
                        Button::new(("library-for-good", i))
                            .small()
                            .label(t(if asked {
                                "project.delete.sure"
                            } else {
                                "project.delete"
                            }))
                            .when(asked, |b| b.danger())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.library_sure(sure.clone(), window, cx);
                            })),
                    )
                    .into_any_element(),
            );
        }
        out
    }

    // ------------------------------------------------------------------ templates

    fn choose_template_of_library(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.shelves.sure = None;
        if self
            .shelves
            .template
            .take()
            .is_none_or(|(old, _)| old != name)
        {
            let text = name.clone();
            let state = cx.new(|cx| InputState::new(window, cx).default_value(text));
            self.shelves.template = Some((name, state));
        }
        cx.notify();
    }

    fn rename_template(&mut self, cx: &mut Context<Self>) {
        let Some((old, state)) = &self.shelves.template else {
            return;
        };
        let (old, new) = (old.clone(), state.read(cx).value().trim().to_owned());
        let mut all = self.shelves.templates.iter();
        let Some(template) = all.find(|t| t.name == old).cloned() else {
            return;
        };
        let taken = |t: &Template| t.name != old && t.name.to_lowercase() == new.to_lowercase();
        if self.shelves.templates.iter().any(taken) {
            return self.say_bad(tw("library.taken", &[&new]), cx);
        }
        let library = self.library();
        let done = library.save_template(&Template {
            name: new.clone(),
            ..template
        });
        let done = done.and_then(|()| {
            // with other capitals it is the same file on Windows
            if old.to_lowercase() == new.to_lowercase() {
                return Ok(());
            }
            library.delete_template(&old)
        });
        if self.tell(done, cx).is_some() {
            self.shelves.template = None;
            self.read_library(cx);
            self.say(tw("library.renamed", &[&old, &new]), cx);
        }
    }

    /// Reads the templates again, if they are shown.
    pub fn renew_templates(&mut self, cx: &mut Context<Self>) {
        let templates = self.library().templates();
        self.shelves.templates = self.tell(templates, cx).unwrap_or_default();
    }

    fn template_lines(&self, words: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let mut out = Vec::new();
        for (i, template) in self.shelves.templates.iter().enumerate() {
            let d = &template.details;
            let all = [&template.name, &d.client, &d.subject, &d.domain];
            if !words.is_empty() && !all.iter().any(|s| s.to_lowercase().contains(words)) {
                continue;
            }
            let chosen = self.shelves.template.as_ref();
            let open = chosen.filter(|(name, _)| *name == template.name);
            let name = template.name.clone();
            let targets: Vec<String> = template.targets.iter().map(|c| language(c)).collect();
            let both = if template.source.is_empty() {
                String::new()
            } else {
                tw(
                    "tm.languages",
                    &[&language(&template.source), &targets.join(", ")],
                )
            };
            out.push(
                div()
                    .id(("library-template", i))
                    .role(gpui_kit::Role::Button)
                    .aria_label(name.clone())
                    .aria_expanded(open.is_some())
                    .py(px(7.))
                    .px_2()
                    .border_t_1()
                    .border_color(look.border)
                    .flex()
                    .gap_3()
                    .cursor_pointer()
                    .when(open.is_some(), |d| d.bg(look.selected))
                    .when(open.is_none(), |d| d.hover(|d| d.bg(look.raised)))
                    .child(
                        div()
                            .w(px(280.))
                            .flex_none()
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(look.text2)
                            .child(both),
                    )
                    .child(
                        div()
                            .w(px(120.))
                            .flex_none()
                            .truncate()
                            .text_color(look.text2)
                            .child(d.client.clone()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.choose_template_of_library(name.clone(), window, cx);
                    }))
                    .into_any_element(),
            );
            if let Some((_, state)) = open {
                out.push(self.template_details(template, state, cx));
            }
        }
        if out.is_empty() {
            out.push(
                div()
                    .py_3()
                    .text_color(look.text3)
                    .child(t("library.no_templates"))
                    .into_any_element(),
            );
        }
        out
    }

    fn template_details(
        &self,
        template: &Template,
        state: &Entity<InputState>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = self.look;
        let asked = self.shelves.sure == Some(Sure::Template);
        let other = state.read(cx).value().trim() != template.name;
        let used = |key: &str, names: &[String]| {
            (!names.is_empty()).then(|| div().pt_1().child(tw(key, &[&names.join(", ")])))
        };
        let (of, whose) = (template.name.clone(), template.name.clone());
        let shown = template.name.clone();
        let queries = template.queries.as_ref().map(|q| {
            t(if q.own.is_some() {
                "queries.new.own"
            } else {
                "queries.new.common"
            })
        });
        let platforms: Vec<_> = template.platforms.iter().map(|p| p.name.clone()).collect();
        div()
            .px_2()
            .pt_2()
            .pb_4()
            .bg(look.panel)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("template-use")
                            .small()
                            .primary()
                            .label(t("library.template.use"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.new_from_template(&of, window, cx);
                            })),
                    )
                    .child(
                        Button::new("template-queries")
                            .small()
                            .label(Command::QuerySheet.short())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_query_window(For::Template(whose.clone()), window, cx);
                            })),
                    )
                    .child(
                        Button::new("template-shots")
                            .small()
                            .label(Command::ScreenshotSetup.short())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_shot_setup(For::Template(shown.clone()), window, cx);
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("template-delete")
                            .small()
                            .label(t(if asked {
                                "template.delete.sure"
                            } else {
                                "template.delete"
                            }))
                            .when(asked, |b| b.danger())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.library_sure(Sure::Template, window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .pt_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(120.))
                            .text_color(look.text2)
                            .child(t("library.name")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(state).small().aria_label(t("library.name"))),
                    )
                    .when(other, |d| {
                        d.child(
                            Button::new("template-rename")
                                .small()
                                .label(t("library.rename"))
                                .on_click(cx.listener(|this, _, _, cx| this.rename_template(cx))),
                        )
                    }),
            )
            .children(used("library.template.tms", &template.use_tms))
            .children(used("library.template.terms", &template.use_terms))
            .children(used("library.template.platforms", &platforms))
            .children(queries.map(|q| div().pt_1().child(tw("library.template.queries", &[&q]))))
            .child(self.hint(t("library.template.help")).pt_2())
            .into_any_element()
    }
}

fn has_ending(file: &Path, ending: &str) -> bool {
    file.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ending))
}

/// Puts the entries of a TMX file, or of another TM, in a TM of the library.
fn bring_tmx(library: &Library, r: &Resource, file: &Path, by: &str) -> Result<(), Error> {
    let mut memory = Memory::open(&r.path)?;
    let n = if has_ending(file, "omegatm") {
        let other = Memory::open(file)?;
        other.is_for(memory.source_language(), memory.target_language())?;
        memory.together(|m| {
            let mut n = 0;
            other.each(|e| {
                m.add(&e.entry)?;
                n += 1;
                Ok(true)
            })?;
            Ok(n)
        })?
    } else {
        let from = std::fs::File::open(file)
            .map_err(|e| Error::new("file.not_read", &[&file.display(), &e]))?;
        tmx::import(from, &mut memory)?.entries
    };
    library.note(r, Deed::Added, by, Some(n), &file_name(file))
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The window: which page it shows, the open project, and what each command does.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::{
    component::input::{Escape, InputEvent, InputState, TextareaState, Undo},
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Error, Face, Language, Text,
    limits::Measurer,
    project::{Comment, Event as Past, SegmentId},
    tm::analysis::Bands,
    workflow::{Role, Step},
};

use crate::{
    changes::taken_out,
    commands::{Command, Do, InsertMatch},
    concordance::Finder,
    entry::EntryForm,
    faces::{Show, Typing, View, text_of, view},
    filter::FilterBar,
    grammar::Tool,
    heights::{Heights, Key},
    home::HomePage,
    inside::TagBox,
    keys::KeysPage,
    library::LibraryPage,
    limits::LimitsPage,
    look::Look,
    marking::Marking,
    matches::Matches,
    pace::Pace,
    pages::{Busy, Coming, Filler, Making},
    panes::Panes,
    pick::Picker,
    quality::{Checks, Quality, Rules},
    replace::Replacer,
    reviewing::{Reviewing, is_review},
    settings::{Arrows, Settings, TabKey},
    spelling::{Misspelt, Spelling},
    tags,
    terms::{Browser, Terms},
    texts::{t, tw},
    tmlist::TmPage,
    views::{Listed, NewView},
    weights::Weighing,
    wizard::{NewProject, TemplateName},
    work::{Done, Progress, Undone, Work},
};

actions!(grid, [SwitchSide, SwitchSideBack]);

/// A draft is saved when nobody has typed for this long; leaving the segment saves it at once.
const IDLE: Duration = Duration::from_millis(1200);
/// How often what was done goes from the journal into the project file itself.
const SETTLE: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Source,
    Target,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Start,
    Grid,
    Settings,
    /// Documents to add.
    Add,
    /// Tags to mark.
    Marks,
    Memories,
    /// Pre-translation.
    Fill,
    Pseudo,
    /// A review file to make.
    Review,
    Analysis,
    /// The term bases of the project.
    Terms,
    /// The entries of one of them.
    Entries,
    /// One entry.
    Entry,
    /// What QA looks for.
    Checks,
    /// How long translations may be.
    Limits,
    /// A view to make.
    NewView,
    /// All views.
    Views,
    /// The project: its languages and documents.
    Home,
    /// Where the panes are.
    Panes,
    /// The keys of the commands.
    Keys,
    /// The library: its TMs, term bases and templates.
    Library,
    /// The entries of a TM.
    TmEntries,
}

/// What the program says at the bottom of the window for some seconds.
pub struct Note {
    pub text: SharedString,
    pub bad: bool,
    /// A file it is about, with a button to show it.
    pub file: Option<PathBuf>,
    pub until: Instant,
}

/// The project in the window and the segment being worked on.
pub struct Open {
    pub work: Work,
    pub list: ListState,
    /// Of all rows, also those never seen.
    pub heights: Heights,
    pub active: usize,
    /// Rows chosen with Ctrl or Shift, for commands on several.
    pub chosen: BTreeSet<usize>,
    pub anchor: usize,
    pub side: Side,
    /// The translation as it is in the box, not saved yet.
    pub typed: Option<Text>,
    pub typed_at: Instant,
    settled_at: Instant,
    /// The source can be typed in, only to try something: it is never saved.
    pub fixing: bool,
    pub progress: Progress,
    pub last_step: usize,
    pub comments: Vec<Comment>,
    pub history: Vec<Past>,
    pub from_file: Option<Text>,
    pub matches: Matches,
    pub terms: Terms,
    pub spelling: Spelling,
    pub rules: Rules,
    /// Measures translations, if the project has text styles.
    pub measurer: Option<Arc<Measurer>>,
    /// The text boxes of the rows in sight that are not open: when they were last drawn, and the box.
    pub closed: HashMap<(SegmentId, Side), (u64, Entity<TextareaState>)>,
}

pub struct Editor {
    pub settings: Settings,
    pub look: Look,
    pub page: Page,
    /// Where the settings page goes back to.
    pub back: Page,
    pub open: Option<Open>,
    pub source: Entity<TextareaState>,
    pub target: Entity<TextareaState>,
    pub comment: Entity<InputState>,
    pub go_to: Option<Entity<InputState>>,
    pub new_project: Option<NewProject>,
    /// Documents on their way into a project.
    pub coming: Option<Coming>,
    /// The tags of documents that are there already.
    pub marking: Option<Marking>,
    pub filler: Filler,
    pub busy: Option<Busy>,
    pub analysis: Option<Vec<(String, Bands)>>,
    /// The fields of what the words of the analysis count, when they are open.
    pub weighing: Option<Weighing>,
    /// The box for the name of a template.
    pub saving_template: Option<TemplateName>,
    /// The window for the tag rules of documents that come in, if it was opened.
    pub tag_window: Option<AnyWindowHandle>,
    /// The page of the project.
    pub home: Option<HomePage>,
    pub finder: Option<Finder>,
    pub shelves: LibraryPage,
    pub tm_page: Option<TmPage>,
    pub browser: Option<Browser>,
    pub entry: Option<EntryForm>,
    /// The list of QA's findings, when it is open.
    pub quality: Option<Quality>,
    pub checks: Option<Checks>,
    pub limits: Option<LimitsPage>,
    pub filter: FilterBar,
    pub replacer: Option<Replacer>,
    pub new_view: Option<NewView>,
    pub views: Listed,
    pub panes: Panes,
    pub keys: KeysPage,
    /// This, for what outlives a picture.
    pub me: WeakEntity<Self>,
    pub picker: Option<Picker>,
    pub tag_box: Option<TagBox>,
    /// The word that the menu was asked for on.
    pub misspelt: Option<Misspelt>,
    /// LanguageTool, its place in the settings, and what it said when it was tried; `true`: something is wrong.
    pub tool: Arc<Tool>,
    pub tool_box: Entity<InputState>,
    pub tool_said: Option<(String, bool)>,
    /// Words that are right in the open project.
    pub right_here: Rc<HashSet<String>>,
    pub note: Option<Note>,
    /// The ribbon's tab.
    pub tab: usize,
    /// The command whose key is being chosen.
    pub choosing_key: Option<Command>,
    pub name_box: Entity<InputState>,
    pub sample: Entity<TextareaState>,
    pub picture: u64,
    /// What is typed in the translation's box, with its bold and italics.
    typing: Typing,
    /// How pseudo-translations are made.
    pub making: Making,
    /// What a review file has.
    pub reviewing: Reviewing,
    pub pace: Pace,
    pub focus: FocusHandle,
    subscriptions: Vec<Subscription>,
}

impl Open {
    /// What the heights of the rows depend on.
    pub fn measure(&self, show: Show, changes: bool) {
        let size = |t: &Text| (t.chars().len(), t.tags().len());
        self.heights
            .set(self.work.rows().enumerate().map(|(row, s)| {
                let target = s.target();
                let key = Key {
                    id: s.id,
                    source: size(&s.source),
                    target: target.map(size).unwrap_or_default(),
                    taken: if changes { taken_out(s) } else { 0 },
                    show,
                };
                // the length, and tags that are missing or wrong, stand under the translation
                let measurer = self.measurer.as_ref();
                let placed =
                    measurer.is_some_and(|m| m.measure(&Text::default(), &s.room).is_some());
                let foot = s.max_length.is_some()
                    || placed
                    || target.is_some_and(|t| {
                        let none =
                            t.is_empty() || (t.tags().is_empty() && s.source.tags().is_empty());
                        !none && {
                            let check = t.check_tags_in(&s.source, self.work.has_faces(row));
                            !check.is_fine() || !check.changed.is_empty()
                        }
                    });
                (key, &s.source, target, foot)
            }));
    }
}

impl Editor {
    pub fn new(
        settings: Settings,
        files: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let look = Look::new(settings.dark);
        look.apply(cx);
        let text_box = |window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut state = TextareaState::new(window, cx)
                    .auto_grow(1, 200)
                    .context_menu(false)
                    .submit_on_enter(true);
                // a new term is what is selected in both, so both show it
                state.set_keeps_selection(true);
                state
            })
        };
        let (source, target) = (text_box(window, cx), text_box(window, cx));
        let sample = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 5)
                .default_value(t("settings.arrows.sample"))
        });
        let comment = cx.new(|cx| InputState::new(window, cx).placeholder(t("side.comment.add")));
        let name_box = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(Settings::default().person())
                .default_value(settings.name.clone())
        });
        let weak = cx.entity().downgrade();
        let mut subscriptions = vec![
            cx.subscribe_in(&target, window, Self::on_target),
            cx.subscribe_in(&source, window, Self::on_source),
            cx.subscribe_in(&comment, window, |this, _, e: &InputEvent, window, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.add_comment(window, cx);
                }
            }),
            cx.subscribe_in(&name_box, window, |this, name, e: &InputEvent, _, cx| {
                if matches!(e, InputEvent::Change) {
                    this.settings.name = name.read(cx).value().to_string();
                    this.save_settings(cx);
                }
            }),
            cx.intercept_keystrokes({
                let this = weak;
                move |e, _, cx| {
                    let took = this.update(cx, |this, cx| this.key_chosen(&e.keystroke, cx));
                    if took.unwrap_or_default() {
                        cx.stop_propagation();
                    }
                }
            }),
        ];
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
                if this
                    .update_in(cx, |this, window, cx| this.now_and_then(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        window.on_window_should_close(cx, {
            let this = cx.entity().downgrade();
            move |window, cx| {
                let (at, maximized) = match window.window_bounds() {
                    WindowBounds::Windowed(b) => (b, false),
                    WindowBounds::Maximized(b) | WindowBounds::Fullscreen(b) => (b, true),
                };
                // the project is closed here, not left to the end of the program
                this.update(cx, |this, cx| {
                    this.save_typed(cx);
                    this.finish_matches(cx);
                    this.leave_base(cx);
                    this.close_tm(cx);
                    this.open = None;
                    this.tool.stop();
                    let place = [at.origin.x, at.origin.y, at.size.width, at.size.height];
                    this.settings.window = Some(place.map(f32::from));
                    this.settings.maximized = maximized;
                    this.save_settings(cx);
                })
                .ok();
                true
            }
        });
        let (tool_box, changed) = Self::new_tool_box(&settings.languagetool, window, cx);
        subscriptions.push(changed);
        let mut this = Self {
            settings,
            look,
            page: Page::Start,
            back: Page::Start,
            open: None,
            source,
            target,
            comment,
            go_to: None,
            new_project: None,
            coming: None,
            marking: None,
            filler: Filler::default(),
            busy: None,
            analysis: None,
            home: None,
            tag_window: None,
            saving_template: None,
            weighing: None,
            finder: None,
            shelves: LibraryPage::default(),
            tm_page: None,
            browser: None,
            entry: None,
            quality: None,
            checks: None,
            limits: None,
            filter: FilterBar::new(window, cx),
            replacer: None,
            new_view: None,
            views: Listed::default(),
            panes: Panes::default(),
            keys: KeysPage::default(),
            me: cx.entity().downgrade(),
            picker: None,
            tag_box: None,
            misspelt: None,
            tool: Arc::default(),
            tool_box,
            tool_said: None,
            right_here: Rc::default(),
            note: None,
            tab: 0,
            choosing_key: None,
            name_box,
            sample,
            picture: 0,
            typing: Typing::default(),
            making: Making::default(),
            reviewing: Reviewing::default(),
            pace: Pace::default(),
            focus: cx.focus_handle(),
            subscriptions,
        };
        this.stop_tool();
        this.set_arrows(cx);
        this.focus.focus(window, cx);
        if !files.is_empty() {
            this.take_files(files, window, cx);
        }
        this
    }

    // ------------------------------------------------------------------ messages

    pub fn say(&mut self, text: String, cx: &mut Context<Self>) {
        self.note = Some(Note {
            text: text.into(),
            bad: false,
            file: None,
            until: Instant::now() + Duration::from_secs(5),
        });
        cx.notify();
    }

    /// Says that a file was written, with a button to show it.
    pub fn say_with_file(&mut self, text: String, file: &Path, cx: &mut Context<Self>) {
        self.note = Some(Note {
            text: text.into(),
            bad: false,
            file: Some(file.to_owned()),
            until: Instant::now() + Duration::from_secs(20),
        });
        cx.notify();
    }

    pub fn say_bad(&mut self, text: String, cx: &mut Context<Self>) {
        self.note = Some(Note {
            text: text.into(),
            bad: true,
            file: None,
            until: Instant::now() + Duration::from_secs(12),
        });
        cx.notify();
    }

    /// Tells of an error. Whether there was none.
    pub fn tell<T>(&mut self, done: Result<T, Error>, cx: &mut Context<Self>) -> Option<T> {
        match done {
            Ok(v) => Some(v),
            Err(e) => {
                self.say_bad(e.to_string(), cx);
                None
            }
        }
    }

    fn now_and_then(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.renew_filter(window, cx);
        if self
            .open
            .as_ref()
            .is_some_and(|o| o.typed.is_some() && o.typed_at.elapsed() > IDLE)
            && !self.target.read(cx).is_composing()
        {
            self.save_typed(cx);
            cx.notify();
        }
        // what was done to the open segment reaches the matches of the others, also when nobody leaves it
        if self.page == Page::Grid && self.open.as_ref().is_some_and(|o| o.work.has_changes()) {
            self.look_up(cx);
        }
        if let Some(o) = &mut self.open
            && o.settled_at.elapsed() > SETTLE
            && o.typed.is_none()
        {
            o.settled_at = Instant::now();
            // nothing is lost if it cannot be done now
            let _ = o.work.settle();
            if self.page == Page::Grid {
                self.renew_terms(cx);
            }
        }
        if self.note.as_ref().is_some_and(|n| n.until < Instant::now()) {
            self.note = None;
            cx.notify();
        }
    }

    pub fn save_settings(&mut self, cx: &mut Context<Self>) {
        if !self.settings.save() {
            self.say_bad(t("settings.not_saved"), cx);
        }
        cx.notify();
    }

    // ------------------------------------------------------------------ projects and files

    pub fn start_work(&mut self, work: Work, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.opened(work.path().to_owned());
        self.leave_base(cx);
        self.close_tm(cx);
        self.save_settings(cx);
        window.set_window_title(&tw("app.title.project", &[&work.name()]));
        let list = ListState::new(work.len(), ListAlignment::Top, px(400.));
        self.open = Some(Open {
            progress: work.progress(),
            last_step: work.last_step(),
            work,
            list,
            heights: Heights::default(),
            active: 0,
            chosen: BTreeSet::new(),
            anchor: 0,
            side: Side::Target,
            typed: None,
            typed_at: Instant::now(),
            settled_at: Instant::now(),
            fixing: false,
            comments: Vec::new(),
            history: Vec::new(),
            from_file: None,
            matches: Matches::default(),
            terms: Terms::default(),
            spelling: Spelling::default(),
            rules: Rules::default(),
            measurer: None,
            closed: HashMap::new(),
        });
        if let Some(o) = &self.open {
            o.measure(self.settings.show(), self.settings.changes);
        }
        self.new_project = None;
        self.coming = None;
        self.page = Page::Grid;
        let first = self
            .open
            .as_ref()
            .and_then(|o| {
                // where the work goes on; a new document starts at its first row
                let n = o.work.len();
                o.work.next_unconfirmed(n.saturating_sub(1))
            })
            .unwrap_or_default();
        self.load_rules(cx);
        self.jump(first, window, cx);
        self.load_matches(cx);
        self.load_terms(cx);
    }

    pub fn open_project(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        self.close_project(window, cx);
        let done = Work::open(path, &self.settings.person());
        if let Some(work) = self.tell(done, cx) {
            self.start_work(work, window, cx);
        }
    }

    pub fn close_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_typed(cx);
        self.finish_matches(cx);
        self.open = None;
        self.finder = None;
        self.leave_base(cx);
        self.close_tm(cx);
        self.entry = None;
        self.quality = None;
        self.checks = None;
        self.replacer = None;
        self.filter = FilterBar::new(window, cx);
        self.busy = None;
        self.analysis = None;
        self.home = None;
        self.saving_template = None;
        self.go_to = None;
        self.page = Page::Start;
        self.focus.focus(window, cx);
        window.set_window_title(&t("app.title"));
        cx.notify();
    }

    /// Files that were dropped on the window or given when starting.
    pub fn take_files(&mut self, files: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let is_project = |p: &&PathBuf| p.extension().is_some_and(|e| e == "omegaq");
        if let Some(project) = files.iter().find(is_project) {
            let project = project.clone();
            self.open_project(&project, window, cx);
            let others: Vec<PathBuf> = files.into_iter().filter(|f| !is_project(&f)).collect();
            if self.open.is_some() && !others.is_empty() {
                self.take_files(others, window, cx);
            }
        } else if let [file] = files.as_slice()
            && self.open.is_some()
            && self.page == Page::Grid
            && is_review(file)
        {
            // a review file that came back is no document to translate
            self.save_typed(cx);
            self.take_review(file, window, cx);
        } else if self.page == Page::Library {
            self.take_resource(files, window, cx);
        } else if self.open.is_some() && self.page == Page::Memories {
            self.take_tms(files, window, cx);
        } else if self.open.is_some() && self.page == Page::Terms {
            self.take_bases(files, cx);
        } else if self.open.is_some() && matches!(self.page, Page::Grid | Page::Add) {
            self.begin_adding(files, window, cx);
        } else if self.new_project.is_some() {
            self.new_files(files, window, cx);
        } else {
            self.page = Page::Start;
            self.begin_new_project(files, window, cx);
        }
    }

    /// Asks for files, and does something with them.
    pub fn ask_files(
        &mut self,
        prompt: String,
        multiple: bool,
        then: impl FnOnce(&mut Self, Vec<PathBuf>, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple,
            prompt: Some(prompt.into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                this.update_in(cx, |this, window, cx| then(this, paths, window, cx))
                    .ok();
            }
        })
        .detach();
    }

    /// Asks where to write a file.
    pub fn ask_new_file(
        &mut self,
        folder: &Path,
        name: &str,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = cx.prompt_for_new_path(folder, Some(name));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(path))) = path.await {
                this.update_in(cx, |this, window, cx| then(this, path, window, cx))
                    .ok();
            }
        })
        .detach();
    }

    fn export(&mut self, to: &Path, cx: &mut Context<Self>) {
        self.save_typed(cx);
        let gate = self.quality_gate(cx);
        if let Some(([errors, _], true)) = gate {
            return self.say_bad(tw("qa.stopped", &[&errors]), cx);
        }
        let Some(o) = &self.open else {
            return;
        };
        let empty = o.work.empty();
        let wrong = o.work.wrong_tags();
        let unconfirmed = self.settings.unconfirmed();
        let not = o.work.not_confirmed();
        let done = o.work.export(to, unconfirmed);
        if self.tell(done, cx).is_none() {
            return;
        }
        let mut text = tw("export.done", &[&to.display()]);
        if empty > 0 {
            text.push('\n');
            text.push_str(&tw("export.empty", &[&empty]));
        }
        if not > 0 {
            text.push('\n');
            let key = if self.settings.only_confirmed {
                "export.left_out"
            } else {
                "export.unconfirmed"
            };
            text.push_str(&tw(key, &[&not]));
        }
        if wrong > 0 {
            text.push(' ');
            text.push_str(&tw("export.tags", &[&wrong]));
        }
        if let Some(([errors, warnings], _)) = gate.filter(|(n, _)| *n != [0, 0]) {
            text.push('\n');
            text.push_str(&tw("export.quality", &[&errors, &warnings]));
        }
        self.note = Some(Note {
            text: text.into(),
            bad: empty > 0 || wrong > 0,
            file: Some(to.to_owned()),
            until: Instant::now() + Duration::from_secs(20),
        });
        cx.notify();
    }

    // ------------------------------------------------------------------ the open segment

    /// The rows are other ones than before: draws all again and goes to one.
    pub fn rows_changed(
        &mut self,
        row: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(o) = &mut self.open else {
            return;
        };
        let n = o.work.len();
        if o.list.item_count() == n {
            o.list.remeasure();
        } else {
            o.list.reset(n);
        }
        o.closed.clear();
        o.chosen.clear();
        o.measure(self.settings.show(), self.settings.changes);
        o.progress = o.work.progress();
        o.last_step = o.work.last_step();
        let row = row.unwrap_or(o.active);
        o.typed = None;
        if n > 0 {
            self.go(row, window, cx);
        }
        cx.notify();
    }

    /// There is a row more, because somebody went to a segment that the filter hides.
    pub fn view_changed(&mut self) {
        let show = self.settings.show();
        if let Some(o) = &self.open
            && o.list.item_count() != o.work.len()
        {
            o.list.reset(o.work.len());
            o.measure(show, self.settings.changes);
        }
    }

    /// Texts or states of some rows changed, not how many rows there are.
    fn texts_changed(&mut self, before: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &self.open else {
            return;
        };
        let row = (o.work.len() == before).then_some(o.active);
        let chosen = o.chosen.clone();
        self.rows_changed(row, window, cx);
        if let Some(o) = &mut self.open {
            o.chosen = chosen;
        }
    }

    /// Saves what was typed as a draft.
    pub fn save_typed(&mut self, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else {
            return;
        };
        let Some(text) = o.typed.take() else {
            return;
        };
        let done = o.work.keep_draft(o.active, &text);
        o.progress = o.work.progress();
        self.tell(done, cx);
    }

    /// What is in the box of the open segment.
    pub fn now_typed(&self) -> Text {
        self.open
            .as_ref()
            .and_then(|o| {
                let saved = || o.work.get(o.active)?.target().cloned();
                o.typed.clone().or_else(saved)
            })
            .unwrap_or_default()
    }

    /// Opens a segment with the caret at a place of its source or translation (the end when none is given).
    pub fn open_row(
        &mut self,
        row: usize,
        side: Side,
        at: Option<(usize, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_typed(cx);
        self.tag_box = None;
        let show = self.settings.show();
        let Some(o) = &mut self.open else {
            return;
        };
        let Some(s) = o.work.get(row) else {
            return;
        };
        let (id, source, target) = (
            s.id,
            s.source.clone(),
            s.target().cloned().unwrap_or_default(),
        );
        let before = std::mem::replace(&mut o.active, row);
        o.work.stand(row);
        if before != row {
            o.fixing = false;
            o.work.draft_done();
        }
        o.side = side;
        o.comments = o.work.comments(row);
        o.history = o.work.history(row);
        o.from_file = o.work.file_text(row);
        let old = o.work.get(before).map(|s| s.id);
        o.closed
            .retain(|(seg, _), _| *seg != id && Some(*seg) != old);
        o.list.remeasure_items(before..before + 1);
        o.list.remeasure_items(row..row + 1);
        let views = [view(&source, &source, show), view(&target, &source, show)];
        for (state, view) in [&self.source, &self.target].into_iter().zip(&views) {
            state.update(cx, |s, cx| {
                s.set_value(view.content.clone(), window, cx);
            });
        }
        self.typing = Typing::begin(&views[1]);
        // setting a text says that it changed
        if let Some(o) = &mut self.open {
            o.typed = None;
        }
        self.dress_open(cx);
        let (focused, len) = match side {
            Side::Source => (&self.source, views[0].value.len()),
            Side::Target => (&self.target, views[1].value.len()),
        };
        let (at, after) = at.unwrap_or((len, true));
        focused.update(cx, |s, cx| {
            s.place_caret(at.min(len), after, cx);
            s.focus(window, cx);
        });
        self.spell_open(cx);
        self.look_up(cx);
        self.find_terms(cx);
        cx.notify();
    }

    pub fn go(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &self.open else {
            return;
        };
        let last = o.work.len().saturating_sub(1);
        let row = row.min(last);
        // the row and the one after it, so that the next text is always in sight
        o.list.scroll_to_reveal_item((row + 1).min(last));
        o.list.scroll_to_reveal_item(row);
        self.open_row(row, Side::Target, None, window, cx);
    }

    /// Goes to a row far away: it is then near the top.
    pub fn jump(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(o) = &self.open {
            o.list.scroll_to(ListOffset {
                item_ix: row.saturating_sub(3),
                offset_in_item: px(0.),
            });
        }
        self.open_row(row, Side::Target, None, window, cx);
    }

    /// The box of the translation has another text than before.
    fn typed(
        &mut self,
        target: &Entity<TextareaState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let show = self.settings.show();
        let (value, caret, composing) = {
            let s = target.read(cx);
            (s.value().to_string(), s.cursor(), s.is_composing())
        };
        let Some(o) = &mut self.open else {
            return;
        };
        let free = o.work.has_faces(o.active);
        let Some(s) = o.work.get(o.active) else {
            return;
        };
        let known: Vec<&Text> = s.target().into_iter().chain([&s.source]).collect();
        let (spans, new) = self.typing.follow(&value, caret);
        let mut text = text_of(&value, &spans, &known);
        if composing {
            // not finished: only the places are kept
            (self.typing.value, self.typing.spans) = (value, spans);
        } else {
            let mut seen = view(&text, &s.source, show);
            if let Some((at, look)) = self.typing.next.take()
                && !new.is_empty()
                && at == new.start
                && seen.value == value
                && let Some(spans) = seen.with_look(&new, &s.source, s.face, free, |_| look)
            {
                text = text_of(&value, &spans, &known);
                seen = view(&text, &s.source, show);
            }
            let same = seen.value == value;
            target.update(cx, |s, cx| {
                // a tag typed or pasted as text becomes a block
                if same {
                    s.set_tokens(seen.content.clone(), cx).ok();
                } else {
                    s.set_value(seen.content.clone(), window, cx);
                    s.place_caret(seen.value.len(), true, cx);
                }
            });
            self.typing.now(seen.value, seen.spans);
        }
        self.pace.typed();
        o.typed = Some(text);
        o.typed_at = Instant::now();
        o.list.remeasure_items(o.active..o.active + 1);
        if !composing {
            self.dress_open(cx);
        }
        cx.notify();
    }

    /// The translation as the box shows it, what is chosen in it, and the source.
    fn in_box(&self, cx: &App) -> Option<(View, Range<usize>, Text, Face)> {
        let o = self.open.as_ref()?;
        let s = o.work.get(o.active)?;
        let known: Vec<&Text> = s.target().into_iter().chain([&s.source]).collect();
        let text = text_of(&self.typing.value, &self.typing.spans, &known);
        let seen = view(&text, &s.source, self.settings.show());
        let chosen = self.target.read(cx).selected_range();
        Some((seen, chosen, s.source.clone(), s.face))
    }

    /// Gives what is chosen in the translation another look, or what is typed next when nothing is.
    fn change_look(
        &mut self,
        look: impl Fn(Face) -> Face,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((seen, chosen, source, base)) = self.in_box(cx) else {
            return;
        };
        let Some(o) = &mut self.open else {
            return;
        };
        if let Some(why) = o.work.why_not(o.active) {
            return self.say_bad(why.to_string(), cx);
        }
        if !self.settings.faces {
            return self.say(t("face.as_tags"), cx);
        }
        o.side = Side::Target;
        self.target.update(cx, |s, cx| s.focus(window, cx));
        if chosen.is_empty() {
            let now = match self.typing.next {
                Some((at, face)) if at == chosen.start => face,
                _ => seen.face_of(&chosen, base),
            };
            self.typing.next = Some((chosen.start, look(now)));
            return cx.notify();
        }
        let free = o.work.has_faces(o.active);
        let Some(spans) = seen.with_look(&chosen, &source, base, free, look) else {
            return self.say_bad(t("face.none"), cx);
        };
        let known = o.work.get(o.active).and_then(|s| s.target());
        let known: Vec<&Text> = known.into_iter().chain([&source]).collect();
        let text = text_of(&seen.value, &spans, &known);
        let seen = view(&text, &source, self.settings.show());
        self.typing.now(seen.value, seen.spans);
        o.typed = Some(text);
        o.typed_at = Instant::now();
        o.list.remeasure_items(o.active..o.active + 1);
        self.dress_open(cx);
        cx.notify();
    }

    /// Bold or not, italics or not...
    fn toggle_face(&mut self, face: Face, window: &mut Window, cx: &mut Context<Self>) {
        let on = self.face_now(cx).has(face);
        let look = move |f: Face| if on { f.without(face) } else { f.and(face) };
        self.change_look(look, window, cx);
    }

    /// The look of what is chosen in the translation, or of what is typed next.
    pub fn face_now(&self, cx: &App) -> Face {
        let Some((seen, chosen, _, base)) = self.in_box(cx) else {
            return Face::PLAIN;
        };
        match self.typing.next {
            Some((at, face)) if chosen.is_empty() && at == chosen.start => face,
            _ => seen.face_of(&chosen, base),
        }
    }

    /// Another text in the open segment's box; the box can take it back.
    pub fn set_translation(&mut self, text: &Text, window: &mut Window, cx: &mut Context<Self>) {
        let show = self.settings.show();
        let Some(o) = &mut self.open else {
            return;
        };
        o.side = Side::Target;
        let Some(s) = o.work.get(o.active) else {
            return;
        };
        let new = view(text, &s.source, show);
        // the box says that it changed, and then its bold and italics are known
        let now = (self.typing.value.clone(), self.typing.spans.clone());
        self.typing.now(new.value.clone(), new.spans);
        (self.typing.value, self.typing.spans) = now;
        self.target.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
            s.replace(new.value, window, cx);
        });
    }

    fn on_target(
        &mut self,
        target: &Entity<TextareaState>,
        e: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match e {
            InputEvent::Change => self.typed(target, window, cx),
            InputEvent::PressEnter { secondary, shift } => {
                if !*secondary && !*shift {
                    self.run(Command::Next, window, cx);
                }
            }
            InputEvent::Focus => self.set_side(Side::Target, cx),
            InputEvent::Blur => {}
        }
    }

    fn on_source(
        &mut self,
        source: &Entity<TextareaState>,
        e: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match e {
            InputEvent::Change => {
                let value = source.read(cx).value().to_string();
                if let Some(s) = self.open.as_ref().and_then(|o| o.work.get(o.active)) {
                    // it is never saved: its bold and italics go where the box takes them
                    let show = Show {
                        faces: false,
                        ..self.settings.show()
                    };
                    let content =
                        view(&text_of(&value, &[], &[&s.source]), &s.source, show).content;
                    source.update(cx, |s, cx| {
                        s.set_tokens(content, cx).ok();
                    });
                }
            }
            InputEvent::PressEnter { secondary, shift } => {
                if !*secondary && !*shift {
                    self.run(Command::Next, window, cx);
                }
            }
            InputEvent::Focus => self.set_side(Side::Source, cx),
            InputEvent::Blur => {}
        }
    }

    fn set_side(&mut self, side: Side, cx: &mut Context<Self>) {
        if let Some(o) = &mut self.open
            && o.side != side
        {
            o.side = side;
            cx.notify();
        }
    }

    pub fn switch_side(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.tab == TabKey::Segment {
            let command = if back {
                Command::Previous
            } else {
                Command::Next
            };
            return self.run(command, window, cx);
        }
        let Some(o) = &mut self.open else {
            return;
        };
        let (side, to) = match o.side {
            Side::Source => (Side::Target, &self.target),
            Side::Target => (Side::Source, &self.source),
        };
        o.side = side;
        to.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    pub fn insert_tag(
        &mut self,
        tag: &omegaq_core::Tag,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(turn) = tag.turn().filter(|t| t.whole && self.settings.faces) {
            return self.change_look(move |f| turn.turned(f), window, cx);
        }
        let token = tags::token(tag, self.settings.short_tags);
        self.target.update(cx, |s, cx| {
            s.focus(window, cx);
            s.replace_with_token(token, window, cx).ok();
        });
    }

    pub fn use_from_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.open.as_ref().and_then(|o| o.from_file.clone()) else {
            return;
        };
        self.set_translation(&text, window, cx);
    }

    fn add_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.comment.read(cx).value().trim().to_owned();
        let Some(o) = &mut self.open else {
            return;
        };
        if text.is_empty() {
            return;
        }
        let done = o.work.comment(o.active, &text);
        o.comments = o.work.comments(o.active);
        if self.tell(done, cx).is_some() {
            self.comment.update(cx, |s, cx| s.set_value("", window, cx));
        }
        cx.notify();
    }

    // ------------------------------------------------------------------ commands

    /// The rows a command is for: the chosen ones, or the open one.
    pub fn rows(&self) -> Vec<usize> {
        match &self.open {
            Some(o) if o.chosen.len() > 1 => o.chosen.iter().copied().collect(),
            Some(o) => vec![o.active],
            None => Vec::new(),
        }
    }

    fn count(done: Done) -> String {
        let mut text = tw("rows.changed", &[&done.changed]);
        if done.already > 0 {
            text.push_str(&tw("rows.already", &[&done.already]));
        }
        if done.left > 0 {
            text.push_str(&tw("rows.left", &[&done.left]));
        }
        text
    }

    /// Does something to the chosen rows and says how many it changed.
    fn on_rows(
        &mut self,
        what: &str,
        act: impl FnOnce(&mut Work, &[usize]) -> Result<Done, Error>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_typed(cx);
        let rows = self.rows();
        let Some(o) = &mut self.open else {
            return;
        };
        let before = o.work.len();
        let several = rows.len() > 1;
        let why = o.work.why_not(o.active);
        let done = act(&mut o.work, &rows);
        let Some(done) = self.tell(done, cx) else {
            return;
        };
        self.texts_changed(before, window, cx);
        if several {
            self.say(format!("{what}: {}", Self::count(done)), cx);
        } else if done.changed > 0 {
            self.say(what.to_owned(), cx);
        } else if let Some(why) = why {
            self.say_bad(why.to_string(), cx);
        }
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.rows().len() > 1 {
            return self.on_rows(&t("done.confirmed"), Work::confirm_rows, window, cx);
        }
        let text = self.now_typed();
        let to_unconfirmed = self.settings.to_unconfirmed;
        let Some(o) = &mut self.open else {
            return;
        };
        let (row, before) = (o.active, o.work.len());
        if before == 0 {
            return;
        }
        let number = o.work.number(row);
        let done = o.work.confirm(row, &text);
        if done.is_ok() {
            o.typed = None;
        }
        if self.tell(done, cx).is_none() {
            return;
        }
        let Some(o) = &mut self.open else {
            return;
        };
        o.progress = o.work.progress();
        o.last_step = o.last_step.max(o.work.last_step());
        let check = o.work.tags(row);
        let found = self.check_row(row, cx);
        let Some(o) = &mut self.open else {
            return;
        };
        let next = if to_unconfirmed {
            o.work.next_unconfirmed(row).unwrap_or(row)
        } else {
            (row + 1).min(o.work.len().saturating_sub(1))
        };
        if o.work.len() != before {
            self.rows_changed(Some(next), window, cx);
        } else if to_unconfirmed && next != row + 1 {
            self.jump(next, window, cx);
        } else {
            self.go(next, window, cx);
        }
        if let Some(first) = found.first() {
            let mut text = tw("done.confirmed_qa", &[&number, &first.message]);
            if found.len() > 1 {
                text.push(' ');
                text += &tw("done.confirmed_more", &[&(found.len() - 1)]);
            }
            self.say_bad(text, cx);
        } else if check.is_fine() {
            self.say(t("done.confirmed"), cx);
        } else {
            self.say_bad(tw("done.confirmed_tags", &[&number]), cx);
        }
    }

    pub fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        if command.needs_project() && (self.open.is_none() || self.page != Page::Grid) {
            return;
        }
        match command {
            Command::Confirm => {
                if self.comment.read(cx).focus_handle(cx).is_focused(window) {
                    self.add_comment(window, cx);
                } else {
                    self.confirm(window, cx);
                }
            }
            Command::TakeBack => self.on_rows(&t("done.taken_back"), Work::take_back, window, cx),
            Command::CopySource => self.on_rows(&t("done.copied"), Work::copy_source, window, cx),
            Command::Clear => self.on_rows(&t("done.cleared"), Work::clear, window, cx),
            Command::Lock => {
                let mut locked = false;
                self.on_rows(
                    &t("done.lock"),
                    |w, rows| {
                        let (lock, done) = w.lock(rows)?;
                        locked = lock;
                        Ok(done)
                    },
                    window,
                    cx,
                );
                if self.rows().len() == 1 {
                    self.say(
                        t(if locked {
                            "done.locked"
                        } else {
                            "done.unlocked"
                        }),
                        cx,
                    );
                }
            }
            Command::DiscardDraft => self.discard_draft(window, cx),
            Command::Previous => {
                let row = self.open.as_ref().map_or(0, |o| o.active);
                self.go(row.saturating_sub(1), window, cx);
            }
            Command::Next => {
                let row = self.open.as_ref().map_or(0, |o| o.active);
                self.go(row + 1, window, cx);
            }
            Command::NextUnconfirmed => {
                let next = self
                    .open
                    .as_ref()
                    .and_then(|o| o.work.next_unconfirmed(o.active));
                match next {
                    Some(row) => self.jump(row, window, cx),
                    None => self.say(t("done.all_confirmed"), cx),
                }
            }
            Command::GoTo => self.ask_row(window, cx),
            Command::NextTag => {
                let typed = self.now_typed();
                let missing = self.open.as_ref().and_then(|o| {
                    let s = o.work.get(o.active)?;
                    let check = typed.check_tags_in(&s.source, o.work.has_faces(o.active));
                    check.missing.into_iter().next()
                });
                match missing {
                    Some(tag) => self.insert_tag(&tag, window, cx),
                    None => self.say(t("tags.none_missing"), cx),
                }
            }
            Command::EditTag => self.open_tag_box(window, cx),
            Command::Undo => {
                // the text box first; what it has not, comes back here (see `undo`)
                let target = self.target.read(cx).focus_handle(cx);
                target.focus(window, cx);
                window.dispatch_action(Box::new(Undo), cx);
            }
            Command::Join => {
                self.save_typed(cx);
                let Some(o) = &mut self.open else {
                    return;
                };
                let done = o.work.join(o.active);
                if let Some(row) = self.tell(done, cx) {
                    self.rows_changed(Some(row), window, cx);
                    self.say(t("done.joined"), cx);
                }
            }
            Command::Split => self.split(window, cx),
            Command::FixSource => {
                if let Some(o) = &mut self.open {
                    o.fixing = !o.fixing;
                    let (row, fixing) = (o.active, o.fixing);
                    self.open_row(row, Side::Source, None, window, cx);
                    self.say(
                        t(if fixing {
                            "done.fixing"
                        } else {
                            "done.not_fixing"
                        }),
                        cx,
                    );
                }
            }
            Command::Bold => self.toggle_face(Face::BOLD, window, cx),
            Command::Italic => self.toggle_face(Face::ITALIC, window, cx),
            Command::Underline => self.toggle_face(Face::UNDERLINED, window, cx),
            Command::Faces => {
                self.save_typed(cx);
                self.settings.faces = !self.settings.faces;
                self.save_settings(cx);
                self.rows_changed(None, window, cx);
            }
            Command::ShortTags => {
                self.settings.short_tags = !self.settings.short_tags;
                self.save_settings(cx);
                self.save_typed(cx);
                self.rows_changed(None, window, cx);
            }
            Command::SidePane => {
                self.settings.side = !self.settings.side;
                self.save_settings(cx);
                if let Some(o) = &self.open {
                    o.list.remeasure();
                }
            }
            Command::Look => {
                self.settings.dark = !self.settings.dark;
                self.look = Look::new(self.settings.dark);
                self.look.apply(cx);
                self.save_settings(cx);
            }
            Command::Ribbon => {
                self.settings.ribbon = !self.settings.ribbon;
                self.save_settings(cx);
            }
            Command::NewProject => {
                self.close_project(window, cx);
                self.begin_new_project(Vec::new(), window, cx);
            }
            Command::OpenProject => self.ask_files(
                t("start.open"),
                false,
                |this, files, window, cx| this.take_files(files, window, cx),
                window,
                cx,
            ),
            Command::AddDocuments => self.ask_files(
                t("start.files.add"),
                true,
                |this, files, window, cx| this.begin_adding(files, window, cx),
                window,
                cx,
            ),
            Command::Concordance => self.open_finder(window, cx),
            Command::NewView => self.begin_view(Vec::new(), window, cx),
            Command::RenewView => self.renew_open_view(window, cx),
            Command::Home => self.enter_page(Page::Home, window, cx),
            Command::Library => self.enter_page(Page::Library, window, cx),
            Command::Views => self.enter_page(Page::Views, window, cx),
            Command::Panes => self.begin_panes(window, cx),
            Command::Keys => self.begin_keys(window, cx),
            Command::Memories => self.enter_page(Page::Memories, window, cx),
            Command::NewTerm => self.new_term(window, cx),
            Command::QuickTerm => self.quick_term(cx),
            Command::TermBases => self.enter_page(Page::Terms, window, cx),
            Command::Quality => self.toggle_quality(window, cx),
            Command::Checks => self.enter_page(Page::Checks, window, cx),
            Command::Limits => self.enter_page(Page::Limits, window, cx),
            Command::Find => self.open_replacer(false, window, cx),
            Command::Replace => self.open_replacer(true, window, cx),
            Command::FindNext => self.find_next(window, cx),
            Command::Pick => self.open_picker(window, cx),
            Command::Spelling => {
                self.settings.spelling = !self.settings.spelling;
                self.save_settings(cx);
                self.load_spelling(true, cx);
            }
            Command::Filter => self.go_to_filter(window, cx),
            Command::FilterBar => {
                self.settings.filter = !self.settings.filter;
                self.save_settings(cx);
                if !self.settings.filter && !self.filter.is_empty() {
                    self.clear_filter(window, cx);
                }
            }
            Command::Pretranslate => self.enter_page(Page::Fill, window, cx),
            Command::Analyse => self.enter_page(Page::Analysis, window, cx),
            Command::MarkTags => self.enter_page(Page::Marks, window, cx),
            Command::Pseudo => self.enter_page(Page::Pseudo, window, cx),
            Command::MatchColumn => {
                self.settings.match_column = !self.settings.match_column;
                self.save_settings(cx);
                if let Some(o) = &self.open {
                    o.list.remeasure();
                }
                self.rate_rows(cx);
            }
            Command::Export => {
                if let Some(to) = self.open.as_ref().and_then(|o| o.work.export_path()) {
                    self.export(&to, cx);
                }
            }
            Command::ExportTo => {
                let to = self.open.as_ref().and_then(|o| o.work.export_path());
                if let Some(to) = to {
                    let folder = self
                        .open
                        .as_ref()
                        .and_then(|o| o.work.path().parent())
                        .unwrap_or(Path::new(""))
                        .to_owned();
                    let name = to.file_name().unwrap_or_default().to_string_lossy();
                    self.ask_new_file(
                        &folder,
                        &name,
                        |this, path, _, cx| this.export(&path, cx),
                        window,
                        cx,
                    );
                }
            }
            Command::ExportAll => {
                self.save_typed(cx);
                let Some(o) = &self.open else {
                    return;
                };
                let Some(to) = o.work.export_all_path() else {
                    return self.say_bad(t("export.not_a_table"), cx);
                };
                let done = o.work.export_all(&to, self.settings.unconfirmed());
                if self.tell(done, cx).is_some() {
                    self.say_with_file(tw("export.done", &[&to.display()]), &to, cx);
                }
            }
            Command::TrackChanges
            | Command::ShowChanges
            | Command::NextChange
            | Command::Accept
            | Command::Reject
            | Command::AcceptSegment
            | Command::RejectSegment
            | Command::AcceptDocument
            | Command::RejectDocument
            | Command::Highlight1
            | Command::Highlight2
            | Command::Highlight3
            | Command::Highlight4
            | Command::Highlight5
            | Command::NoHighlight => self.run_change(command, window, cx),
            Command::ExportReview => self.enter_page(Page::Review, window, cx),
            Command::ImportReview => self.ask_review(window, cx),
            Command::CloseProject => self.close_project(window, cx),
            Command::Settings => self.open_settings(window, cx),
        }
    }

    fn discard_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_typed(cx);
        let Some(o) = &mut self.open else {
            return;
        };
        let done = o.work.discard_draft(o.active);
        match self.tell(done, cx) {
            Some(true) => {
                self.rows_changed(None, window, cx);
                self.say(t("done.discarded"), cx);
            }
            Some(false) => self.say(t("done.no_draft"), cx),
            None => {}
        }
    }

    /// Splits the open segment where the caret is in its source.
    fn split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_typed(cx);
        let caret = self.source.read(cx).cursor();
        let Some(o) = &mut self.open else {
            return;
        };
        if o.side != Side::Source || o.fixing {
            self.say(t("split.where"), cx);
            let source = self.source.read(cx).focus_handle(cx);
            source.focus(window, cx);
            return;
        }
        let Some(s) = o.work.get(o.active) else {
            return;
        };
        let seen = view(&s.source, &s.source, self.settings.show());
        let at = seen.place_in(&s.source, caret);
        let row = o.active;
        let done = o.work.split(row, at.unwrap_or_default());
        if self.tell(done, cx).is_some() {
            self.rows_changed(Some(row), window, cx);
            self.say(t("done.split"), cx);
        }
    }

    /// Takes back the last change of the project: the text box had nothing more to undo.
    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Grid {
            return;
        }
        self.save_typed(cx);
        let Some(o) = &mut self.open else {
            return;
        };
        let done = o.work.undo();
        match self.tell(done, cx) {
            Some(Undone::Row(row)) => {
                let number = self.open.as_ref().map_or(0, |o| o.work.number(row));
                self.rows_changed(Some(row), window, cx);
                self.say(tw("done.undone", &[&number]), cx);
            }
            Some(Undone::Elsewhere) => {
                self.rows_changed(None, window, cx);
                self.say(t("done.undone_elsewhere"), cx);
            }
            Some(Undone::Nothing) => self.say(t("done.nothing_to_undo"), cx),
            None => {}
        }
    }

    fn ask_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = cx.new(|cx| InputState::new(window, cx).placeholder(t("go_to.number")));
        state.update(cx, |s, cx| s.focus(window, cx));
        let subscription = cx.subscribe_in(&state, window, |this, state, e, window, cx| {
            let row = state.read(cx).value().trim().parse::<usize>().ok();
            match e {
                InputEvent::PressEnter { .. } => {
                    let n = this.open.as_ref().map_or(0, |o| o.work.total());
                    this.go_to = None;
                    let row = row.filter(|row| (1..=n).contains(row));
                    let row = row.and_then(|r| {
                        let o = this.open.as_mut()?;
                        let id = o.work.numbered(r)?;
                        o.work.reveal(id)
                    });
                    match row {
                        Some(row) => {
                            this.view_changed();
                            this.jump(row, window, cx);
                        }
                        None => {
                            this.say_bad(tw("go_to.wrong", &[&n]), cx);
                            let row = this.open.as_ref().map_or(0, |o| o.active);
                            this.go(row, window, cx);
                        }
                    }
                }
                InputEvent::Blur => {
                    this.go_to = None;
                    cx.notify();
                }
                _ => {}
            }
        });
        // one box at a time: the subscription of the one before goes with this one
        self.subscriptions.truncate(5);
        self.subscriptions.push(subscription);
        self.go_to = Some(state);
        cx.notify();
    }

    // ------------------------------------------------------------------ choices

    pub fn show_document(
        &mut self,
        document: usize,
        language: Language,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_typed(cx);
        let Some(o) = &mut self.open else {
            return;
        };
        let other = *o.work.language() != language;
        if other {
            self.finish_matches(cx);
        } else {
            self.look_up(cx);
        }
        let Some(o) = &mut self.open else {
            return;
        };
        let done = o.work.show(document, language);
        if self.tell(done, cx).is_some() {
            if let Some(o) = &mut self.open {
                o.matches.other_rows();
            }
            self.rows_changed(Some(0), window, cx);
            if !self.filter.is_empty() {
                self.apply_filter(window, cx);
            }
            if other {
                self.load_matches(cx);
                self.load_rules(cx);
                self.load_terms(cx);
                self.quality = None;
                if let Some(r) = &mut self.replacer {
                    r.drop_list();
                }
            } else {
                self.rate_rows(cx);
            }
        }
    }

    pub fn set_role(&mut self, role: Role, window: &mut Window, cx: &mut Context<Self>) {
        self.save_typed(cx);
        if let Some(o) = &mut self.open {
            o.work.role = role;
        }
        self.rows_changed(None, window, cx);
    }

    pub fn set_arrows(&mut self, cx: &mut Context<Self>) {
        let seen = self.settings.arrows == Arrows::Seen;
        for state in [&self.source, &self.target, &self.sample] {
            state.update(cx, |s, _| s.set_visual_arrows(seen));
        }
    }

    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_typed(cx);
        if self.page == Page::Settings {
            return self.leave_settings(window, cx);
        }
        self.back = self.page;
        self.page = Page::Settings;
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub fn leave_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choosing_key = None;
        self.page = self.back;
        if self.page == Page::Grid {
            self.rows_changed(None, window, cx);
        }
        cx.notify();
    }

    pub fn role_name(role: Role) -> String {
        t(match role {
            Role::Works(Step::Translator) => "role.translator",
            Role::Works(Step::Reviewer1) => "role.reviewer1",
            Role::Works(Step::Reviewer2) => "role.reviewer2",
            Role::Lqa => "role.lqa",
        })
    }

    pub fn note(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let look = self.look;
        let note = self.note.as_ref()?;
        let bar = if note.bad { look.error } else { look.accent };
        Some(
            div()
                .absolute()
                .bottom(px(36.))
                .right(px(20.))
                .max_w(px(560.))
                .flex()
                .items_center()
                .gap_3()
                .bg(look.raised)
                .border_1()
                .border_color(look.border)
                .border_l(px(3.))
                .rounded(px(4.))
                .px_3()
                .py_2()
                .text_size(px(12.))
                .text_color(look.text)
                .child(
                    div()
                        .absolute()
                        .left(px(-3.))
                        .top_0()
                        .bottom_0()
                        .w(px(3.))
                        .bg(bar),
                )
                .child(
                    div()
                        .id("note")
                        .role(gpui_kit::Role::Status)
                        .aria_label(note.text.clone())
                        .min_w_0()
                        .child(note.text.clone()),
                )
                .when_some(note.file.clone(), |d, file| {
                    d.child(
                        div()
                            .id("show-file")
                            .role(gpui_kit::Role::Button)
                            .aria_label(t("export.show"))
                            .flex_none()
                            .cursor_pointer()
                            .text_color(look.accent)
                            .child(t("export.show"))
                            .on_click(cx.listener(move |_, _, _, cx| cx.reveal_path(&file))),
                    )
                }),
        )
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = self.look;
        let this = cx.entity().downgrade();
        let page = match self.page {
            Page::Start => self.start_page(cx).into_any_element(),
            Page::Grid => self.grid_page(window, cx).into_any_element(),
            Page::Settings => self.settings_page(cx).into_any_element(),
            Page::Add => self.add_page(cx),
            Page::Marks => self.marks_page(cx),
            Page::Pseudo => self.pseudo_page(cx),
            Page::Review => self.review_page(cx),
            Page::Memories => self.memories_page(cx),
            Page::Fill => self.fill_page(cx),
            Page::Analysis => self.analysis_page(cx),
            Page::Terms => self.terms_page(cx),
            Page::Entries => self.entries_page(cx),
            Page::Entry => self.entry_page(cx),
            Page::Checks => self.checks_page(cx),
            Page::Limits => self.limits_page(cx),
            Page::NewView => self.new_view_page(cx),
            Page::Views => self.views_page(cx),
            Page::Home => self.home_page(cx),
            Page::Panes => self.panes_page(cx),
            Page::Keys => self.keys_page(cx),
            Page::Library => self.library_page(cx),
            Page::TmEntries => self.tm_entries_page(cx),
        };
        div()
            .id("editor")
            .key_context("Editor")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, action: &Do, window, cx| this.run(action.0, window, cx)))
            .on_action(cx.listener(|this, _: &Undo, window, cx| this.undo(window, cx)))
            .on_action(cx.listener(|this, action: &InsertMatch, window, cx| {
                this.insert_match(action.0, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                if this.picker.is_some() {
                    this.close_picker(window, cx);
                } else if this.tag_box.is_some() {
                    this.close_tag_box(window, cx);
                } else if this.finder.is_some() {
                    this.close_finder(window, cx);
                } else if this.page == Page::Entry {
                    this.leave_entry(window, cx);
                } else if this.page == Page::Grid && this.replacer.is_some() {
                    this.close_replacer(window, cx);
                } else {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &SwitchSide, window, cx| {
                this.switch_side(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchSideBack, window, cx| {
                this.switch_side(true, window, cx);
            }))
            .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| {
                this.take_files(files.paths().to_vec(), window, cx);
            }))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(look.app)
            .text_color(look.text)
            .text_size(px(12.))
            .child(page)
            .children(self.finder_box(cx))
            .children(self.picker_box(cx))
            .children(self.tag_popup(cx))
            .children(self.note(cx))
            .children(self.drag_cover(cx))
            // painted last: here the picture is complete
            .child(
                canvas(
                    |_, _, _| {},
                    move |_, _, _, cx| {
                        this.update(cx, |this, _| this.pace.drawn()).ok();
                    },
                )
                .absolute()
                .size_0(),
            )
    }
}

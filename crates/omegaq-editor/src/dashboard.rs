// SPDX-License-Identifier: GPL-3.0-or-later
//! The page with all projects: how far each is, how it stands against its deadline, how much text it got since it was
//! made, and what needs attention. The rules are those of OmegaQ's Java version (`Dashboard`, `Timeline`, `Alerts`).

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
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
use omegaq_core::project::{Growth, Overview, Progress};
use serde::{Deserialize, Serialize};

use crate::{
    commands::Command,
    editor::Editor,
    look::Look,
    matches::Stop,
    settings::Settings,
    side::time,
    texts::{language, t, tw},
    tmlist::moment,
};

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
/// A deadline that is nearer than this is told.
const SOON: i64 = DAY;
/// So much less is translated than the time that is used, and it is told.
const BEHIND: f64 = 0.25;
/// Text that came in the last days is told, if it is more than this part of what there was.
const GREW: f64 = 0.05;
const LATELY: i64 = 14 * DAY;

pub fn now_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

/// `2026-12-31` or `2026-12-31 18:00`, in the time of this computer; a day ends at its end. `None`: it is neither.
pub fn read_moment(text: &str) -> Option<i64> {
    let text = text.trim();
    let text = if text.contains(':') {
        text.replacen(' ', "T", 1)
    } else {
        format!("{text}T23:59")
    };
    let at: jiff::civil::DateTime = text.parse().ok()?;
    let at = at.to_zoned_datetime(jiff::tz::TimeZone::system()).ok()?;
    Some(at.timestamp().as_millisecond())
}

/// `12,400`.
pub fn number(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn share(part: usize, all: usize) -> f64 {
    #[expect(clippy::cast_precision_loss, reason = "numbers of words")]
    let share = |a: usize, b: usize| a as f64 / b as f64;
    if all == 0 { 0. } else { share(part, all) }
}

/// In whole percents, and never 100 before all is done.
fn percent(part: usize, all: usize) -> usize {
    (part * 100).checked_div(all).unwrap_or(0)
}

/// `+1,300` or `-40`; empty if nothing changed.
fn grown(g: &Growth) -> String {
    match g.now.cmp(&g.start) {
        std::cmp::Ordering::Equal => String::new(),
        std::cmp::Ordering::Greater => format!("+{}", number(g.now - g.start)),
        std::cmp::Ordering::Less => format!("-{}", number(g.start - g.now)),
    }
}

/// How many words there are, and how many more or fewer than at the beginning.
pub fn growth_told(g: &Growth) -> String {
    let since = moment(g.since);
    let since = since.split(' ').next().unwrap_or_default();
    if g.now == g.start {
        return tw("growth.same", &[&number(g.now), &since]);
    }
    let change = grown(g);
    let by = g.now.abs_diff(g.start) * 100 / g.start.max(1);
    tw("growth.changed", &[&number(g.now), &change, &by, &since])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Empty,
    NotStarted,
    InProgress,
    Translated,
    Confirmed,
}

impl Status {
    const ALL: [Self; 5] = [
        Self::Empty,
        Self::NotStarted,
        Self::InProgress,
        Self::Translated,
        Self::Confirmed,
    ];

    fn of(p: &Progress) -> Self {
        if p.words == 0 {
            Self::Empty
        } else if p.confirmed[0] >= p.words {
            Self::Confirmed
        } else if p.translated >= p.words {
            Self::Translated
        } else if p.translated == 0 {
            Self::NotStarted
        } else {
            Self::InProgress
        }
    }

    fn name(self) -> String {
        t(match self {
            Self::Empty => "dashboard.empty",
            Self::NotStarted => "dashboard.not_started",
            Self::InProgress => "dashboard.in_progress",
            Self::Translated => "dashboard.translated",
            Self::Confirmed => "dashboard.confirmed",
        })
    }
}

/// How a project stands against its deadline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    Done,
    Overdue,
    AtRisk,
    OnTrack,
    NoDeadline,
}

impl Health {
    fn colour(self, look: Look) -> Rgba {
        match self {
            Self::Done => look.success,
            Self::Overdue => look.error,
            Self::AtRisk => look.warning,
            Self::OnTrack => look.accent,
            Self::NoDeadline => look.text3,
        }
    }
}

/// `5 h`, `3 days`.
fn length(ms: i64) -> String {
    match ms / HOUR {
        ..1 => tw("dashboard.minutes", &[&(ms / 60_000).max(1)]),
        h @ 1..48 => tw("dashboard.hours", &[&h]),
        h => tw("dashboard.days", &[&(h / 24)]),
    }
}

/// How a project stands, and why, in a few words.
pub fn health(o: &Overview, now: i64) -> (Health, String) {
    let sum = o.sum();
    let done = tw("dashboard.why.done", &[&percent(sum.translated, sum.words)]);
    if Status::of(&sum) == Status::Confirmed {
        return (Health::Done, t("dashboard.why.confirmed"));
    }
    let Some(end) = o.deadline else {
        return (Health::NoDeadline, done);
    };
    if now > end {
        let late = length(now - end);
        return (Health::Overdue, tw("dashboard.why.overdue", &[&late]));
    }
    if end - now <= SOON {
        let left = length(end - now);
        return (Health::AtRisk, tw("dashboard.why.soon", &[&left]));
    }
    #[expect(clippy::cast_precision_loss, reason = "a part of a time")]
    let used = if end > o.created {
        (now - o.created).max(0) as f64 / (end - o.created) as f64
    } else {
        0.
    };
    if used >= 0.5 && share(sum.translated, sum.words) < used - BEHIND {
        #[expect(clippy::cast_possible_truncation, reason = "a percent")]
        let used = (used * 100.) as i64;
        let done = percent(sum.translated, sum.words);
        return (Health::AtRisk, tw("dashboard.why.behind", &[&done, &used]));
    }
    let left = length(end - now);
    (Health::OnTrack, tw("dashboard.why.left", &[&left]))
}

/// What came lately, if it is much.
fn grew(o: &Overview, now: i64) -> Option<usize> {
    let changes = o.growth.changes.iter();
    let new = changes.filter(|c| !c.gone && now - c.at < LATELY);
    let new: usize = new.map(|c| c.words).sum();
    let before = o.growth.now.saturating_sub(new).max(1);
    (new > 0 && share(new, before) > GREW).then_some(new)
}

/// What a file looked like when it was read: when it changed, and its size, with its journal.
type Stamp = (u64, u64);

fn stamp(path: &Path) -> Option<Stamp> {
    let of = |path: &Path| {
        let m = std::fs::metadata(path).ok()?;
        let at = m.modified().ok()?;
        let at = at.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis();
        Some((u64::try_from(at).ok()?, m.len()))
    };
    let own = of(path)?;
    let mut journal = path.as_os_str().to_owned();
    journal.push("-wal");
    let journal = of(Path::new(&journal)).unwrap_or_default();
    Some((own.0.max(journal.0), own.1 + journal.1))
}

/// What was read of a project, so that it is not read again before it changes, and is there while somebody has it open.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Kept {
    stamp: Stamp,
    overview: Overview,
}

fn kept_path() -> Option<PathBuf> {
    Some(Settings::path()?.with_file_name("projects.json"))
}

fn read_kept() -> HashMap<PathBuf, Kept> {
    let read = || serde_json::from_slice(&std::fs::read(kept_path()?).ok()?).ok();
    read().unwrap_or_default()
}

fn write_kept(all: &HashMap<PathBuf, Kept>) {
    if let (Some(path), Ok(text)) = (kept_path(), serde_json::to_vec(all)) {
        // without it the projects are only read once more
        let _ = omegaq_core::files::write_whole(&path, &text);
    }
}

struct Row {
    path: PathBuf,
    overview: Option<Overview>,
    /// Why it could not be read, or not now.
    trouble: Option<String>,
    gone: bool,
}

impl Row {
    fn name(&self) -> String {
        let of = self.overview.as_ref().map(|o| o.name.clone());
        of.filter(|n| !n.is_empty()).unwrap_or_else(|| {
            let stem = self.path.file_stem().unwrap_or_default();
            stem.to_string_lossy().into_owned()
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Order {
    #[default]
    Opened,
    Name,
    Deadline,
    Left,
}

impl Order {
    const ALL: [Self; 4] = [Self::Opened, Self::Name, Self::Deadline, Self::Left];

    fn name(self) -> String {
        t(match self {
            Self::Opened => "dashboard.order.opened",
            Self::Name => "dashboard.order.name",
            Self::Deadline => "dashboard.order.deadline",
            Self::Left => "dashboard.order.left",
        })
    }
}

#[derive(Default)]
pub struct Dashboard {
    rows: Vec<Row>,
    query: Option<Entity<InputState>>,
    client: Option<String>,
    status: Option<Status>,
    order: Order,
    timeline: bool,
    chosen: Option<PathBuf>,
    /// Which reading it is, and how many projects it still has to read.
    number: u64,
    left: usize,
    stop: Stop,
    _typed: Option<Subscription>,
}

impl Editor {
    pub fn begin_dashboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(t("dashboard.search")));
        let typed = cx.subscribe(&query, |_, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                cx.notify();
            }
        });
        let old = std::mem::take(&mut self.dashboard);
        self.dashboard = Dashboard {
            query: Some(query),
            _typed: Some(typed),
            order: old.order,
            timeline: old.timeline,
            chosen: old.chosen,
            number: old.number,
            ..Dashboard::default()
        };
        self.read_projects(cx);
    }

    /// Reads the projects that were ever open here; those that have not changed since the last time are not read.
    fn read_projects(&mut self, cx: &mut Context<Self>) {
        let own = self.open.as_ref().map(|o| o.work.path().to_owned());
        let of_open = self.open.as_ref().map(|o| o.work.overview());
        let of_open = of_open.and_then(|o| self.tell(o, cx));
        let mut kept = read_kept();
        let mut to_read = Vec::new();
        let mut rows = Vec::new();
        for path in &self.settings.known {
            let now = stamp(path);
            let known = kept.get(path);
            let mut row = Row {
                path: path.clone(),
                overview: known.map(|k| k.overview.clone()),
                trouble: None,
                gone: now.is_none(),
            };
            if own.as_ref() == Some(path) {
                row.overview.clone_from(&of_open);
                if let (Some(overview), Some(stamp)) = (&of_open, now) {
                    let overview = overview.clone();
                    kept.insert(path.clone(), Kept { stamp, overview });
                }
            } else if let Some(now) = now
                && known.is_none_or(|k| k.stamp != now)
            {
                to_read.push(path.clone());
            }
            rows.push(row);
        }
        let d = &mut self.dashboard;
        d.rows = rows;
        d.number += 1;
        d.left = to_read.len();
        d.stop = Stop(Arc::new(AtomicBool::new(false)));
        let (number, stop) = (d.number, Arc::clone(&d.stop.0));
        cx.notify();
        cx.spawn(async move |this, cx| {
            for path in to_read {
                let file = path.clone();
                let read = cx.background_executor().spawn(async move {
                    let overview = Overview::read(&file)?;
                    Ok::<_, omegaq_core::Error>((overview, stamp(&file)))
                });
                let read = read.await;
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let current = this.update(cx, |this, cx| {
                    let d = &mut this.dashboard;
                    if d.number != number {
                        return false;
                    }
                    d.left = d.left.saturating_sub(1);
                    if let Some(row) = d.rows.iter_mut().find(|r| r.path == path) {
                        match read {
                            Ok((overview, stamp)) => {
                                if let Some(stamp) = stamp {
                                    let overview = overview.clone();
                                    kept.insert(path.clone(), Kept { stamp, overview });
                                }
                                row.overview = Some(overview);
                            }
                            Err(e) => row.trouble = Some(e.to_string()),
                        }
                    }
                    cx.notify();
                    true
                });
                if !matches!(current, Ok(true)) {
                    return;
                }
            }
            write_kept(&kept);
        })
        .detach();
    }

    /// The projects that the boxes at the top leave, in their order.
    fn projects_shown(&self, cx: &App) -> Vec<&Row> {
        let d = &self.dashboard;
        let query = d.query.as_ref().map(|q| q.read(cx).value().to_lowercase());
        let query = query.unwrap_or_default();
        let words: Vec<&str> = query.split_whitespace().collect();
        let mut out: Vec<&Row> = d
            .rows
            .iter()
            .filter(|r| {
                let o = r.overview.as_ref();
                let mut all = vec![r.name(), r.path.display().to_string()];
                if let Some(o) = o {
                    all.extend([&o.client, &o.domain, &o.subject, &o.source].map(Clone::clone));
                    all.extend(o.languages.iter().map(|l| language(&l.language)));
                }
                let all = all.join(" ").to_lowercase();
                words.iter().all(|w| all.contains(w))
                    && d.client
                        .as_ref()
                        .is_none_or(|c| o.is_some_and(|o| o.client == *c))
                    && d.status
                        .is_none_or(|s| o.is_some_and(|o| Status::of(&o.sum()) == s))
            })
            .collect();
        let of = |r: &Row| {
            let o = r.overview.as_ref();
            let left = o.map(|o| {
                let sum = o.sum();
                sum.words - sum.translated.min(sum.words)
            });
            (
                o.and_then(|o| o.deadline).unwrap_or(i64::MAX),
                left.unwrap_or(0),
            )
        };
        match d.order {
            Order::Opened => {}
            Order::Name => out.sort_by_key(|r| r.name().to_lowercase()),
            Order::Deadline => out.sort_by_key(|r| of(r).0),
            Order::Left => out.sort_by_key(|r| std::cmp::Reverse(of(r).1)),
        }
        out
    }

    /// Takes a project out of the list. Its file stays where it is.
    fn forget_project(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.settings.known.retain(|p| p != path);
        self.settings.recent.retain(|p| p != path);
        self.save_settings(cx);
        self.dashboard.rows.retain(|r| r.path != path);
        self.dashboard.chosen = None;
        cx.notify();
    }

    // ------------------------------------------------------------------ the page

    pub fn dashboard_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let rows = self.projects_shown(cx);
        let now = now_ms();
        let main = if rows.is_empty() {
            let key = if self.dashboard.rows.is_empty() {
                "dashboard.none"
            } else {
                "dashboard.none.fit"
            };
            div()
                .p_4()
                .text_color(look.text3)
                .child(t(key))
                .into_any_element()
        } else if self.dashboard.timeline {
            self.timeline(&rows, now, cx)
        } else {
            self.table_of_projects(&rows, now, cx)
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(look.editor)
            .child(self.dashboard_head(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(
                        div()
                            .id("projects")
                            .flex_1()
                            .min_w_0()
                            .overflow_y_scroll()
                            .child(main),
                    )
                    .child(
                        div()
                            .id("project-side")
                            .w(px(320.))
                            .flex_none()
                            .overflow_y_scroll()
                            .border_l_1()
                            .border_color(look.border)
                            .bg(look.panel)
                            .p_3()
                            .children(self.attention(now, cx))
                            .children(self.chosen_project(now, cx)),
                    ),
            )
            .into_any_element()
    }

    fn dashboard_head(&self, cx: &mut Context<Self>) -> Div {
        let look = self.look;
        let d = &self.dashboard;
        let mut clients: Vec<String> = d
            .rows
            .iter()
            .filter_map(|r| r.overview.as_ref())
            .map(|o| o.client.clone())
            .filter(|c| !c.is_empty())
            .collect();
        clients.sort_by_key(|c| c.to_lowercase());
        clients.dedup();
        let any = |key: &str| (t(key), None);
        let of_clients = clients.into_iter().map(|c| (c.clone(), Some(c)));
        let of_clients = std::iter::once(any("dashboard.any_client")).chain(of_clients);
        let of_status = Status::ALL.map(|s| (s.name(), Some(s)));
        let of_status = std::iter::once((t("dashboard.any_status"), None)).chain(of_status);
        let command = |id: &'static str, command: Command, cx: &mut Context<Self>| {
            Button::new(id)
                .small()
                .label(command.short())
                .on_click(cx.listener(move |this, _, window, cx| this.run(command, window, cx)))
        };
        div()
            .p_3()
            .border_b_1()
            .border_color(look.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("command.dashboard")),
                    )
                    .when(d.left > 0, |x| {
                        x.child(self.hint(tw("dashboard.reading", &[&d.left])))
                    })
                    .child(command("dash-new", Command::NewProject, cx))
                    .child(command("dash-open", Command::OpenProject, cx))
                    .child(command("dash-library", Command::Library, cx))
                    .child(
                        Button::new("back")
                            .small()
                            .label(t(if self.open.is_some() {
                                "page.back"
                            } else {
                                "page.back.one"
                            }))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.leave_page(window, cx)),
                            ),
                    ),
            )
            .child(
                div()
                    .pt_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(d.query.as_ref().map(|q| {
                        div()
                            .w(px(300.))
                            .child(Input::new(q).small().aria_label(t("dashboard.search")))
                    }))
                    .child(self.pick_of(
                        "dash-client",
                        of_clients.collect(),
                        &d.client,
                        |d, c| d.client = c,
                        cx,
                    ))
                    .child(self.pick_of(
                        "dash-status",
                        of_status.collect(),
                        &d.status,
                        |d, s| d.status = s,
                        cx,
                    ))
                    .child(self.pick_of(
                        "dash-order",
                        Order::ALL.map(|o| (o.name(), o)).into(),
                        &d.order,
                        |d, o| d.order = o,
                        cx,
                    ))
                    .child(div().flex_1())
                    .children([(false, "list"), (true, "chart-column")].map(|(on, icon)| {
                        let key = if on {
                            "dashboard.timeline"
                        } else {
                            "dashboard.list"
                        };
                        Button::new(key)
                            .small()
                            .icon(Icon::empty().path(format!("icons/{icon}.svg")))
                            .label(t(key))
                            .map(|b| {
                                if d.timeline == on {
                                    b.primary()
                                } else {
                                    b.ghost()
                                }
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.dashboard.timeline = on;
                                cx.notify();
                            }))
                    })),
            )
    }

    fn pick_of<T: Clone + PartialEq + 'static>(
        &self,
        id: &'static str,
        all: Vec<(String, T)>,
        now: &T,
        set: fn(&mut Dashboard, T),
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<T> {
        let this = cx.entity().downgrade();
        let now = now.clone();
        let label = all.iter().find(|(_, v)| *v == now);
        let label = label.map(|(n, _)| n.clone()).unwrap_or_default();
        Button::new(id)
            .small()
            .label(label)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu: PopupMenu, _, _| {
                for (name, value) in &all {
                    let (this, value) = (this.clone(), value.clone());
                    let item = PopupMenuItem::new(name.clone()).checked(value == now);
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        let value = value.clone();
                        this.update(cx, |this, cx| {
                            set(&mut this.dashboard, value);
                            cx.notify();
                        })
                        .ok();
                    }));
                }
                menu.scrollable(true).max_h(px(400.))
            })
    }

    /// A line that chooses a project, and opens it with two clicks.
    fn project_line(&self, i: usize, row: &Row, cx: &mut Context<Self>) -> Stateful<Div> {
        let look = self.look;
        let path = row.path.clone();
        let chosen = self.dashboard.chosen.as_ref() == Some(&row.path);
        div()
            .id(("project", i))
            .role(gpui_kit::Role::Row)
            .aria_label(row.name())
            .px_3()
            .py(px(6.))
            .border_b_1()
            .border_color(look.border)
            .cursor_pointer()
            .map(|d| {
                if chosen {
                    d.bg(look.selected)
                } else {
                    d.hover(|d| d.bg(look.raised))
                }
            })
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                if e.click_count() > 1 {
                    return this.open_project(&path.clone(), window, cx);
                }
                this.dashboard.chosen = Some(path.clone());
                cx.notify();
            }))
    }

    fn table_of_projects(&self, rows: &[&Row], now: i64, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let widths = [90., 150., 90., 100., 130., 100.];
        let cell = |i: usize| div().w(px(widths[i])).flex_none().text_right();
        let heads = [
            "dashboard.words",
            "dashboard.head.translated",
            "dashboard.head.confirmed",
            "dashboard.head.growth",
            "dashboard.head.deadline",
            "dashboard.head.worked",
        ];
        let head = div()
            .px_3()
            .py_1()
            .flex()
            .gap_2()
            .text_size(px(11.))
            .text_color(look.text2)
            .border_b_1()
            .border_color(look.border)
            .child(div().flex_1().child(t("dashboard.head.project")))
            .children(heads.iter().enumerate().map(|(i, h)| cell(i).child(t(h))));
        let lines = rows.iter().enumerate().map(|(i, row)| {
            let line = self.project_line(i, row, cx);
            let o = row.overview.as_ref();
            let languages = o.map(|o| {
                let all: Vec<&str> = o.languages.iter().map(|l| l.language.as_str()).collect();
                let client = if o.client.is_empty() {
                    String::new()
                } else {
                    format!("{} · ", o.client)
                };
                format!("{client}{} → {}", o.source, all.join(", "))
            });
            let about = match (&row.trouble, languages) {
                _ if row.gone => tw("start.gone", &[&row.path.display()]),
                (Some(trouble), None) => trouble.clone(),
                (_, Some(all)) => all,
                (None, None) => String::new(),
            };
            let (state, why) = o.map_or((Health::NoDeadline, String::new()), |o| health(o, now));
            let sum = o.map(Overview::sum).unwrap_or_default();
            let blank = o.is_none();
            let value = |s: String| if blank { String::new() } else { s };
            line.flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .size(px(8.))
                        .flex_none()
                        .rounded_full()
                        .bg(state.colour(look)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(14.))
                                .when(row.gone, |d| d.text_color(look.disabled))
                                .child(row.name()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(look.text3)
                                .child(about),
                        ),
                )
                .child(cell(0).child(value(number(o.map_or(0, |o| o.growth.now)))))
                .child(cell(1).when(!blank, |d| d.child(self.meter(&sum, 80.))))
                .child(cell(2).child(value(tw(
                    "project.percent",
                    &[&percent(sum.confirmed[0], sum.words)],
                ))))
                .child(cell(3).child(o.map(|o| grown(&o.growth)).unwrap_or_default()))
                .child(
                    cell(4)
                        .child(o.and_then(|o| o.deadline).map(moment).unwrap_or_default())
                        .when(o.is_some_and(|o| o.deadline.is_some()), |d| {
                            let bad = matches!(state, Health::Overdue | Health::AtRisk);
                            d.child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(if bad { state.colour(look) } else { look.text3 })
                                    .child(why),
                            )
                        }),
                )
                .child(
                    cell(5).text_color(look.text2).child(
                        o.filter(|o| o.worked_at > 0)
                            .map(|o| time(o.worked_at))
                            .unwrap_or_default(),
                    ),
                )
        });
        let lines: Vec<_> = lines.collect();
        div().child(head).children(lines).into_any_element()
    }

    /// How much is translated, and of it confirmed, as a bar with its number.
    fn meter(&self, p: &Progress, width: f32) -> Div {
        let look = self.look;
        #[expect(clippy::cast_possible_truncation, reason = "a width in pixels")]
        let part = |n: usize| px(share(n, p.words) as f32 * width);
        div()
            .flex()
            .items_center()
            .justify_end()
            .gap_2()
            .child(
                div()
                    .relative()
                    .w(px(width))
                    .h(px(6.))
                    .rounded_full()
                    .bg(look.raised)
                    .overflow_hidden()
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .h_full()
                            .w(part(p.translated))
                            .bg(look.text3),
                    )
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .h_full()
                            .w(part(p.confirmed[0]))
                            .bg(look.success),
                    ),
            )
            .child(
                div()
                    .w(px(38.))
                    .text_right()
                    .child(tw("project.percent", &[&percent(p.translated, p.words)])),
            )
    }

    /// A bar for each project, from when it was made to its deadline.
    fn timeline(&self, rows: &[&Row], now: i64, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let (from, to) = range(
            rows.iter()
                .filter_map(|r| r.overview.as_ref())
                .map(|o| (o.created, o.deadline)),
            now,
        );
        let at = |ms: i64| {
            #[expect(
                clippy::cast_precision_loss,
                clippy::cast_possible_truncation,
                reason = "a place on the screen"
            )]
            let at = ((ms - from) as f64 / (to - from) as f64).clamp(0., 1.) as f32;
            relative(at)
        };
        let days = days(from, to);
        let mark = |ms: i64, colour: Rgba| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(at(ms))
                .w(px(1.))
                .bg(colour)
        };
        let head = div()
            .px_3()
            .flex()
            .h(px(26.))
            .border_b_1()
            .border_color(look.border)
            .child(div().w(px(230.)).flex_none())
            .child(
                div()
                    .relative()
                    .flex_1()
                    .children(days.iter().map(|&d| {
                        let name = moment(d);
                        let name = name.get(5..10).unwrap_or_default().to_owned();
                        div()
                            .absolute()
                            .top(px(6.))
                            .left(at(d))
                            .text_size(px(11.))
                            .text_color(look.text3)
                            // today is told instead of a day beside it
                            .when((d - now).abs() * 14 < to - from, Styled::invisible)
                            .child(name)
                    }))
                    .child(
                        div()
                            .absolute()
                            .top(px(6.))
                            .left(at(now))
                            .text_size(px(11.))
                            .text_color(look.accent)
                            .child(t("dashboard.today")),
                    ),
            );
        let lines = rows.iter().enumerate().map(|(i, row)| {
            let line = self.project_line(i, row, cx);
            let bar = row.overview.as_ref().map(|o| {
                let (state, why) = health(o, now);
                let sum = o.sum();
                let end = o.deadline.unwrap_or_else(|| now.max(o.created) + DAY);
                let colour = state.colour(look);
                let (left, right) = (at(o.created), at(end));
                #[expect(clippy::cast_possible_truncation, reason = "a part of a bar")]
                let done = share(sum.translated, sum.words) as f32;
                (left, right, colour, done, why, o.deadline.is_some())
            });
            let mut stripe = div()
                .relative()
                .flex_1()
                .h(px(34.))
                .children(days.iter().map(|&d| mark(d, look.border)));
            if let Some((left, right, colour, done, why, ends)) = bar {
                let (DefiniteLength::Fraction(l), DefiniteLength::Fraction(r)) = (left, right)
                else {
                    return line;
                };
                stripe = stripe
                    .child(
                        div()
                            .absolute()
                            .top(px(4.))
                            .h(px(12.))
                            .left(relative(l))
                            .w(relative((r - l).max(0.004)))
                            .rounded(px(3.))
                            .border_1()
                            .border_color(colour)
                            .when(!ends, |d| d.border_dashed())
                            .overflow_hidden()
                            .child(div().h_full().w(relative(done)).bg(colour)),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(18.))
                            .map(|d| {
                                // near the right edge the words go to the left
                                if l > 0.7 {
                                    d.right(relative(1. - r))
                                } else {
                                    d.left(relative(l))
                                }
                            })
                            .text_size(px(11.))
                            .text_color(look.text3)
                            .child(why),
                    );
            }
            line.flex()
                .items_center()
                .child(
                    div()
                        .w(px(230.))
                        .flex_none()
                        .pr_2()
                        .child(div().truncate().child(row.name()))
                        .child(
                            div()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(look.text3)
                                .child(
                                    row.overview
                                        .as_ref()
                                        .map(|o| o.client.clone())
                                        .unwrap_or_default(),
                                ),
                        ),
                )
                .child(stripe.child(mark(now, look.accent)))
        });
        let lines: Vec<_> = lines.collect();
        div().child(head).children(lines).into_any_element()
    }

    /// What needs attention, the worst first.
    fn attention(&self, now: i64, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let mut groups: [Vec<(&Row, String)>; 3] = Default::default();
        for row in &self.dashboard.rows {
            let Some(o) = row.overview.as_ref().filter(|_| !row.gone) else {
                continue;
            };
            let (state, why) = health(o, now);
            match state {
                Health::Overdue => groups[0].push((row, why)),
                Health::AtRisk => groups[1].push((row, why)),
                _ => {}
            }
            if state != Health::Done
                && let Some(new) = grew(o, now)
            {
                groups[2].push((row, tw("dashboard.why.grew", &[&number(new)])));
            }
        }
        let mut out = vec![
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(t("dashboard.attention"))
                .into_any_element(),
        ];
        if groups.iter().all(Vec::is_empty) {
            out.push(self.hint(t("dashboard.attention.none")).into_any_element());
        }
        let keys = [
            ("dashboard.group.overdue", look.error),
            ("dashboard.group.risk", look.warning),
            ("dashboard.group.grew", look.accent),
        ];
        for (g, (group, (key, colour))) in groups.into_iter().zip(keys).enumerate() {
            if group.is_empty() {
                continue;
            }
            out.push(self.hint(t(key)).pt_2().into_any_element());
            for (i, (row, why)) in group.into_iter().enumerate() {
                let path = row.path.clone();
                out.push(
                    div()
                        .id(("attention", g * 1000 + i))
                        .role(gpui_kit::Role::Button)
                        .aria_label(format!("{}: {why}", row.name()))
                        .flex()
                        .gap_2()
                        .py_1()
                        .cursor_pointer()
                        .hover(|d| d.bg(look.raised))
                        .child(
                            div()
                                .mt(px(6.))
                                .size(px(8.))
                                .flex_none()
                                .rounded_full()
                                .bg(colour),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .child(row.name())
                                .child(div().text_color(look.text2).child(why)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.dashboard.chosen = Some(path.clone());
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
        }
        out
    }

    /// The project that was clicked: each of its languages, and what changed in it.
    fn chosen_project(&self, now: i64, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let d = &self.dashboard;
        let row = d.rows.iter().find(|r| Some(&r.path) == d.chosen.as_ref());
        let Some(row) = row else {
            return Vec::new();
        };
        let mut out = vec![
            div()
                .mt_4()
                .pt_3()
                .border_t_1()
                .border_color(look.border)
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(row.name())
                .into_any_element(),
            self.hint(row.path.display().to_string()).into_any_element(),
        ];
        if let Some(trouble) = &row.trouble {
            out.push(self.hint(trouble.clone()).into_any_element());
        }
        let (open, forget) = (row.path.clone(), row.path.clone());
        out.push(
            div()
                .py_2()
                .flex()
                .gap_2()
                .when(!row.gone, |d| {
                    d.child(
                        Button::new("project-open")
                            .small()
                            .primary()
                            .label(t("dashboard.open"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_project(&open.clone(), window, cx);
                            })),
                    )
                })
                .child(
                    Button::new("project-forget")
                        .small()
                        .ghost()
                        .label(t("dashboard.forget"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.forget_project(&forget.clone(), cx);
                        })),
                )
                .into_any_element(),
        );
        let Some(o) = &row.overview else {
            return out;
        };
        let (state, why) = health(o, now);
        out.push(
            div()
                .text_color(state.colour(look))
                .child(why)
                .into_any_element(),
        );
        for p in &o.languages {
            out.push(
                div()
                    .py(px(3.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().truncate().child(language(&p.language)))
                    .child(self.meter(p, 70.))
                    .into_any_element(),
            );
        }
        out.push(
            div()
                .pt_3()
                .child(growth_told(&o.growth))
                .into_any_element(),
        );
        out.extend(self.changes_of_words(&o.growth));
        out
    }

    /// The documents that came and went, the last one first.
    pub fn changes_of_words(&self, g: &Growth) -> Vec<AnyElement> {
        let look = self.look;
        let lines = g.changes.iter().rev().take(20).map(|c| {
            let at = moment(c.at);
            let sign = if c.gone { "-" } else { "+" };
            div()
                .py(px(3.))
                .flex()
                .gap_2()
                .border_b_1()
                .border_color(look.border)
                .child(
                    div()
                        .w(px(80.))
                        .flex_none()
                        .text_color(look.text2)
                        .child(at.split(' ').next().unwrap_or_default().to_owned()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(c.document.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(if c.gone {
                            look.error_text
                        } else {
                            look.success
                        })
                        .child(format!("{sign}{}", number(c.words))),
                )
                .into_any_element()
        });
        lines.collect()
    }
}

/// From the first project to the last deadline, with today in it, and some days around.
fn range(all: impl Iterator<Item = (i64, Option<i64>)>, now: i64) -> (i64, i64) {
    let (mut from, mut to) = (now - 3 * DAY, now + 7 * DAY);
    for (start, end) in all {
        if start > 0 {
            from = from.min(start);
        }
        for at in [Some(start), end].into_iter().flatten() {
            to = to.max(at);
        }
    }
    (from - DAY, to + 2 * DAY)
}

/// The days that get a line: not more than fit beside each other.
fn days(from: i64, to: i64) -> Vec<i64> {
    let zone = jiff::tz::TimeZone::system();
    let step = [1, 2, 7, 14, 28, 91, 182, 364]
        .into_iter()
        .find(|s| (to - from) / (s * DAY) <= 14)
        .unwrap_or(364);
    let first = jiff::Timestamp::from_millisecond(from).unwrap_or_default();
    let mut day = first.to_zoned_datetime(zone.clone()).date();
    // weeks begin on Monday
    if step >= 7 {
        let past = day.weekday().to_monday_zero_offset();
        day = day.saturating_sub(jiff::Span::new().days(past));
    }
    let mut out = Vec::new();
    for _ in 0..40 {
        let Ok(at) = day.to_zoned_datetime(zone.clone()) else {
            break;
        };
        let at = at.timestamp().as_millisecond();
        if at > to {
            break;
        }
        if at >= from {
            out.push(at);
        }
        day = day.saturating_add(jiff::Span::new().days(step));
    }
    out
}

#[cfg(test)]
mod tests {
    use omegaq_core::project::{Change, Growth, Overview, Progress};

    use super::{DAY, HOUR, Health, Status, days, grew, health, number, range, read_moment};

    fn project(
        words: usize,
        translated: usize,
        confirmed: usize,
        deadline: Option<i64>,
    ) -> Overview {
        Overview {
            created: 100 * DAY,
            deadline,
            languages: vec![Progress {
                words,
                translated,
                confirmed: [confirmed, 0, 0],
                ..Progress::default()
            }],
            ..Overview::default()
        }
    }

    #[test]
    fn where_a_project_stands() {
        let of = |w, t, c| Status::of(&project(w, t, c, None).sum());
        assert_eq!(of(0, 0, 0), Status::Empty);
        assert_eq!(of(10, 0, 0), Status::NotStarted);
        assert_eq!(of(10, 5, 5), Status::InProgress);
        assert_eq!(of(10, 10, 9), Status::Translated);
        assert_eq!(of(10, 10, 10), Status::Confirmed);
    }

    #[test]
    fn against_the_deadline() {
        let now = 110 * DAY;
        let of = |translated, confirmed, deadline| {
            health(&project(100, translated, confirmed, deadline), now).0
        };
        assert_eq!(of(100, 100, Some(105 * DAY)), Health::Done);
        assert_eq!(of(100, 0, Some(105 * DAY)), Health::Overdue);
        assert_eq!(of(90, 0, Some(now + 5 * HOUR)), Health::AtRisk);
        // half of the time is used, and little is done
        assert_eq!(of(10, 0, Some(119 * DAY)), Health::AtRisk);
        assert_eq!(of(40, 0, Some(119 * DAY)), Health::OnTrack);
        // nothing is done, but there is time
        assert_eq!(of(0, 0, Some(150 * DAY)), Health::OnTrack);
        assert_eq!(of(0, 0, None), Health::NoDeadline);
    }

    #[test]
    fn text_that_came_lately() {
        let now = 110 * DAY;
        let mut o = project(100, 0, 0, None);
        let change = |days, words, gone| Change {
            at: now - days * DAY,
            words,
            gone,
            ..Change::default()
        };
        o.growth = Growth {
            start: 1000,
            now: 1100,
            changes: vec![
                change(20, 40, false),
                change(3, 60, false),
                change(1, 5, true),
            ],
            ..Growth::default()
        };
        assert_eq!(grew(&o, now), Some(60));
        o.growth.now = 5000;
        assert_eq!(grew(&o, now), None);
    }

    #[test]
    fn days_and_numbers() {
        assert_eq!(number(0), "0");
        assert_eq!(number(1_234_567), "1,234,567");
        assert!(read_moment("2026-12-31").unwrap() > read_moment("2026-12-31 18:00").unwrap());
        assert!(read_moment("31/12/2026").is_none() && read_moment("").is_none());
        let now = 110 * DAY;
        let (from, to) = range([(90 * DAY, Some(130 * DAY)), (0, None)].into_iter(), now);
        assert_eq!((from, to), (89 * DAY, 132 * DAY));
        let all = days(from, to);
        assert!((3..=15).contains(&all.len()) && all.iter().all(|d| (from..=to).contains(d)));
    }
}

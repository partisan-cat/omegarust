// SPDX-License-Identifier: GPL-3.0-or-later
//! What is not done in the copy but on the server, at once: joining, splitting and locking, LQA, and writing the translated
//! document. And who else is in which segment.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use gpui_kit::{component::tooltip::Tooltip, prelude::FluentBuilder as _, *};
use omegaq_core::{
    Error, Result,
    project::{Cut, SegmentId, Sent, State, Written, lqa},
    wire::{Deed, Doing, Doings, Near, Noted, Outcome, SEGMENTS, Since, Took, Verdict},
};
use omegaq_net::{Of, Server};

use crate::{
    editor::{Editor, Page},
    texts::{t, tw},
    work::Done,
};

/// How long something waits for the exchange that is on its way.
const WAIT: Duration = Duration::from_secs(40);
/// The most people that the bar names.
const NAMES: usize = 6;

/// An LQA error as it is sent.
pub fn noted(found: &lqa::Found) -> Noted {
    Noted {
        category: found.category.clone(),
        severity: found.severity.name().to_owned(),
        note: found.note.clone(),
        proposal: found.proposal.as_ref().map(Written::of),
    }
}

/// What becomes of an error, as it is sent.
pub fn verdict(answer: lqa::Answer<'_>) -> (Verdict, String) {
    match answer {
        lqa::Answer::Open => (Verdict::Open, String::new()),
        lqa::Answer::Accept => (Verdict::Accept, String::new()),
        lqa::Answer::Corrected => (Verdict::Corrected, String::new()),
        lqa::Answer::Reject(why) => (Verdict::Reject, why.to_owned()),
    }
}

/// "AB" for "Ana Beltrán".
fn initials(name: &str) -> String {
    let words = name.split_whitespace().filter_map(|w| w.chars().next());
    let two: String = words.take(2).collect();
    two.to_uppercase()
}

/// Whether nobody has worked on a segment since it was so.
fn is_as_it_was(now: &State, then: &State) -> bool {
    now.segment == then.segment
        && now.text == then.text
        && now.draft == then.draft
        && now.locked == then.locked
        && now.tracked == then.tracked
        && now.errors == then.errors
        && now.confirmed == then.confirmed
}

/// The segments that something is done to, and what it is.
type Deeds = Vec<(SegmentId, Deed)>;
/// What was not sent yet, with the versions that the segments have here.
type Unsent = Vec<(Sent, i64)>;

impl Editor {
    /// The open project is a copy, and joins, splits and the like are for the server.
    pub fn is_copy(&self) -> bool {
        self.link.is_some()
    }

    /// Asks the server for something about the open project, after it has got what is new here.
    pub fn with_there<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(&Server, &Of) -> Result<T> + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_typed(cx);
        let Some((server, of)) = self.there() else {
            return self.say_bad(t("away.needs_server"), cx);
        };
        let part = self.part_now();
        cx.spawn_in(window, async move |this, cx| {
            let from = Instant::now();
            let sent = loop {
                let turn = this.update(cx, |this, _| this.my_turn(&of));
                match turn {
                    Ok(Some(sent)) => break sent,
                    Ok(None) if from.elapsed() < WAIT => {
                        let timer = cx.background_executor().timer(Duration::from_millis(40));
                        timer.await;
                    }
                    _ => {
                        this.update(cx, |this, cx| {
                            // or the project was closed meanwhile
                            if this.is_copy() {
                                this.say_bad(t("away.needs_server"), cx);
                            }
                        })
                        .ok();
                        return;
                    }
                }
            };
            let done = cx.background_executor().spawn(async move {
                let (sent, since) = sent?;
                let all: Vec<Sent> = sent.iter().map(|(s, _)| s.clone()).collect();
                let took = if all.is_empty() {
                    Vec::new()
                } else {
                    server.exchange(&of, part, &all, since)?.0
                };
                Ok((sent, took, work(&server, &of)))
            });
            let done: Result<(Unsent, Vec<Took>, Result<T>)> = done.await;
            this.update_in(cx, |this, window, cx| {
                if let Some(link) = &mut this.link {
                    link.busy = false;
                    link.next = Instant::now();
                }
                // what was typed while it was on its way
                this.save_typed(cx);
                let (sent, took, done) = match done {
                    Ok(done) => done,
                    Err(e) => return this.not_there(&e, cx),
                };
                if let Some(o) = &mut this.open {
                    let answers = o.work.take_answers(&sent, took);
                    if let Some((kept, _)) = this.tell(answers, cx) {
                        this.say_beside(kept.beside, cx);
                    }
                }
                match done {
                    Ok(done) => then(this, done, window, cx),
                    Err(e) => this.not_there(&e, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn not_there(&mut self, why: &Error, cx: &mut Context<Self>) {
        // pre-translation, and what is asked about new versions
        self.busy = None;
        if let Some(u) = &mut self.updating {
            u.waits = false;
        }
        let away = why.key == "server.away";
        let text = if away {
            t("away.needs_server")
        } else {
            why.to_string()
        };
        self.say_bad(text, cx);
        cx.notify();
    }

    /// Nothing else is on its way to the server: what is to be sent first.
    fn my_turn(&mut self, of: &Of) -> Option<Result<(Unsent, Since)>> {
        let o = self.open.as_ref()?;
        let link = self.link.as_mut().filter(|l| l.of == *of && !l.busy)?;
        link.busy = true;
        let since = link.since.at(o.work.get(o.active).map(|s| s.id), false);
        let sent = o.work.unsent(None, usize::MAX).map(|mut all| {
            all.retain(|(s, here)| !link.refused.contains(&(s.segment, *here)));
            (all, since)
        });
        Some(sent)
    }

    /// Does something on the server and takes what came of it.
    fn do_deeds(
        &mut self,
        deeds: impl FnOnce(&Server, &Of) -> Result<Deeds> + Send + 'static,
        then: impl FnOnce(&mut Self, &Outcome, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let part = self.part_now();
        let work = move |server: &Server, of: &Of| {
            let mut out: Vec<Outcome> = Vec::new();
            for some in deeds(server, of)?.chunks(SEGMENTS) {
                let one = |(segment, deed): &(SegmentId, Deed)| Doing {
                    segment: *segment,
                    deed: deed.clone(),
                };
                let all = some.iter().map(one).collect();
                out.push(server.deeds(of, &Doings { part, all })?);
            }
            Ok(out)
        };
        let then = move |this: &mut Self,
                         all: Vec<Outcome>,
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            let mut whole = Outcome::default();
            for one in all {
                let Some(o) = &mut this.open else {
                    return;
                };
                let known: HashSet<SegmentId> = o.work.of_document().iter().map(|s| s.id).collect();
                // if other segments are missing too, the next exchange sees it
                let done = o.work.take_outcome(&one);
                if this.tell(done, cx).is_none() {
                    return;
                }
                let new = one.cuts.iter().flat_map(|c| &c.segments);
                let new = new.map(|(id, ..)| *id).find(|id| !known.contains(id));
                this.show_again(new, window, cx);
                whole.cuts.extend(one.cuts);
                whole.states.extend(one.states);
            }
            then(this, &whole, window, cx);
        };
        self.with_there(work, then, window, cx);
    }

    /// Does things that need no look at the server first.
    pub fn do_there(
        &mut self,
        deeds: Deeds,
        then: impl FnOnce(&mut Self, &Outcome, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.do_deeds(move |_, _| Ok(deeds), then, window, cx);
    }

    /// Draws the grid again, and goes to a segment, or stays where one is with the caret where it was.
    fn show_again(&mut self, to: Option<SegmentId>, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.page;
        let (source, target) = (self.source.read(cx).cursor(), self.target.read(cx).cursor());
        let Some(o) = &mut self.open else {
            return;
        };
        let row = to.and_then(|id| o.work.row_of(id));
        let side = o.side;
        let at = match side {
            crate::editor::Side::Source => source,
            crate::editor::Side::Target => target,
        };
        let active = row.unwrap_or(o.active);
        self.rows_changed(Some(active), window, cx);
        if row.is_none() {
            self.open_row(active, side, Some((at, false)), window, cx);
        }
        self.connect_queries(cx);
        self.connect_screenshots(cx);
        self.page = page;
    }

    // ------------------------------------------------------------------ joining and splitting

    /// Joins the open segment with the next one, on the server.
    pub fn join_there(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.open.as_ref().map(|o| o.work.to_join(o.active));
        let Some(id) = id.and_then(|id| self.tell(id, cx)).flatten() else {
            return;
        };
        let then = |this: &mut Self, done: &Outcome, _: &mut Window, cx: &mut Context<Self>| {
            this.keep_cut(done);
            this.say(t("done.joined"), cx);
        };
        self.do_there(vec![(id, Deed::Join)], then, window, cx);
    }

    pub fn split_there(
        &mut self,
        id: SegmentId,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let then = |this: &mut Self, done: &Outcome, _: &mut Window, cx: &mut Context<Self>| {
            this.keep_cut(done);
            this.say(t("done.split"), cx);
        };
        self.do_there(vec![(id, Deed::Split { at })], then, window, cx);
    }

    /// Remembers what came of joining or splitting, so that it can be taken back.
    fn keep_cut(&mut self, done: &Outcome) {
        let (Some(o), Some(link)) = (&self.open, &mut self.link) else {
            return;
        };
        let steps = o.work.undo_steps();
        link.cuts.push((steps, done.states.clone()));
    }

    /// Takes the last joining or splitting back, if it was the last thing that was done in the copy. Says whether it was.
    pub fn undo_cut_there(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let steps = self.open.as_ref().map_or(0, |o| o.work.undo_steps());
        let Some(link) = &mut self.link else {
            return false;
        };
        if link.cuts.last().is_none_or(|(then, _)| *then < steps) {
            return false;
        }
        let Some((_, states)) = link.cuts.pop() else {
            return false;
        };
        let deeds = move |server: &Server, of: &Of| {
            let ids: Vec<SegmentId> = states.iter().map(|s| s.segment).collect();
            // what one has done and taken back since then has left a newer version, but nothing else
            let now = server.states(of, &ids)?;
            let same = |then: &State| now.iter().any(|now| is_as_it_was(now, then));
            if !states.iter().all(same) {
                return Err(Error::new("cut.too_late", &[]));
            }
            let first = ids.first().copied().unwrap_or_default();
            let version = |id: &SegmentId| {
                let state = now.iter().find(|s| s.segment == *id);
                (*id, state.map_or(0, |s| s.version))
            };
            let now = ids.iter().map(version).collect();
            Ok(vec![(first, Deed::Uncut { now })])
        };
        let then = |this: &mut Self, _: &Outcome, _: &mut Window, cx: &mut Context<Self>| {
            let number = this.open.as_ref().map_or(0, |o| o.work.number(o.active));
            this.say(tw("done.undone", &[&number]), cx);
        };
        self.do_deeds(deeds, then, window, cx);
        true
    }

    /// Somebody else has joined or split segments that are also here.
    pub fn fetch_cuts(
        &mut self,
        ground: i64,
        shape: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((server, of)) = self.there() else {
            return;
        };
        // not while somebody types
        if self.is_typing() {
            return;
        }
        if let Some(link) = &mut self.link {
            link.busy = true;
        }
        let done = cx
            .background_executor()
            .spawn(async move { server.cuts(&of) });
        cx.spawn_in(window, async move |this, cx| {
            let done: Result<Vec<Cut>> = done.await;
            this.update_in(cx, |this, window, cx| {
                let typing = this.is_typing();
                if let Some(link) = &mut this.link {
                    link.busy = false;
                }
                // the next time it is asked for again
                let Ok(cuts) = done else {
                    return;
                };
                let Some(o) = this.open.as_mut().filter(|_| !typing) else {
                    return;
                };
                let was = o.work.get(o.active).map(|s| (s.id, s.unit));
                let done = o.work.take_cuts(&cuts);
                let fits = done.and_then(|()| o.work.has_shape(ground, shape));
                // where the person was, or the paragraph if that is not there any more
                let row = was.and_then(|(id, unit)| {
                    let of_unit = || o.work.rows().position(|s| s.unit == unit);
                    o.work.row_of(id).or_else(of_unit)
                });
                if let Some(row) = row {
                    o.active = row;
                }
                if this.page == Page::Grid {
                    this.show_again(None, window, cx);
                }
                match this.tell(fits, cx) {
                    Some(true) => {
                        if let Some(link) = &mut this.link {
                            // what was written for the segments that are gone goes there now
                            link.next = Instant::now();
                        }
                    }
                    Some(false) => this.renew_copy(window, cx),
                    None => {}
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn is_typing(&self) -> bool {
        let quiet = Duration::from_secs(2);
        let o = self.open.as_ref();
        o.is_some_and(|o| o.typed.is_some() || o.typed_at.elapsed() < quiet)
    }

    // ------------------------------------------------------------------ locking

    /// Locks the chosen rows on the server; unlocks them if all are locked.
    pub fn lock_there(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows();
        let Some(o) = &self.open else {
            return;
        };
        let all = || rows.iter().filter_map(|r| o.work.get(*r));
        let on = all().any(|s| !s.locked);
        let ids: Vec<SegmentId> = all().filter(|s| s.locked != on).map(|s| s.id).collect();
        let done = Done {
            changed: ids.len(),
            already: rows.len() - ids.len(),
            left: 0,
        };
        let deeds = ids.into_iter().map(|id| (id, Deed::Lock { on })).collect();
        let then = move |this: &mut Self, _: &Outcome, _: &mut Window, cx: &mut Context<Self>| {
            let text = match (rows.len(), on) {
                (1, true) => t("done.locked"),
                (1, false) => t("done.unlocked"),
                _ => format!("{}: {}", t("done.lock"), Self::count(done)),
            };
            this.say(text, cx);
        };
        self.do_there(deeds, then, window, cx);
    }

    // ------------------------------------------------------------------ the translated document

    /// Writes the open document with what the server has: into the file from the last time, or one that is asked for.
    pub fn export_there(&mut self, ask: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(o), Some(link)) = (&self.open, &self.link) else {
            return;
        };
        let Some(document) = o.work.document() else {
            return;
        };
        let last = link.exports.get(&document.id).cloned();
        if let Some(to) = last.clone().filter(|_| !ask) {
            return self.fetch_export(to, false, window, cx);
        }
        let name = Path::new(&document.name).file_name();
        let name = name.unwrap_or_default().to_string_lossy().into_owned();
        self.ask_where(last, &name, false, window, cx);
    }

    /// The same with all languages.
    pub fn export_all_there(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(o), Some(link)) = (&self.open, &self.link) else {
            return;
        };
        if !link.manager {
            return self.say_bad(t("away.export_all"), cx);
        }
        let Some(document) = o.work.document() else {
            return;
        };
        let name = Path::new(&document.name).file_name();
        let name = name.unwrap_or_default().to_string_lossy().into_owned();
        self.ask_where(None, &name, true, window, cx);
    }

    fn ask_where(
        &mut self,
        last: Option<PathBuf>,
        name: &str,
        all: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let exports = self.link.as_ref().map(|l| &l.exports);
        let any = exports.and_then(|e| e.values().next().cloned());
        let folder = last.or(any).and_then(|f| f.parent().map(Path::to_owned));
        let folder = folder.or_else(dirs::document_dir);
        let folder = folder.unwrap_or_default();
        self.ask_new_file(
            &folder,
            name,
            move |this, to, window, cx| this.fetch_export(to, all, window, cx),
            window,
            cx,
        );
    }

    fn fetch_export(
        &mut self,
        to: PathBuf,
        all: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_typed(cx);
        // the checks are about the language that is open
        let gate = if all { None } else { self.quality_gate(cx) };
        if let Some(([errors, _], true)) = gate {
            return self.say_bad(tw("qa.stopped", &[&errors]), cx);
        }
        let Some(document) = self.open.as_ref().and_then(|o| o.work.document()) else {
            return;
        };
        let (document, only_confirmed) = (document.id, self.settings.only_confirmed);
        let file = to.clone();
        let work = move |server: &Server, of: &Of| {
            let language = (!all).then_some(&of.language);
            server.export(of.project, document, language, only_confirmed, &file)
        };
        let then = move |this: &mut Self, (), _: &mut Window, cx: &mut Context<Self>| {
            if all {
                return this.say_with_file(tw("export.done", &[&to.display()]), &to, cx);
            }
            this.exported(&to, gate.map(|(n, _)| n), cx);
            if let Some(link) = &mut this.link {
                link.exports.insert(document, to);
            }
        };
        self.say(t("away.exporting"), cx);
        self.with_there(work, then, window, cx);
    }

    // ------------------------------------------------------------------ who is where

    /// Those who are in a segment.
    pub fn near(&self, id: SegmentId) -> impl Iterator<Item = &Near> {
        let all = self.link.as_ref().map_or(&[][..], |l| &l.near);
        all.iter().filter(move |n| n.segment == id)
    }

    /// Small, with the first letters; filled while the person types.
    fn face(&self, key: ElementId, near: &Near, tip: String) -> Stateful<Div> {
        let look = self.look;
        div()
            .id(key)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .h(px(15.))
            .min_w(px(17.))
            .px(px(2.))
            .rounded(px(3.))
            .border_1()
            .border_color(look.accent)
            .text_size(px(10.))
            .line_height(px(12.))
            .map(|d| {
                if near.typing {
                    d.bg(look.accent).text_color(look.on_accent)
                } else {
                    d.text_color(look.accent)
                }
            })
            .child(initials(&near.name))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
    }

    /// What is said about somebody in a segment.
    pub fn near_words(near: &Near) -> String {
        let key = if near.typing {
            "near.typing"
        } else {
            "near.here"
        };
        tw(key, &[&near.name])
    }

    /// Beside the number of a segment: who else is in it.
    pub fn near_mark(&self, id: SegmentId) -> Option<AnyElement> {
        let all: Vec<&Near> = self.near(id).collect();
        let first = all.iter().find(|n| n.typing).or(all.first())?;
        let tip: Vec<String> = all.iter().map(|n| Self::near_words(n)).collect();
        let face = self.face("near".into(), first, tip.join("\n"));
        Some(face.into_any_element())
    }

    /// In the bar: everybody else who is in the document or in another one of the copy. A press goes there.
    pub fn near_names(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let o = self.open.as_ref()?;
        let all = &self.link.as_ref()?.near;
        if all.is_empty() {
            return None;
        }
        let one = |(i, near): (usize, &Near)| {
            let place = o
                .work
                .of_document()
                .iter()
                .position(|s| s.id == near.segment);
            let tip = match place {
                Some(_) => {
                    let row = o.work.row_of(near.segment);
                    let number =
                        row.map_or_else(|| "–".to_owned(), |r| o.work.number(r).to_string());
                    tw("near.at", &[&near.name, &number])
                }
                None => tw("near.elsewhere", &[&near.name]),
            };
            let id = near.segment;
            self.face(("near-name", i).into(), near, tip.clone())
                .role(gpui_kit::Role::Button)
                .aria_label(tip)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    let document = this.open.as_ref().and_then(|o| o.work.document_of(id));
                    if let Some(document) = document {
                        this.go_to_segment(document, id, window, cx);
                    }
                }))
        };
        let faces: Vec<_> = all.iter().take(NAMES).enumerate().map(one).collect();
        let more = all.len().saturating_sub(NAMES);
        let row = div().flex().items_center().gap_1().px_1().children(faces);
        let row = row.when(more > 0, |d| {
            d.child(div().text_color(self.look.text2).child(format!("+{more}")))
        });
        Some(row.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{State, initials, is_as_it_was};

    #[test]
    fn letters_of_names() {
        assert_eq!(initials("Ana Beltrán"), "AB");
        assert_eq!(initials("élodie"), "É");
        assert_eq!(initials("Juan Carlos Pérez"), "JC");
        assert_eq!(initials("  "), "");
    }

    #[test]
    fn only_work_makes_it_too_late() {
        let then = State::default();
        let mut now = State {
            version: 7,
            changed_at: 9,
            ..State::default()
        };
        assert!(is_as_it_was(&now, &then));
        now.locked = true;
        assert!(!is_as_it_was(&now, &then));
    }
}

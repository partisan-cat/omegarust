// SPDX-License-Identifier: GPL-3.0-or-later
//! What the copies of a project of a server have in common beside the texts: its settings, which queries and screenshots
//! are about which segments, and the pictures in its documents.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use gpui_kit::*;
use omegaq_core::{
    Result,
    formats::Format,
    library::Library,
    project::{Project, SegmentId, Setting},
    screenshots::{Inside, Picture, moved},
    wire::{Pictured, Settings},
};
use omegaq_net::{Of, Server};

use crate::{
    editor::{Editor, Page},
    texts::t,
};

/// The pictures that a server has found in the documents.
#[derive(Default)]
pub struct Theirs {
    pub all: HashMap<SegmentId, Vec<Picture>>,
    /// How each is asked for: a segment, and its place among the pictures of that.
    at: HashMap<Picture, (SegmentId, usize)>,
}

impl Theirs {
    fn of(all: Pictured) -> Self {
        let mut at = HashMap::new();
        for (segment, pictures) in &all {
            for (i, picture) in pictures.iter().enumerate() {
                if matches!(picture, Picture::Part(Inside::Document(_), _)) {
                    at.entry(picture.clone()).or_insert((*segment, i));
                }
            }
        }
        Self {
            all: all.into_iter().collect(),
            at,
        }
    }

    pub fn place(&self, picture: &Picture) -> Option<(SegmentId, usize)> {
        self.at.get(picture).copied()
    }
}

/// What a project says about its query sheet and its screenshots, as it has to say it on a server: with whole places, and
/// with what this person's library says for all projects.
pub fn places(project: &Project, path: &Path, library: &Library) -> Result<Settings> {
    let mut out = Settings::new();
    let whole = |said: &str| {
        let beside = path.parent().unwrap_or(Path::new(""));
        // nothing stays nothing
        let place = (!said.is_empty()).then(|| beside.join(said));
        place.map_or_else(String::new, |p| p.to_string_lossy().into_owned())
    };
    if let Some(mut sheet) = project.query_sheet()? {
        if sheet.cloud.is_none() {
            sheet.file = whole(&sheet.file);
        }
        sheet.own = sheet.own.or_else(|| library.query_format());
        let written = serde_json::to_string(&sheet).unwrap_or_default();
        out.push(("queries".to_owned(), written));
    }
    if let Some(mut all) = project.screenshots()? {
        (all.folder, all.list) = (whole(&all.folder), whole(&all.list));
        all.own = all.own.or_else(|| library.screenshot_rules());
        let written = serde_json::to_string(&all).unwrap_or_default();
        out.push(("screenshots".to_owned(), written));
    }
    Ok(out)
}

impl Editor {
    /// Whether the person may change the settings of the open project; says it if not.
    pub fn may_set(&mut self, cx: &mut Context<Self>) -> bool {
        let may = self.manages();
        if !may {
            self.say_bad(t("away.settings.for_managers"), cx);
        }
        may
    }

    /// The open project is the person's own, or they manage it on its server.
    pub fn manages(&self) -> bool {
        self.link.as_ref().is_none_or(|l| l.manager)
    }

    // ------------------------------------------------------------------ settings

    /// The server has answered to settings that were changed here.
    pub fn settings_answered(
        &mut self,
        sent: &[Setting],
        done: Result<Vec<omegaq_core::Error>>,
        cx: &mut Context<Self>,
    ) {
        let (Ok(refused), Some(o)) = (done, &mut self.open) else {
            return;
        };
        if !sent.is_empty() {
            let kept = o.work.settings_sent(sent);
            self.tell(kept, cx);
        }
        for why in refused {
            self.say_bad(why.to_string(), cx);
        }
    }

    /// Somebody else has changed the settings.
    pub fn fetch_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // not while somebody types: what the texts look like can change
        let Some((server, of)) = self.there().filter(|_| !self.is_typing()) else {
            return;
        };
        if let Some(link) = &mut self.link {
            link.busy = true;
        }
        let done = cx
            .background_executor()
            .spawn(async move { server.settings(&of) });
        cx.spawn_in(window, async move |this, cx| {
            let done = done.await;
            this.update_in(cx, |this, window, cx| {
                let typing = this.is_typing();
                if let Some(link) = &mut this.link {
                    link.busy = false;
                }
                // the next time it is asked for again
                let (Ok(all), false, Some(o)) = (done, typing, &mut this.open) else {
                    return;
                };
                let taken = o.work.take_settings(&all);
                if let Some(changed) = this.tell(taken, cx) {
                    this.settings_changed(&changed, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Shows what comes of settings that somebody else has changed.
    fn settings_changed(
        &mut self,
        changed: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is = |key: &str| changed.iter().any(|c| c == key);
        if changed.is_empty() {
            return;
        }
        if is("qa") || is("limits") || changed.iter().any(|c| c.starts_with("qa.")) {
            self.load_rules(cx);
            self.renew_spelling(cx);
            if self.quality.is_some() {
                self.run_quality(cx);
            }
        }
        if is("platforms") {
            self.load_terms(cx);
        }
        if is("queries") {
            let sheet = self.open.as_ref().and_then(|o| o.queries.sheet.clone());
            let Some(o) = &mut self.open else {
                return;
            };
            let now = o.work.queries().ok().and_then(|q| q.sheet);
            let place = |s: &Option<omegaq_core::queries::QuerySheet>| {
                s.as_ref().map(|s| (s.file.clone(), s.cloud.clone()))
            };
            if place(&sheet) != place(&now) {
                // other queries: nothing in the sheet is news
                let kept = o.work.set_seen_queries(None);
                self.tell(kept, cx);
            }
            self.load_queries(cx);
        }
        if is("screenshots") {
            self.load_screenshots(cx);
        }
        match self.page {
            Page::Home => self.begin_home(window, cx),
            Page::Grid => self.rows_changed(None, window, cx),
            _ => {}
        }
        cx.notify();
    }

    // ------------------------------------------------------------------ what is said about segments

    /// Shows what others have said about segments: what QA should not tell again, and which queries and screenshots are
    /// about them.
    pub fn asides_changed(&mut self, cx: &mut Context<Self>) {
        let Some(o) = &self.open else {
            return;
        };
        let read = (o.work.ignored(), o.work.linked_queries(), o.work.by_hand());
        let (Ok(ignored), Ok(linked), Ok(by_hand)) = read else {
            return;
        };
        if o.rules.ignored != ignored {
            self.after_ignoring(Ok(()), cx);
        }
        self.take_linked(linked, cx);
        self.take_by_hand(by_hand, cx);
    }

    // ------------------------------------------------------------------ pictures in documents

    /// Asks the server which pictures its Excel documents have for the segments that are here.
    pub fn fetch_pictured(&mut self, number: u64, cx: &mut Context<Self>) {
        let excel = |d: &omegaq_core::project::Document| d.format == Format::Excel;
        let some = |o: &crate::editor::Open| o.work.documents().iter().any(excel);
        let some = self.open.as_ref().is_some_and(some);
        let Some((server, of)) = self.there().filter(|_| some) else {
            // whoever is not signed in yet asks again: see the exchange with the server
            if some && let Some(o) = &mut self.open {
                o.screens.ask_again();
            }
            return;
        };
        let done = cx
            .background_executor()
            .spawn(async move { server.pictured(&of) });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            this.update(cx, |this, cx| {
                let here = this.open.as_mut().map(|o| &mut o.screens);
                let Some(screens) = here.filter(|s| s.number() == number) else {
                    return;
                };
                match done {
                    Ok(all) => {
                        screens.theirs = Theirs::of(all);
                        this.connect_screenshots(cx);
                        this.screenshots_seen(cx);
                    }
                    // without the server for a while
                    Err(e) if e.key == "server.away" => screens.ask_again(),
                    Err(_) => {}
                }
            })
            .ok();
        })
        .detach();
    }

    /// What it takes to fetch a picture of a document from the server.
    pub fn picture_there(&self, picture: &Picture) -> Option<(Server, Of, SegmentId, usize)> {
        let (segment, at) = self.open.as_ref()?.screens.theirs.place(picture)?;
        let (server, of) = self.there()?;
        Some((server, of, segment, at))
    }

    // ------------------------------------------------------------------ files that are somewhere else here

    /// Remembers where something that a project names is on this computer, for the other projects too.
    pub fn is_here(&mut self, said: &Path, here: &Path, cx: &mut Context<Self>) {
        let new = moved(&said.to_string_lossy(), &here.to_string_lossy());
        self.settings.moved.retain(|(from, _)| *from != new.0);
        self.settings.moved.insert(0, new);
        self.save_settings(cx);
        self.load_screenshots(cx);
        self.load_queries(cx);
    }

    /// Asks where the query sheet is on this computer.
    pub fn find_query_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let then =
            |this: &mut Self, files: Vec<PathBuf>, _: &mut Window, cx: &mut Context<Self>| {
                let Some(o) = &this.open else {
                    return;
                };
                let beside = o.work.path().parent().unwrap_or(Path::new(""));
                let said = o.queries.sheet.as_ref().map(|s| beside.join(&s.file));
                if let (Some(said), Some(file)) = (said, files.first()) {
                    this.is_here(&said, file, cx);
                }
            };
        self.ask_files(t("queries.lost.choose"), false, then, window, cx);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::{Library, Path, Picture, Project, SegmentId, Theirs, places};
    use omegaq_core::{
        queries::{Format, QuerySheet},
        screenshots::{Inside, Screenshots},
    };

    #[test]
    fn a_project_goes_to_a_server_with_whole_places() {
        let folder = std::env::temp_dir().join(format!("omegaq-places-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("zed.omegaq");
        let (from, to) = ("en".parse().unwrap(), "es".parse().unwrap());
        let mut p = Project::create(&path, "Zed", &from, &[to], "Ana").unwrap();
        let library = Library::new(folder.join("library"));
        assert!(places(&p, &path, &library).unwrap().is_empty());
        let format = Format {
            new: "Open".into(),
            ..Format::default()
        };
        library.set_query_format(&format).unwrap();
        p.set_query_sheet(Some(&QuerySheet {
            file: "queries.xlsx".into(),
            ..QuerySheet::default()
        }))
        .unwrap();
        p.set_screenshots(Some(&Screenshots {
            folder: "shots".into(),
            ..Screenshots::default()
        }))
        .unwrap();
        for (key, value) in places(&p, &path, &library).unwrap() {
            p.change_setting(&key, &value).unwrap();
        }
        let sheet = p.query_sheet().unwrap().unwrap();
        assert_eq!(Path::new(&sheet.file), folder.join("queries.xlsx"));
        assert_eq!(sheet.own, Some(format));
        let shots = p.screenshots().unwrap().unwrap();
        assert_eq!(Path::new(&shots.folder), folder.join("shots"));
        assert_eq!(shots.list, "");
        drop(p);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_picture_of_a_document_is_asked_for_by_a_segment() {
        let part = |n: &str| Picture::Part(Inside::Document(3), n.into());
        let name = Picture::Name("x.png".into());
        let all: Vec<(SegmentId, Vec<Picture>)> = vec![
            (7, vec![name.clone(), part("a")]),
            (8, vec![part("a"), part("b")]),
        ];
        let theirs = Theirs::of(all);
        assert_eq!(theirs.place(&part("a")), Some((7, 1)));
        assert_eq!(theirs.place(&part("b")), Some((8, 1)));
        assert_eq!(theirs.place(&name), None);
    }
}

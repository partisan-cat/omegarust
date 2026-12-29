// SPDX-License-Identifier: GPL-3.0-or-later
//! The screenshots of the segments: where they are found, what is shown of them, and new ones. Their large window is
//! [`crate::shotwindow`], and the one where they are set up [`crate::shotsetup`].

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use gpui_kit::{
    component::{
        Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        tooltip::Tooltip,
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Error, Result,
    files::{person_folder, write_whole},
    formats::{pictures, read_file},
    project::{SegmentId, screenshots::Book},
    queries::Place,
    screenshots::{
        ByHand, Folder, From, Inside, KnownTexts, Listed, Picture, Rules, Screenshots, Shot, Shots,
        Source, connect, ending_of, here, in_document, is_inside, name_for, size_of,
    },
};
use omegaq_net::{Of, Server, Web};

use crate::{
    commands::Command,
    editor::Editor,
    layout::Pane,
    querywindow::For,
    sharing::Theirs,
    texts::{t, tw},
};

/// How often the folder and the list are looked at again.
const AGAIN: Duration = Duration::from_secs(300);
/// So many pictures stay in the memory.
const KEPT: usize = 24;
/// The copies of pictures of the web take no more room than this on the disk.
const ON_DISK: u64 = 500 << 20;
/// Then a copy is fetched again.
const OLD: Duration = Duration::from_secs(7 * 24 * 3600);

/// A picture, as far as it has come.
#[derive(Clone)]
pub enum Loaded {
    Coming,
    Here(Arc<Image>),
    /// Why it cannot be shown.
    Not(String),
}

#[derive(Default)]
pub struct Screens {
    pub said: Option<Screenshots>,
    /// The project's own, or those of all projects.
    pub rules: Rules,
    /// The folder on this computer, whether it is there or not.
    pub place: Option<PathBuf>,
    list: Option<PathBuf>,
    folder: Arc<Folder>,
    listed: Vec<(From, Vec<Listed>)>,
    by_hand: HashMap<SegmentId, ByHand>,
    /// What the server has found in its documents.
    pub theirs: Theirs,
    shots: Shots,
    pictured: HashSet<SegmentId>,
    /// The Excel documents have been looked through.
    documents_read: bool,
    /// What cannot be read.
    wrong: Vec<String>,
    /// The folder is not on this computer.
    lost: bool,
    running: bool,
    looked_at: Option<Instant>,
    /// Another one for each project that is opened.
    number: u64,
    loaded: HashMap<Picture, Loaded>,
    /// The ones used last are at the end.
    order: VecDeque<Picture>,
    /// The one of the large window, if it is not the first one of the segment.
    pub looking_at: Option<Picture>,
}

impl Screens {
    /// The segments with a screenshot, for the filter.
    pub fn pictured(&self) -> &HashSet<SegmentId> {
        &self.pictured
    }

    pub fn has_some(&self) -> bool {
        !self.pictured.is_empty()
    }

    /// Another one for each project that is opened.
    pub fn number(&self) -> u64 {
        self.number
    }

    /// The server could not be asked what is in the documents.
    pub fn ask_again(&mut self) {
        self.documents_read = false;
    }

    pub fn wants_documents(&self) -> bool {
        self.rules.documents && !self.documents_read && !self.running
    }

    pub fn folder(&self) -> &Folder {
        &self.folder
    }

    pub fn of(&self, segment: SegmentId) -> &[Shot] {
        self.shots.get(&segment).map_or(&[], Vec::as_slice)
    }

    /// What was shown of a file that has changed.
    pub fn forget_those(&mut self, which: impl Fn(&Picture) -> bool) {
        self.loaded.retain(|p, _| !which(p));
        self.order.retain(|p| !which(p));
    }

    pub fn loaded(&self, picture: &Picture) -> Option<&Loaded> {
        self.loaded.get(picture)
    }
}

/// What a picture is called on the screen.
pub fn name_of(picture: &Picture) -> String {
    let last = |s: &str| s.rsplit('/').next().unwrap_or_default().to_owned();
    match picture {
        Picture::File(file) => last(file),
        Picture::Name(name) => name.clone(),
        Picture::Part(Inside::Queries, _) => t("shots.in.queries"),
        Picture::Part(Inside::List, _) => t("shots.in.list"),
        Picture::Part(Inside::Document(_), _) => t("shots.in.document"),
        Picture::Link(link) => {
            let address = link.split(['?', '#']).next().unwrap_or_default();
            let host = address.split('/').nth(2).unwrap_or_default();
            let name = last(address);
            if name.contains('.') && name != host {
                format!("{name} ({host})")
            } else {
                host.to_owned()
            }
        }
    }
}

fn from_name(from: From) -> String {
    t(match from {
        From::Hand => "shots.from.hand",
        From::List => "shots.from.list",
        From::Document => "shots.from.document",
        From::Name => "shots.from.name",
        From::Query => "shots.from.query",
    })
}

fn image_of(bytes: Vec<u8>, name: &dyn std::fmt::Display) -> Result<Arc<Image>> {
    let format = match ending_of(&bytes) {
        Some("png") => ImageFormat::Png,
        Some("jpg") => ImageFormat::Jpeg,
        Some("gif") => ImageFormat::Gif,
        Some("webp") => ImageFormat::Webp,
        Some("bmp") => ImageFormat::Bmp,
        Some("tiff") => ImageFormat::Tiff,
        _ => return Err(Error::new("screenshots.no_picture", &[name])),
    };
    Ok(Arc::new(Image::from_bytes(format, bytes)))
}

/// Where the copies of pictures of the web are.
fn copies() -> Option<PathBuf> {
    Some(person_folder()?.join("screenshots"))
}

/// The name of a copy: the same address has the same.
fn copy_of(link: &str) -> String {
    let mut n = 0xCBF2_9CE4_8422_2325_u64;
    for b in link.bytes() {
        n = (n ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3);
    }
    format!("{n:016x}")
}

/// Forgets the copies that were made first, until there is room.
fn make_room(folder: &Path) {
    let Ok(all) = std::fs::read_dir(folder) else {
        return;
    };
    let mut all: Vec<(SystemTime, u64, PathBuf)> = all
        .flatten()
        .filter_map(|e| {
            let about = e.metadata().ok()?;
            Some((about.modified().ok()?, about.len(), e.path()))
        })
        .collect();
    all.sort();
    let mut size: u64 = all.iter().map(|(_, n, _)| n).sum();
    for (_, n, file) in all {
        if size <= ON_DISK {
            break;
        }
        if std::fs::remove_file(file).is_ok() {
            size -= n;
        }
    }
}

/// A picture of the web, or its copy here if that is not old, or the web cannot be reached.
fn from_web(link: &str, web: &Web, keep: bool) -> Result<Vec<u8>> {
    let copy = copies().filter(|_| keep).map(|f| f.join(copy_of(link)));
    let there = copy.as_ref().and_then(|c| std::fs::read(c).ok());
    let there = there.filter(|b| ending_of(b).is_some());
    let is_new = copy.as_ref().is_some_and(|c| {
        let about = std::fs::metadata(c).and_then(|m| m.modified());
        about.is_ok_and(|m| m.elapsed().is_ok_and(|e| e < OLD))
    });
    if is_new && let Some(there) = there {
        return Ok(there);
    }
    match (web.picture(link), there) {
        (Ok(bytes), _) => {
            if let Some(copy) = copy
                && write_whole(&copy, &bytes).is_ok()
                && let Some(folder) = copy.parent()
            {
                make_room(folder);
            }
            Ok(bytes)
        }
        (Err(_), Some(there)) => Ok(there),
        (Err(e), None) => Err(e),
    }
}

/// Where the bytes of a picture are.
enum Bytes {
    File(PathBuf),
    /// A part of an Excel file.
    Part(PathBuf, String),
    /// The same of one that has been read.
    Read(Arc<Vec<u8>>, String),
    /// A part of a document of the project.
    Document(Vec<u8>, String),
    Link(String),
    /// One of a document that is on a server: of which segment, and which of its pictures.
    There(Server, Of, SegmentId, usize),
}

impl Bytes {
    fn read(self, web: &Web, keep: bool) -> Result<Arc<Image>> {
        match self {
            Self::File(file) => image_of(read_file(&file)?, &file.display()),
            Self::Part(file, part) => image_of(pictures::part(&read_file(&file)?, &part)?, &part),
            Self::Read(bytes, part) => image_of(pictures::part(&bytes, &part)?, &part),
            Self::Document(bytes, part) => image_of(pictures::part(&bytes, &part)?, &part),
            Self::Link(link) => image_of(from_web(&link, web, keep)?, &link),
            Self::There(server, of, segment, at) => {
                image_of(server.picture(&of, segment, at)?, &t("shots.in.document"))
            }
        }
    }
}

/// What was read in the background.
struct Read {
    folder: Option<Result<Folder>>,
    list: Option<Result<Vec<Listed>>>,
    documents: Option<Vec<Listed>>,
}

impl Editor {
    // ------------------------------------------------------------------ finding them

    /// A place that a project says, on this computer.
    pub fn on_this_computer(&self, project: &Path, said: &str) -> PathBuf {
        let beside = project.parent().unwrap_or(Path::new(""));
        here(&beside.join(said), &self.settings.moved)
    }

    /// Takes what the project says about its screenshots, and looks for them.
    pub fn load_screenshots(&mut self, cx: &mut Context<Self>) {
        let library = self.library();
        self.forget_pictures(cx);
        let Some(o) = &self.open else {
            return;
        };
        let kept = o.work.screenshots();
        let Some((said, by_hand)) = self.tell(kept, cx) else {
            return;
        };
        let place = |said: &str, this: &Self| {
            let project = this.open.as_ref().map(|o| o.work.path().to_owned());
            let project = project.filter(|_| !said.is_empty())?;
            Some(this.on_this_computer(&project, said))
        };
        let folder = said.as_ref().and_then(|s| place(&s.folder, self));
        let list = said.as_ref().and_then(|s| place(&s.list, self));
        let own = said.as_ref().and_then(|s| s.own.clone());
        let Some(o) = &mut self.open else {
            return;
        };
        o.screens = Screens {
            number: o.screens.number + 1,
            rules: own
                .or_else(|| library.screenshot_rules())
                .unwrap_or_default(),
            said,
            by_hand,
            place: folder,
            list,
            ..Screens::default()
        };
        self.look_at_screenshots(cx);
    }

    /// Now and then: whether there are others in the folder.
    pub fn screenshots_now_and_then(&mut self, cx: &mut Context<Self>) {
        let due = |s: &Screens| {
            (s.place.is_some() || s.list.is_some())
                && s.looked_at.is_some_and(|l| l.elapsed() > AGAIN)
        };
        if self.open.as_ref().is_some_and(|o| due(&o.screens)) {
            self.look_at_screenshots(cx);
        }
    }

    /// Reads the folder, the list and, once, the Excel documents of the project.
    pub fn look_at_screenshots(&mut self, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else {
            return;
        };
        let s = &mut o.screens;
        s.looked_at = Some(Instant::now());
        if s.running {
            return;
        }
        let number = s.number;
        let theirs = o.work.away().is_some() && s.rules.documents && !s.documents_read;
        let books: Vec<Book> = if s.rules.documents && !s.documents_read && !theirs {
            // what cannot be read has no pictures
            o.work.books().unwrap_or_default()
        } else {
            Vec::new()
        };
        let s = &mut o.screens;
        s.documents_read = true;
        if theirs {
            self.fetch_pictured(number, cx);
        }
        let Some(o) = &mut self.open else {
            return;
        };
        let s = &mut o.screens;
        if s.place.is_none() && s.list.is_none() && books.is_empty() {
            if !s.by_hand.is_empty() {
                self.connect_screenshots(cx);
            }
            return;
        }
        s.running = true;
        let (place, list, number) = (s.place.clone(), s.list.clone(), s.number);
        let (rules, before) = (s.rules.clone(), Arc::clone(&s.folder));
        let known = if books.is_empty() {
            KnownTexts::default()
        } else {
            o.work.known_texts().unwrap_or_default()
        };
        let read = cx.background_executor().spawn(async move {
            let folder = place.map(|p| Folder::read(&p));
            let list = list.map(|file| rules.read_list(&file));
            let names = match &folder {
                Some(Ok(folder)) => folder,
                _ => &before,
            };
            let documents = (!books.is_empty()).then(|| {
                let of = |b: &Book| {
                    let (grid, pictures) = b.read().ok()?;
                    Some(in_document(b.document, &grid, &pictures, &known, names))
                };
                books.iter().filter_map(of).flatten().collect()
            });
            Read {
                folder,
                list,
                documents,
            }
        });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |this, cx| {
                let Some(o) = this.open.as_mut().filter(|o| o.screens.number == number) else {
                    return;
                };
                let s = &mut o.screens;
                s.running = false;
                s.wrong.clear();
                s.lost = false;
                match read.folder {
                    Some(Ok(folder)) => s.folder = Arc::new(folder),
                    Some(Err(e)) => {
                        s.lost = s.place.as_ref().is_some_and(|p| !p.is_dir());
                        s.wrong.push(match &s.place {
                            Some(place) if s.lost => tw("shots.lost.why", &[&place.display()]),
                            _ => e.to_string(),
                        });
                    }
                    None => {}
                }
                match read.list {
                    Some(Ok(list)) => {
                        let new = (From::List, list);
                        if !s.listed.contains(&new) {
                            s.listed.retain(|(from, _)| *from != From::List);
                            s.listed.push(new);
                            s.forget_those(|p| matches!(p, Picture::Part(Inside::List, _)));
                        }
                    }
                    Some(Err(e)) => s.wrong.push(e.to_string()),
                    None => {}
                }
                if let Some(documents) = read.documents {
                    s.listed.retain(|(from, _)| *from != From::Document);
                    s.listed.push((From::Document, documents));
                }
                this.connect_screenshots(cx);
                this.screenshots_seen(cx);
            })
            .ok();
        })
        .detach();
    }

    /// Whoever opens a project with screenshots sees them, unless they closed the pane once.
    pub fn screenshots_seen(&mut self, cx: &mut Context<Self>) {
        let some = self.open.as_ref().is_some_and(|o| o.screens.has_some());
        if some && self.settings.screenshots.is_none() {
            self.settings.screenshots = Some(true);
            self.show_found_pane(Some(Pane::Screenshots), cx);
            self.save_settings(cx);
        }
        cx.notify();
    }

    /// Finds again which segments the screenshots are of: the segments may be other ones now.
    pub fn connect_screenshots(&mut self, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else {
            return;
        };
        let s = &o.screens;
        if s.folder.files().is_empty()
            && s.listed.is_empty()
            && s.by_hand.is_empty()
            && s.theirs.all.is_empty()
        {
            return;
        }
        let all = o.work.all_segments();
        let Some(all) = self.tell(all, cx) else {
            return;
        };
        let Some(o) = &mut self.open else {
            return;
        };
        let places = all.iter().flat_map(|(document, segments)| {
            segments.iter().filter(|s| !s.header).map(move |s| Place {
                segment: s.id,
                document,
                name: &s.name,
                context: &s.context,
                source: &s.source,
            })
        });
        let s = &mut o.screens;
        s.shots = connect(
            &Source {
                folder: &s.folder,
                by_name: s.rules.by_name,
                listed: &s.listed,
                by_hand: &s.by_hand,
                known: &s.theirs.all,
            },
            places,
        );
        s.pictured = s.shots.keys().copied().collect();
        self.want_screenshots(cx);
        cx.notify();
    }

    // ------------------------------------------------------------------ loading them

    /// The pictures of the open segment, with those of its queries.
    pub fn shots_here(&self) -> Vec<Shot> {
        let Some(o) = &self.open else {
            return Vec::new();
        };
        let Some(segment) = o.work.get(o.active).map(|s| s.id) else {
            return Vec::new();
        };
        let mut out = o.screens.of(segment).to_vec();
        for picture in self.pictures_of_queries(segment) {
            if !out.iter().any(|s| s.picture == picture) {
                out.push(Shot {
                    picture,
                    from: From::Query,
                });
            }
        }
        out
    }

    /// Fetches those of the open segment, and of the ones after it.
    pub fn want_screenshots(&mut self, cx: &mut Context<Self>) {
        let here = self.shots_here();
        let Some(o) = &self.open else {
            return;
        };
        let mut wanted: Vec<Picture> = here.into_iter().map(|s| s.picture).take(8).collect();
        for next in 1..=3 {
            if let Some(s) = o.work.get(o.active + next) {
                let first = o.screens.of(s.id).first();
                wanted.extend(first.map(|s| s.picture.clone()));
            }
        }
        wanted.extend(o.screens.looking_at.clone());
        self.want_pictures(wanted, cx);
    }

    fn bytes_of(&self, picture: &Picture) -> Option<Result<Bytes>> {
        let o = self.open.as_ref()?;
        let s = &o.screens;
        Some(Ok(match picture {
            // nothing else that somebody has written there
            Picture::File(file) if !is_inside(file) => return None,
            Picture::File(file) => Bytes::File(s.place.as_ref()?.join(file)),
            Picture::Name(_) => return None,
            // not before somebody has said that it may ask the web
            Picture::Link(_) if self.settings.web_pictures != Some(true) => return None,
            Picture::Link(link) => Bytes::Link(link.clone()),
            Picture::Part(Inside::List, part) => Bytes::Part(s.list.clone()?, part.clone()),
            Picture::Part(Inside::Queries, part) => Bytes::Read(o.queries.bytes()?, part.clone()),
            Picture::Part(Inside::Document(_), _) if self.is_copy() => {
                match self.picture_there(picture) {
                    Some((server, of, segment, at)) => Bytes::There(server, of, segment, at),
                    None => return Some(Err(Error::new("server.sign_in", &[]))),
                }
            }
            Picture::Part(Inside::Document(id), part) => match o.work.original(*id) {
                Ok(bytes) => Bytes::Document(bytes, part.clone()),
                Err(e) => return Some(Err(e)),
            },
        }))
    }

    /// Fetches pictures that are not here yet, in the background.
    pub fn want_pictures(&mut self, wanted: Vec<Picture>, cx: &mut Context<Self>) {
        for picture in &wanted {
            let known = self.open.as_ref().and_then(|o| o.screens.loaded(picture));
            if known.is_none()
                && let Some(bytes) = self.bytes_of(picture)
            {
                self.fetch(picture.clone(), bytes, cx);
            }
        }
        let Some(o) = &mut self.open else {
            return;
        };
        let s = &mut o.screens;
        for picture in wanted {
            s.order.retain(|p| *p != picture);
            s.order.push_back(picture);
        }
        while s.order.len() > KEPT {
            if let Some(old) = s.order.pop_front()
                && let Some(Loaded::Here(image)) = s.loaded.remove(&old)
            {
                image.remove_asset(cx);
            }
        }
    }

    fn fetch(&mut self, picture: Picture, bytes: Result<Bytes>, cx: &mut Context<Self>) {
        let (web, keep) = (self.web.clone(), self.settings.keep_pictures);
        let Some(o) = &mut self.open else {
            return;
        };
        let number = o.screens.number;
        o.screens.loaded.insert(picture.clone(), Loaded::Coming);
        let read = cx
            .background_executor()
            .spawn(async move { bytes.and_then(|b| b.read(&web, keep)) });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |this, cx| {
                let Some(o) = this.open.as_mut().filter(|o| o.screens.number == number) else {
                    return;
                };
                if let Some(there) = o.screens.loaded.get_mut(&picture) {
                    *there = match read {
                        Ok(image) => Loaded::Here(image),
                        Err(e) => Loaded::Not(e.to_string()),
                    };
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// What was shown of a project that is closed takes no more room.
    pub fn forget_pictures(&mut self, cx: &mut Context<Self>) {
        if let Some(o) = &mut self.open {
            for (_, loaded) in o.screens.loaded.drain() {
                if let Loaded::Here(image) = loaded {
                    image.remove_asset(cx);
                }
            }
            o.screens.order.clear();
        }
    }

    /// Looks for everything again, also for pictures that could not be shown.
    pub fn screenshots_again(&mut self, cx: &mut Context<Self>) {
        self.forget_pictures(cx);
        if let Some(o) = &mut self.open {
            o.screens.documents_read = false;
        }
        self.look_at_screenshots(cx);
        self.want_screenshots(cx);
    }

    // ------------------------------------------------------------------ new ones

    /// The segments that a new screenshot is for: the chosen ones, or the open one.
    fn segments_for_shot(&self) -> Vec<(SegmentId, String)> {
        let Some(o) = &self.open else {
            return Vec::new();
        };
        let rows: Vec<usize> = if o.chosen.len() > 1 {
            let mut all: Vec<usize> = o.chosen.iter().copied().collect();
            all.sort_unstable();
            all
        } else {
            vec![o.active]
        };
        let of = rows.into_iter().filter_map(|r| o.work.get(r));
        of.map(|s| {
            let id = if s.name.trim().is_empty() {
                &s.context
            } else {
                &s.name
            };
            (s.id, id.clone())
        })
        .collect()
    }

    /// Whether there is a folder for new screenshots; if not, it is asked for.
    fn has_place(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(o) = &self.open else {
            return false;
        };
        if o.screens.place.as_ref().is_some_and(|p| p.is_dir()) {
            return true;
        }
        self.say(t("shots.where_to"), cx);
        self.open_shot_setup(For::Project, window, cx);
        false
    }

    /// The picture that was copied, or the files, become screenshots of the segments.
    pub fn paste_screenshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let copied = cx.read_from_clipboard();
        let entries = copied.map(|c| c.into_entries()).into_iter().flatten();
        let mut new: Vec<(Vec<u8>, &'static str)> = Vec::new();
        let mut files: Vec<PathBuf> = Vec::new();
        for entry in entries {
            match entry {
                ClipboardEntry::Image(image) => {
                    if let Some(ending) = ending_of(&image.bytes) {
                        new.push((image.bytes, ending));
                    }
                }
                ClipboardEntry::ExternalPaths(paths) => files.extend(paths.paths().to_vec()),
                ClipboardEntry::String(_) => {}
            }
        }
        if !files.is_empty() {
            return self.add_screenshots(files, window, cx);
        }
        // one picture may be there in several formats
        let Some((bytes, ending)) = new.into_iter().next() else {
            return self.say(t("shots.nothing_copied"), cx);
        };
        if self.has_place(window, cx) {
            self.keep_screenshots(vec![New::Bytes(bytes, ending)], cx);
        }
    }

    /// Files become screenshots of the segments.
    pub fn add_screenshots(
        &mut self,
        files: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_place(window, cx) {
            self.keep_screenshots(files.into_iter().map(New::File).collect(), cx);
        }
    }

    fn keep_screenshots(&mut self, new: Vec<New>, cx: &mut Context<Self>) {
        let segments = self.segments_for_shot();
        let (Some(o), Some((_, id))) = (&self.open, segments.first().cloned()) else {
            return;
        };
        let Some(place) = o.screens.place.clone() else {
            return;
        };
        let number = o.screens.number;
        let written = cx.background_executor().spawn(async move {
            let mut out: Vec<String> = Vec::new();
            for new in new {
                let (bytes, ending) = match new {
                    New::Bytes(bytes, ending) => (bytes, ending),
                    New::File(file) => {
                        // one that is in the folder already stays where it is
                        if let Ok(inside) = file.strip_prefix(&place) {
                            let parts = inside.iter().map(|p| p.to_string_lossy());
                            out.push(parts.collect::<Vec<_>>().join("/"));
                            continue;
                        }
                        let bytes = read_file(&file)?;
                        let ending = ending_of(&bytes).ok_or_else(|| {
                            Error::new("screenshots.no_picture", &[&file.display()])
                        })?;
                        (bytes, ending)
                    }
                };
                let name = name_for(&id, ending, |n| place.join(n).exists());
                write_whole(&place.join(&name), &bytes)?;
                out.push(name);
            }
            Ok::<_, Error>(out)
        });
        cx.spawn(async move |this, cx| {
            let written = written.await;
            this.update(cx, |this, cx| {
                let Some(files) = this.tell(written, cx) else {
                    return;
                };
                let Some(o) = this.open.as_mut().filter(|o| o.screens.number == number) else {
                    return;
                };
                for (segment, _) in &segments {
                    let said = o.screens.by_hand.entry(*segment).or_default();
                    for file in &files {
                        let picture = Picture::File(file.clone());
                        said.without.retain(|p| *p != picture);
                        if !said.with.contains(&picture) {
                            said.with.push(picture);
                        }
                    }
                }
                this.said_by_hand(cx);
                this.look_at_screenshots(cx);
                this.say(tw("shots.added", &[&files.join(", ")]), cx);
            })
            .ok();
        })
        .detach();
    }

    /// What people have said about screenshots, when somebody else has.
    pub fn take_by_hand(&mut self, all: HashMap<SegmentId, ByHand>, cx: &mut Context<Self>) {
        if let Some(o) = &mut self.open
            && o.screens.by_hand != all
        {
            o.screens.by_hand = all;
            self.show_by_hand(cx);
            // there can be a new file, too
            self.look_at_screenshots(cx);
        }
    }

    /// Keeps what a person said about screenshots, and shows what comes of it.
    fn said_by_hand(&mut self, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else {
            return;
        };
        o.screens.by_hand.retain(|_, s| *s != ByHand::default());
        let kept = o.work.set_screenshots_by_hand(&o.screens.by_hand);
        self.tell(kept, cx);
        self.show_by_hand(cx);
    }

    fn show_by_hand(&mut self, cx: &mut Context<Self>) {
        self.connect_screenshots(cx);
        // the last one of all is gone
        if let Some(o) = &mut self.open
            && o.screens.folder.files().is_empty()
            && o.screens.listed.is_empty()
            && o.screens.by_hand.is_empty()
            && o.screens.theirs.all.is_empty()
        {
            o.screens.shots.clear();
            o.screens.pictured.clear();
        }
        cx.notify();
    }

    /// This one is not about the open segment. The picture stays where it is.
    fn take_screenshot_away(&mut self, shot: &Shot, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else {
            return;
        };
        let Some(segment) = o.work.get(o.active).map(|s| s.id) else {
            return;
        };
        let said = o.screens.by_hand.entry(segment).or_default();
        said.with.retain(|p| *p != shot.picture);
        if !said.without.contains(&shot.picture) {
            said.without.push(shot.picture.clone());
        }
        o.screens.looking_at = None;
        self.said_by_hand(cx);
    }

    fn put_screenshots_back(&mut self, segment: SegmentId, cx: &mut Context<Self>) {
        if let Some(o) = &mut self.open
            && let Some(said) = o.screens.by_hand.get_mut(&segment)
        {
            said.without.clear();
        }
        self.said_by_hand(cx);
    }

    /// Asks where the folder is on this computer, and remembers it for the other projects too.
    fn find_screenshots(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_folder(
            t("shots.lost.choose"),
            |this, folder, _, cx| {
                let Some(o) = &this.open else {
                    return;
                };
                let said = o.screens.said.as_ref().map(|s| s.folder.clone());
                let beside = o.work.path().parent().unwrap_or(Path::new(""));
                let Some(said) = said.map(|s| beside.join(s)) else {
                    return;
                };
                this.is_here(&said, &folder, cx);
            },
            window,
            cx,
        );
    }

    /// Pictures of the web may be fetched, or not.
    pub fn allow_web_pictures(&mut self, yes: bool, cx: &mut Context<Self>) {
        self.settings.web_pictures = Some(yes);
        self.save_settings(cx);
        self.want_screenshots(cx);
        cx.notify();
    }

    /// Copies of pictures of the web stay on this computer, or those that are here go too.
    pub fn keep_web_pictures(&mut self, yes: bool, cx: &mut Context<Self>) {
        self.settings.keep_pictures = yes;
        self.save_settings(cx);
        if !yes && let Some(folder) = copies() {
            // only this program writes there
            std::fs::remove_dir_all(folder).ok();
        }
        cx.notify();
    }

    // ------------------------------------------------------------------ the pane

    /// The mark beside the number of a segment that has screenshots.
    pub fn screenshot_mark(&self, segment: SegmentId) -> Option<AnyElement> {
        let o = self.open.as_ref()?;
        let n = o.screens.of(segment).len();
        let look = self.look;
        (n > 0).then(|| {
            div()
                .id("shot")
                .child(
                    Icon::empty()
                        .path("icons/image.svg")
                        .size(px(12.))
                        .text_color(look.text3),
                )
                .tooltip(move |window, cx| Tooltip::new(tw("shots.mark", &[&n])).build(window, cx))
                .into_any_element()
        })
    }

    /// A picture that opens large when somebody presses it, or what has become of it.
    pub fn picture(
        &self,
        id: impl Into<ElementId>,
        picture: &Picture,
        height: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = self.look;
        let loaded = self.open.as_ref().and_then(|o| o.screens.loaded(picture));
        let quiet = |text: String| {
            div()
                .py_1()
                .text_size(px(11.))
                .text_color(look.text3)
                .child(text)
        };
        match (loaded, picture) {
            (Some(Loaded::Here(image)), _) => {
                let of = picture.clone();
                // as wide as it is, if it is not too high for its place then
                #[expect(clippy::cast_precision_loss, reason = "no picture is so large")]
                let width = size_of(&image.bytes).map(|(w, h)| {
                    let (w, h) = (w as f32, h as f32);
                    px(w).min(height * (w / h))
                });
                div()
                    .id(id)
                    .role(gpui_kit::Role::Button)
                    .aria_label(name_of(picture))
                    .cursor_pointer()
                    .flex()
                    .child(
                        img(ImageSource::Image(Arc::clone(image)))
                            .map(|i| match width {
                                Some(width) => i.w(width),
                                None => i.max_h(height),
                            })
                            .max_w_full()
                            .object_fit(ObjectFit::ScaleDown)
                            .rounded(px(3.))
                            .border_1()
                            .border_color(look.border),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_screenshot(Some(of.clone()), window, cx);
                    }))
                    .into_any_element()
            }
            (Some(Loaded::Coming), _) => quiet(t("shots.coming")).into_any_element(),
            (Some(Loaded::Not(why)), _) => div()
                .py_1()
                .text_size(px(11.))
                .text_color(look.warning)
                .child(why.clone())
                .into_any_element(),
            (None, Picture::Link(_)) if self.settings.web_pictures.is_none() => div()
                .id(id)
                .py_1()
                .child(quiet(t("shots.web.ask")))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            Button::new("shots-web-yes")
                                .xsmall()
                                .label(t("shots.web.yes"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.allow_web_pictures(true, cx);
                                })),
                        )
                        .child(
                            Button::new("shots-web-no")
                                .xsmall()
                                .ghost()
                                .label(t("shots.web.no"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.allow_web_pictures(false, cx);
                                })),
                        ),
                )
                .into_any_element(),
            (None, Picture::Name(name)) => {
                quiet(tw("shots.not_in_folder", &[name])).into_any_element()
            }
            (None, _) => div().into_any_element(),
        }
    }

    /// Opens a link in the person's browser.
    pub fn link_button(
        &self,
        id: impl Into<ElementId>,
        link: &str,
        cx: &mut Context<Self>,
    ) -> Button {
        let to = link.to_owned();
        Button::new(id)
            .ghost()
            .xsmall()
            .label(t("shots.browser"))
            .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&to)))
    }

    /// The screenshots of the open segment.
    pub fn screenshots_pane(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let Some(o) = &self.open else {
            return Vec::new();
        };
        let s = &o.screens;
        let mut out: Vec<AnyElement> = Vec::new();
        let small =
            |text: String, colour: Rgba| div().text_size(px(11.)).text_color(colour).child(text);
        let shots = self.shots_here();
        for (i, shot) in shots.iter().enumerate() {
            let away = shot.clone();
            out.push(
                div()
                    .pb_2()
                    .child(self.picture(("shot", i), &shot.picture, px(260.), cx))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_x_2()
                            .items_center()
                            .child(small(
                                format!("{} · {}", name_of(&shot.picture), from_name(shot.from)),
                                look.text3,
                            ))
                            .when_some(
                                match &shot.picture {
                                    Picture::Link(link) => Some(link.as_str()),
                                    _ => None,
                                },
                                |d, link| d.child(self.link_button(("shot-link", i), link, cx)),
                            )
                            .when(shot.from != From::Query, |d| {
                                d.child(
                                    Button::new(("shot-away", i))
                                        .ghost()
                                        .xsmall()
                                        .label(t("shots.away"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.take_screenshot_away(&away, cx);
                                        })),
                                )
                            }),
                    )
                    .into_any_element(),
            );
        }
        if shots.is_empty() && s.wrong.is_empty() {
            let text = if s.running {
                "shots.looking"
            } else if s.said.is_none() && !s.has_some() {
                "shots.none.yet"
            } else {
                "shots.none.here"
            };
            out.push(small(t(text), look.text3).pb_1().into_any_element());
        }
        for wrong in &s.wrong {
            let said = small(wrong.clone(), look.error).pb_1();
            out.push(said.into_any_element());
        }
        let segment = o.work.get(o.active).map(|s| s.id);
        let away = segment.and_then(|s| Some((s, s_len(o.screens.by_hand.get(&s)?))));
        let mut buttons = div().flex().flex_wrap().gap_2();
        if s.lost {
            buttons = buttons.child(
                Button::new("shots-lost")
                    .xsmall()
                    .label(t("shots.lost"))
                    .on_click(cx.listener(|this, _, window, cx| this.find_screenshots(window, cx))),
            );
        }
        if s.said.is_some() {
            buttons = buttons
                .child(
                    Button::new("shots-paste")
                        .xsmall()
                        .label(Command::PasteScreenshot.short())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.paste_screenshot(window, cx);
                        })),
                )
                .child(
                    Button::new("shots-again")
                        .xsmall()
                        .ghost()
                        .label(t("shots.again"))
                        .on_click(cx.listener(|this, _, _, cx| this.screenshots_again(cx))),
                );
        } else if self.manages() {
            buttons = buttons.child(
                Button::new("shots-set-up")
                    .xsmall()
                    .label(Command::ScreenshotSetup.short())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_shot_setup(For::Project, window, cx);
                    })),
            );
        }
        if let Some((segment, n)) = away.filter(|(_, n)| *n > 0) {
            buttons = buttons.child(
                Button::new("shots-back")
                    .xsmall()
                    .ghost()
                    .label(tw("shots.back", &[&n]))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.put_screenshots_back(segment, cx);
                    })),
            );
        }
        out.push(buttons.into_any_element());
        out
    }
}

/// How many pictures a person has taken away from a segment.
fn s_len(said: &ByHand) -> usize {
    said.without.len()
}

/// A new screenshot.
enum New {
    Bytes(Vec<u8>, &'static str),
    File(PathBuf),
}

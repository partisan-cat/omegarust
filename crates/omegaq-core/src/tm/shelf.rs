// SPDX-License-Identifier: GPL-3.0-or-later
//! All that is searched for a language of a project: its TMs, and its own translations. It does not need the project
//! itself, so that it can work beside the window.

use std::{
    collections::{HashMap, HashSet, hash_map::DefaultHasher},
    hash::{Hash as _, Hasher as _},
    path::{Path, PathBuf},
};

use super::{
    Context, Entry, EntryId, Match, Memory,
    analysis::{Analysis, Bands},
    concordance::{Found, Options, Search},
    delta::{difference, with_numbers, with_tags_of},
    words::Words,
};
use crate::{
    Error, Language, Result, Text,
    project::{Own, Project, SegmentId, context, entry},
};

/// Where a match comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum From {
    /// The project's own translations.
    Project,
    /// The TM with this name.
    Memory(String),
}

/// A match and where it comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub found: Match,
    pub from: From,
}

impl Offer {
    /// The translation as it goes into a segment: with the segment's tags, and with its numbers if nothing else
    /// differs.
    #[must_use]
    pub fn fitted(&self, source: &Text) -> Text {
        let entry = &self.found.entry;
        let patched = if self.found.rate < 100 {
            with_numbers(&difference(source, &entry.source), &entry.target)
        } else {
            None
        };
        with_tags_of(
            patched.as_ref().unwrap_or(&entry.target),
            &entry.source,
            source,
        )
    }
}

/// A segment to find matches for.
#[derive(Clone, Debug)]
pub struct Wanted {
    pub segment: SegmentId,
    pub source: Text,
    pub context: Context,
}

/// Which matches fill segments, and what else is done to those.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Filling {
    /// 50 to 102.
    pub lowest: u8,
    /// Say of a match from this rate on that it is [`Fill::sure`].
    pub sure_from: u8,
    /// Not when equally good matches have other translations.
    pub only_clear: bool,
}

/// What pre-translation found for a segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fill {
    pub segment: SegmentId,
    pub text: Text,
    pub rate: u8,
    /// It can be confirmed or locked, as far as [`Filling`] says.
    pub sure: bool,
    /// It would be sure, but there are others as good.
    pub unclear: bool,
}

/// An entry of the project's own work: to know whether it is another one now.
#[derive(Debug)]
struct Kept {
    id: EntryId,
    document: String,
    hash: u64,
}

fn hash(entry: &Entry) -> u64 {
    let mut h = DefaultHasher::new();
    entry.hash(&mut h);
    h.finish()
}

/// The project's translations and its TMs, for one language.
#[derive(Debug)]
pub struct Shelf {
    own: Memory,
    own_ids: HashMap<SegmentId, Kept>,
    memories: Vec<(PathBuf, bool, Memory)>,
    words: [Words; 2],
}

impl Shelf {
    /// Opens the TMs (`true`: confirmed translations go into it) and takes in the project's own work. A TM that cannot
    /// be opened does not stop the others: it is told with them.
    ///
    /// # Errors
    /// Only when there is no memory left.
    pub fn open(
        source: &Language,
        target: &Language,
        memories: &[(PathBuf, bool)],
        own: Vec<Own>,
    ) -> Result<(Self, Vec<Error>)> {
        let mut out = Self {
            own: Memory::temporary(source, target)?,
            own_ids: HashMap::new(),
            memories: Vec::new(),
            words: [Words::of(source), Words::of(target)],
        };
        let errors = out.set_memories(memories);
        out.changed(
            &[],
            own.into_iter()
                .map(|o| (o.segment, Some(o.entry)))
                .collect(),
        )?;
        Ok((out, errors))
    }

    /// Uses these TMs from now on, and closes the ones that it had. Those that cannot be opened are told.
    pub fn set_memories(&mut self, memories: &[(PathBuf, bool)]) -> Vec<Error> {
        self.memories.clear();
        let mut errors = Vec::new();
        for (path, writes) in memories {
            match Memory::open(path) {
                Ok(m) => self.memories.push((path.clone(), *writes, m)),
                Err(e) => errors.push(e),
            }
        }
        errors
    }

    /// Goes through the project's own translations for a search, as number 0. Whether it goes on.
    ///
    /// # Errors
    /// Only when there is no memory left.
    pub fn look(&self, search: &mut Search) -> Result<bool> {
        let mut goes_on = true;
        self.own.each(|m| {
            goes_on = search.look(0, m.id, &m.entry);
            Ok(goes_on)
        })?;
        Ok(goes_on)
    }

    /// What a project uses for a language; `path` is where the project is, since a TM's path may start there.
    ///
    /// # Errors
    /// When the language is not of the project, or the project cannot be read.
    pub fn of(project: &Project, path: &Path, target: &Language) -> Result<(Self, Vec<Error>)> {
        let own = project.own_work(target)?;
        let memories = memories_of(project, path, target)?;
        Self::open(project.source(), target, &memories, own)
    }

    /// The TMs that are open: their file, name and whether they are written.
    pub fn memories(&self) -> impl Iterator<Item = (&Path, &str, bool)> {
        self.memories
            .iter()
            .map(|(path, writes, m)| (path.as_path(), m.name(), *writes))
    }

    /// Segments that have another translation now, or none. If they are all of some documents', their names are given: then
    /// the entries of the segments that are not among them go, since those are not there any more.
    ///
    /// # Errors
    /// Only when there is no memory left.
    pub fn changed(
        &mut self,
        whole: &[String],
        segments: Vec<(SegmentId, Option<Entry>)>,
    ) -> Result<()> {
        let ids = &mut self.own_ids;
        self.own.together(|m| {
            if !whole.is_empty() {
                let there: HashSet<SegmentId> = segments.iter().map(|(id, _)| *id).collect();
                let gone: Vec<SegmentId> = ids
                    .iter()
                    // what the file has for older sources stays (see `Own`)
                    .filter(|(id, k)| {
                        **id > 0 && whole.contains(&k.document) && !there.contains(id)
                    })
                    .map(|(id, _)| *id)
                    .collect();
                for id in gone {
                    if let Some(kept) = ids.remove(&id) {
                        m.remove(kept.id)?;
                    }
                }
            }
            for (segment, entry) in segments {
                let hash = entry.as_ref().map(hash);
                if ids.get(&segment).map(|k| k.hash) == hash {
                    continue;
                }
                if let Some(kept) = ids.remove(&segment) {
                    m.remove(kept.id)?;
                }
                if let (Some(entry), Some(hash)) = (entry, hash) {
                    let id = m.insert_new(&entry)?;
                    let document = entry.document;
                    ids.insert(segment, Kept { id, document, hash });
                }
            }
            Ok(())
        })
    }

    /// Puts confirmed translations in every TM that is written.
    ///
    /// # Errors
    /// When one of them cannot be written.
    pub fn confirmed(&mut self, entries: &[Entry]) -> Result<()> {
        for (_, _, m) in self.memories.iter_mut().filter(|(_, writes, _)| *writes) {
            m.together(|m| {
                for e in entries {
                    m.replace(e)?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    /// The best matches for a segment, not counting its own translation.
    ///
    /// # Errors
    /// When a TM cannot be read.
    pub fn find(&mut self, wanted: &Wanted, lowest: u8, most: usize) -> Result<Vec<Offer>> {
        let itself = self.own_ids.get(&wanted.segment).map(|k| k.id);
        self.search(wanted, lowest, most, &|m| Some(m.id) != itself)
    }

    fn search(
        &mut self,
        wanted: &Wanted,
        lowest: u8,
        most: usize,
        own: &dyn Fn(&Match) -> bool,
    ) -> Result<Vec<Offer>> {
        let mut all: Vec<Offer> = Vec::new();
        let (source, context) = (&wanted.source, &wanted.context);
        for found in self.own.find(source, context, lowest, most, own)? {
            all.push(Offer {
                found,
                from: From::Project,
            });
        }
        for (_, _, memory) in &mut self.memories {
            for found in memory.find(source, context, lowest, most, &|_| true)? {
                all.push(Offer {
                    found,
                    from: From::Memory(memory.name().to_owned()),
                });
            }
        }
        // of equal ones the newest; the project's own go first among those
        all.sort_by_key(|o| std::cmp::Reverse((o.found.rate, o.found.entry.changed_at)));
        let mut seen = HashSet::new();
        all.retain(|o| {
            let e = &o.found.entry;
            seen.insert((e.source.spelled(), e.target.spelled()))
        });
        all.truncate(most);
        Ok(all)
    }

    /// The words that a source is compared by.
    #[must_use]
    pub fn words(&self, source: &Text) -> Vec<u32> {
        self.words[0].numbers(&source.spelled())
    }

    /// The rate of the best match, from 50 on.
    ///
    /// # Errors
    /// When a TM cannot be read.
    pub fn rate(&mut self, wanted: &Wanted) -> Result<Option<u8>> {
        Ok(self.find(wanted, 50, 1)?.first().map(|o| o.found.rate))
    }

    /// The translation that a segment would get, if there is one good enough.
    ///
    /// # Errors
    /// When a TM cannot be read.
    pub fn fill(&mut self, wanted: &Wanted, how: &Filling) -> Result<Option<Fill>> {
        let offers = self.find(wanted, how.lowest.min(100), 10)?;
        let Some(best) = offers.first().filter(|o| o.found.rate >= how.lowest) else {
            return Ok(None);
        };
        let rate = best.found.rate;
        let text = best.fitted(&wanted.source);
        let others = offers
            .iter()
            .skip(1)
            .take_while(|o| o.found.rate == rate)
            .any(|o| o.found.entry.target.spelled() != best.found.entry.target.spelled());
        let chosen = rate >= how.sure_from;
        Ok(Some(Fill {
            segment: wanted.segment,
            // a translation that lost a tag needs somebody
            sure: chosen
                && !(others && how.only_clear)
                && text.check_tags(&wanted.source).is_fine(),
            unclear: chosen && others && how.only_clear,
            text,
            rate,
        }))
    }

    /// Counts a segment of a document for an analysis. The translations of that same document are no matches: what
    /// comes again in it is a repetition.
    ///
    /// # Errors
    /// When a TM cannot be read.
    pub fn analyse(
        &mut self,
        analysis: &mut Analysis,
        bands: &mut Bands,
        wanted: &Wanted,
        document: &str,
    ) -> Result<()> {
        let best = self.search(wanted, 50, 1, &|m| m.entry.document != document)?;
        analysis.count(bands, &wanted.source, best.first().map(|o| &o.found));
        Ok(())
    }

    /// Looks for words in the TMs and the project. [`super::concordance::Hit::from`] is 0 for the project, and then
    /// the TMs in their order.
    ///
    /// # Errors
    /// When the query is too short or too long, or a TM cannot be read.
    pub fn concordance(&self, options: &Options) -> Result<Found> {
        let mut search = Search::new(options, self.words[0], self.words[1])?;
        let all = std::iter::once(&self.own).chain(self.memories.iter().map(|(.., m)| m));
        for (from, memory) in all.enumerate() {
            let mut enough = false;
            memory.each(|m| {
                enough = !search.look(from, m.id, &m.entry);
                Ok(!enough)
            })?;
            if enough {
                break;
            }
        }
        Ok(search.finish())
    }
}

/// The files of the TMs that a project uses for a language, and whether they are written.
///
/// # Errors
/// When the language is not of the project, or the project cannot be read.
pub fn memories_of(
    project: &Project,
    path: &Path,
    target: &Language,
) -> Result<Vec<(PathBuf, bool)>> {
    let folder = path.parent().unwrap_or(Path::new(""));
    let all = project.memories(target)?.into_iter();
    Ok(all.map(|a| (folder.join(a.path), a.writes)).collect())
}

/// Puts segments that somebody has confirmed, other than one by one in the editor, in the TMs that are written.
///
/// # Errors
/// When the project cannot be read, or a TM cannot be written.
pub fn remember(
    project: &Project,
    path: &Path,
    language: &Language,
    these: &[SegmentId],
) -> Result<()> {
    let mut tms = memories_of(project, path, language)?;
    tms.retain(|(_, writes)| *writes);
    if tms.is_empty() || these.is_empty() {
        return Ok(());
    }
    let these: HashSet<SegmentId> = these.iter().copied().collect();
    let mut entries = Vec::new();
    for d in project.documents()? {
        let segments = project.segments(d.id, language)?;
        for (i, s) in segments.iter().enumerate() {
            if these.contains(&s.id) && s.confirmed.iter().any(Option::is_some) {
                entries.extend(entry(s, &context(&segments, i), &d.name));
            }
        }
    }
    for (tm, _) in tms {
        Memory::open(&tm)?.together(|m| {
            for e in &entries {
                m.replace(e)?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(segment: SegmentId, source: &str) -> Wanted {
        Wanted {
            segment,
            source: source.into(),
            context: Context::default(),
        }
    }

    fn entry(source: &str, target: &str, document: &str) -> Entry {
        Entry {
            source: source.into(),
            target: target.into(),
            document: document.into(),
            ..Entry::default()
        }
    }

    #[test]
    fn the_projects_own_work_is_a_match_but_not_for_itself() {
        let (en, es) = ("en".parse().unwrap(), "es".parse().unwrap());
        let own = vec![
            Own {
                segment: 1,
                entry: entry("Level 1", "Nivel 1", "a.po"),
            },
            Own {
                segment: 2,
                entry: entry("Level 1", "Nivel 1", "a.po"),
            },
        ];
        let missing = PathBuf::from("there-is-no-such.omegatm");
        let (mut s, errors) = Shelf::open(&en, &es, &[(missing, true)], own).unwrap();
        assert_eq!(errors[0].key, "tm.missing");
        // the other segment has the same translation
        assert_eq!(s.find(&wanted(1, "Level 1"), 50, 9).unwrap().len(), 1);
        s.changed(&[], vec![(2, None)]).unwrap();
        assert!(s.find(&wanted(1, "Level 1"), 50, 9).unwrap().is_empty());
        assert_eq!(s.rate(&wanted(3, "Level 1")).unwrap(), Some(100));
        let offers = s.find(&wanted(3, "Level 2"), 50, 9).unwrap();
        assert_eq!(offers[0].found.rate, 99);
        assert_eq!(offers[0].fitted(&"Level 2".into()).spelled(), "Nivel 2");
        let one = |id, target: &str| vec![(id, Some(entry("Level 2", target, "b.po")))];
        s.changed(&[], one(4, "Etapa 2")).unwrap();
        let how = Filling {
            lowest: 100,
            sure_from: 100,
            only_clear: true,
        };
        let fill = s.fill(&wanted(5, "Level 2"), &how).unwrap().unwrap();
        assert_eq!((fill.text.chars(), fill.sure), ("Etapa 2", true));
        s.changed(&[], one(6, "Nivel 2")).unwrap();
        let fill = s.fill(&wanted(5, "Level 2"), &how).unwrap().unwrap();
        assert!(fill.unclear && !fill.sure);
        assert!(s.fill(&wanted(5, "Level 3"), &how).unwrap().is_none());

        let (mut analysis, mut bands) = (Analysis::default(), Bands::default());
        for document in ["b.po", "c.po", "c.po"] {
            s.analyse(&mut analysis, &mut bands, &wanted(9, "Level 2"), document)
                .unwrap();
        }
        let segments: Vec<usize> = super::super::analysis::Band::ALL
            .iter()
            .map(|&b| bands.get(b).segments)
            .collect();
        // in b.po only the 99% of a.po counts; then the text was seen
        assert_eq!(segments, [0, 2, 0, 1, 0, 0, 0, 0]);
        let options = Options {
            query: "level".into(),
            ..Options::default()
        };
        assert_eq!(s.concordance(&options).unwrap().hits.len(), 3);
        // segment 4 is not in its document any more
        s.changed(&["b.po".into()], one(6, "Nivel 2")).unwrap();
        assert_eq!(s.concordance(&options).unwrap().hits.len(), 2);
    }
}

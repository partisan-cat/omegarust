// SPDX-License-Identifier: GPL-3.0-or-later
//! Spelling in the editor: lines under words that no dictionary has, what they may have been meant to be, and the
//! dictionaries. A dictionary is read beside the window; looking a word up takes no time.

use std::{collections::HashSet, ops::Range, path::PathBuf, rc::Rc, sync::Arc};

use gpui_kit::{
    component::{
        input::{SpellChecker, TextareaState},
        menu::{PopupMenu, PopupMenuItem},
    },
    *,
};
use omegaq_core::{
    Text,
    files::person_folder,
    qa::Check,
    spelling::{Speller, add, added, included},
};

use crate::{
    editor::Editor,
    tags,
    texts::{t, tw},
};

/// The spelling of the open language.
#[derive(Debug, Default)]
pub struct Spelling {
    /// `None` as long as it is not read, and when there is no dictionary.
    pub speller: Option<Arc<Speller>>,
    /// It was looked for, and there is none.
    pub missing: bool,
    number: u64,
}

/// Looks at the words in one text box.
struct InBox {
    speller: Arc<Speller>,
    source: String,
    /// How the tags are written in the box.
    tags: Vec<String>,
    /// Words that are right in this project.
    ignored: Rc<HashSet<String>>,
}

impl InBox {
    fn wrong(&self, text: &str) -> Vec<Range<usize>> {
        let mut plain = text.to_owned();
        for tag in &self.tags {
            // as long as before, so that the places stay
            if plain.contains(tag.as_str()) {
                plain = plain.replace(tag.as_str(), &"\u{1}".repeat(tag.len()));
            }
        }
        let mut out = self.speller.wrong(&plain, &self.source);
        out.retain(|r| !self.ignored.contains(&text[r.clone()]));
        out
    }
}

impl SpellChecker for InBox {
    fn misspelled_words(&self, text: &str, _: &App) -> Vec<Range<usize>> {
        self.wrong(text)
    }

    fn guesses(&self, word: &str, _: &App) -> Vec<SharedString> {
        let all = self.speller.guesses(word).into_iter();
        all.map(Into::into).collect()
    }

    fn learn(&self, word: &str, _: &mut App) {
        // the menu here does it, and says when it does not work
        self.speller.learn(word).ok();
    }
}

/// The word that the menu was asked for on.
pub struct Misspelt {
    range: Range<usize>,
    word: String,
    guesses: Vec<String>,
}

impl Editor {
    /// Reads the dictionary of the open language, beside the window. The terms of the project are right too.
    pub fn load_spelling(&mut self, again: bool, cx: &mut Context<Self>) {
        let on = self.settings.spelling;
        let Some(o) = &mut self.open else {
            return;
        };
        if let (Some(speller), Some(glossary)) = (&o.spelling.speller, &o.terms.glossary)
            && !again
        {
            speller.set_terms(glossary);
            return self.renew_spelling(cx);
        }
        o.spelling.number += 1;
        let number = o.spelling.number;
        (o.spelling.speller, o.spelling.missing) = (None, false);
        if !on {
            return self.renew_spelling(cx);
        }
        let language = o.work.language().clone();
        let glossary = o.terms.glossary.clone();
        let read = cx.background_executor().spawn(async move {
            let speller = Speller::open(&language, person_folder().as_deref());
            if let (Ok(Some(speller)), Some(glossary)) = (&speller, &glossary) {
                speller.set_terms(glossary);
            }
            speller
        });
        cx.spawn(async move |this, cx| {
            let speller = read.await;
            this.update(cx, |this, cx| {
                let still = |o: &crate::editor::Open| o.spelling.number == number;
                if !this.open.as_ref().is_some_and(still) {
                    return;
                }
                let speller = this.tell(speller, cx).flatten();
                if let Some(o) = &mut this.open {
                    o.spelling.missing = speller.is_none();
                    o.spelling.speller = speller.map(Arc::new);
                }
                this.renew_spelling(cx);
            })
            .ok();
        })
        .detach();
    }

    /// The words are looked at again in all boxes.
    pub fn renew_spelling(&mut self, cx: &mut Context<Self>) {
        if let Some(o) = &mut self.open {
            o.closed.clear();
            let kinds = o.rules.ignored.kinds.iter();
            let word =
                |k: &String| Some(k.strip_prefix(Check::Spelling.name())?.get(1..)?.to_owned());
            self.right_here = Rc::new(kinds.filter_map(word).collect());
        }
        self.spell_open(cx);
        cx.notify();
    }

    /// What looks at the words of a translation.
    pub fn speller_of(&self, source: &Text, target: &Text) -> Option<Rc<dyn SpellChecker>> {
        let speller = self.open.as_ref()?.spelling.speller.clone()?;
        Some(Rc::new(self.looks_at(speller, source, target)))
    }

    fn looks_at(&self, speller: Arc<Speller>, source: &Text, target: &Text) -> InBox {
        let mut tags: Vec<String> = Vec::new();
        for tag in source.tags().iter().chain(target.tags()) {
            let name = tags::name(tag);
            if !tags.contains(&name) {
                tags.push(name);
            }
        }
        InBox {
            speller,
            source: source.chars().to_owned(),
            tags,
            ignored: Rc::clone(&self.right_here),
        }
    }

    /// The box of the open translation looks at its words.
    pub fn spell_open(&mut self, cx: &mut Context<Self>) {
        let here = self.open.as_ref().and_then(|o| o.work.get(o.active));
        let checker = here.filter(|s| !s.header).and_then(|s| {
            let target = s.target().cloned().unwrap_or_default();
            self.speller_of(&s.source, &target)
        });
        self.target
            .update(cx, |s, cx| s.set_spell_checker(checker, cx));
    }

    /// Takes note of the word under the mouse, for the menu that opens there.
    pub fn note_misspelt(&mut self, at: Point<Pixels>, cx: &App) {
        let (place, _) = self.target.read(cx).index_for_mouse_position(at);
        self.note_misspelt_at(place, cx);
    }

    pub fn note_misspelt_at(&mut self, place: usize, cx: &App) {
        self.misspelt = None;
        let Some(o) = &self.open else {
            return;
        };
        let (Some(s), Some(speller)) = (o.work.get(o.active), o.spelling.speller.clone()) else {
            return;
        };
        let state = self.target.read(cx);
        self.misspelt = self.misspelt_at(place, &s.source, speller, state);
    }

    fn misspelt_at(
        &self,
        place: usize,
        source: &Text,
        speller: Arc<Speller>,
        state: &TextareaState,
    ) -> Option<Misspelt> {
        let value = state.value();
        let looks = self.looks_at(speller, source, &self.now_typed());
        let range = looks
            .wrong(&value)
            .into_iter()
            .find(|r| (r.start..=r.end).contains(&place))?;
        let word = value[range.clone()].to_owned();
        let guesses = looks.speller.guesses(&word);
        Some(Misspelt {
            range,
            word,
            guesses,
        })
    }

    /// What can be done about the word that the menu was asked for on.
    pub fn spelling_menu(&self, mut menu: PopupMenu, cx: &Context<Self>) -> PopupMenu {
        let Some(m) = &self.misspelt else {
            return menu;
        };
        let this = cx.entity().downgrade();
        let may = self
            .open
            .as_ref()
            .is_some_and(|o| o.work.why_not(o.active).is_none());
        if m.guesses.is_empty() {
            menu = menu.item(PopupMenuItem::new(t("spelling.no_guess")).disabled(true));
        }
        for guess in &m.guesses {
            let (this, range, new) = (this.clone(), m.range.clone(), guess.clone());
            menu = menu.item(PopupMenuItem::new(guess.clone()).disabled(!may).on_click(
                move |_, window, cx| {
                    this.update(cx, |this, cx| {
                        this.target.update(cx, |s, cx| {
                            s.focus(window, cx);
                            s.set_selected_range(range.clone(), cx);
                            s.replace(new.clone(), window, cx);
                        });
                    })
                    .ok();
                },
            ));
        }
        let (word, there) = (m.word.clone(), this.clone());
        menu = menu
            .separator()
            .item(
                PopupMenuItem::new(tw("spelling.learn", &[&word])).on_click(move |_, _, cx| {
                    there.update(cx, |this, cx| this.learn(&word, cx)).ok();
                }),
            );
        let word = m.word.clone();
        menu.item(
            PopupMenuItem::new(tw("spelling.ignore", &[&word])).on_click(move |_, _, cx| {
                this.update(cx, |this, cx| this.right_in_project(&word, cx))
                    .ok();
            }),
        )
        .separator()
    }

    /// Adds a word to the person's own, for every project.
    fn learn(&mut self, word: &str, cx: &mut Context<Self>) {
        let speller = self.open.as_ref().and_then(|o| o.spelling.speller.clone());
        let Some(speller) = speller else {
            return;
        };
        if self.tell(speller.learn(word), cx).is_some() {
            self.renew_spelling(cx);
            self.say(tw("spelling.learned", &[&word]), cx);
        }
    }

    /// A word is right in this project.
    fn right_in_project(&mut self, word: &str, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else {
            return;
        };
        let kind = format!("{}:{word}", Check::Spelling.name());
        let done = o.work.ignore_kind(&kind, true);
        self.after_ignoring(done, cx);
    }

    // ------------------------------------------------------------------ dictionaries

    /// The dictionaries there are, for the settings.
    pub fn dictionaries(&self) -> String {
        let mut all: Vec<String> = included().into_iter().map(str::to_owned).collect();
        let own = person_folder().map(|f| added(&f.join("dictionaries")));
        for (code, _) in own.unwrap_or_default() {
            if !all.contains(&code) {
                all.push(code);
            }
        }
        all.sort();
        all.join(", ")
    }

    pub fn add_dictionary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_files(
            t("spelling.add"),
            false,
            |this, files: Vec<PathBuf>, _, cx| {
                let (Some(file), Some(folder)) = (files.first(), person_folder()) else {
                    return;
                };
                let done = add(file, &folder.join("dictionaries"));
                if let Some(languages) = this.tell(done, cx) {
                    let all: Vec<&str> = languages.iter().map(|l| l.code()).collect();
                    this.say(tw("spelling.added", &[&all.join(", ")]), cx);
                    this.load_spelling(true, cx);
                }
            },
            window,
            cx,
        );
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Every command of the editor: its key, its words and its picture. The ribbon, the menus, the keys and the settings
//! page are all made from this list.

use gpui_kit::{Action, App, Global, KeyBinding, Keystroke, OperatingSystem, SharedString};

use crate::{
    editor::{SwitchSide, SwitchSideBack},
    settings::Settings,
    texts::t,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Command {
    Confirm,
    TakeBack,
    DiscardDraft,
    Previous,
    Next,
    NextUnconfirmed,
    GoTo,
    CopySource,
    Clear,
    NextTag,
    Undo,
    Join,
    Split,
    Lock,
    FixSource,
    ShortTags,
    SidePane,
    Look,
    Ribbon,
    NewProject,
    OpenProject,
    AddDocuments,
    Export,
    ExportTo,
    ExportAll,
    CloseProject,
    Settings,
    Concordance,
    Memories,
    Pretranslate,
    Analyse,
    MarkTags,
    MatchColumn,
    Bold,
    Italic,
    Underline,
    Faces,
    Pseudo,
    NewTerm,
    QuickTerm,
    TermBases,
    Quality,
    Checks,
    Limits,
    Find,
    Replace,
    FindNext,
    Filter,
    FilterBar,
    Pick,
    Spelling,
    TrackChanges,
    ShowChanges,
    NextChange,
    Accept,
    Reject,
    AcceptSegment,
    RejectSegment,
    AcceptDocument,
    RejectDocument,
    Highlight1,
    Highlight2,
    Highlight3,
    Highlight4,
    Highlight5,
    NoHighlight,
    ExportReview,
    ImportReview,
    NewView,
    RenewView,
    Views,
    Panes,
    OtherLanguages,
    Keys,
    EditTag,
    Home,
    Library,
    Server,
    MyAssignments,
    Dashboard,
    Update,
    AskQuery,
    Queries,
    QuerySheet,
    Screenshots,
    PasteScreenshot,
    ScreenshotSetup,
    Slices,
    Actions,
    Kits,
    ExtractTerms,
    AddLqaError,
    Lqa,
    Corrections,
    Align,
    Compare,
    Progress,
    TwoVersions,
    ReplaceInTms,
    Palette,
}

/// The action that every key and menu item sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Action)]
#[action(namespace = omegaq, no_json)]
pub struct Do(pub Command);

/// Puts the match with this number (from 0) in the open segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Action)]
#[action(namespace = omegaq, no_json)]
pub struct InsertMatch(pub usize);

struct About {
    command: Command,
    /// Its name in the settings file and among the texts (`command.<name>`).
    name: &'static str,
    key: &'static str,
    icon: &'static str,
}

const fn about(
    command: Command,
    name: &'static str,
    key: &'static str,
    icon: &'static str,
) -> About {
    About {
        command,
        name,
        key,
        icon,
    }
}

const ALL: [About; 100] = [
    about(Command::Confirm, "confirm", "ctrl-enter", "circle-check"),
    about(
        Command::TakeBack,
        "take_back",
        "ctrl-shift-enter",
        "rotate-ccw",
    ),
    about(
        Command::DiscardDraft,
        "discard_draft",
        "ctrl-shift-z",
        "eraser",
    ),
    about(Command::Previous, "previous", "alt-up", "arrow-up"),
    about(Command::Next, "next", "alt-down", "arrow-down"),
    about(
        Command::NextUnconfirmed,
        "next_unconfirmed",
        "ctrl-b",
        "list-todo",
    ),
    about(Command::GoTo, "go_to", "f11", "hash"),
    about(
        Command::CopySource,
        "copy_source",
        "ctrl-shift-r",
        "copy-plus",
    ),
    about(Command::Clear, "clear", "ctrl-shift-x", "x"),
    about(Command::NextTag, "next_tag", "f9", "tag-plus"),
    about(Command::Undo, "undo", "", "undo-2"),
    about(Command::Join, "join", "ctrl-j", "merge"),
    about(Command::Split, "split", "ctrl-t", "split"),
    about(Command::Lock, "lock", "ctrl-l", "lock"),
    about(Command::FixSource, "fix_source", "f4", "pencil"),
    about(Command::ShortTags, "short_tags", "", "tag"),
    about(Command::SidePane, "side_pane", "", "panel-right"),
    about(Command::Look, "look", "", "sun-moon"),
    about(Command::Ribbon, "ribbon", "ctrl-f1", "panel-top"),
    about(Command::NewProject, "new_project", "ctrl-n", "file-plus"),
    about(
        Command::OpenProject,
        "open_project",
        "ctrl-o",
        "folder-open",
    ),
    about(Command::AddDocuments, "add_documents", "", "files"),
    about(Command::Export, "export", "ctrl-d", "file-output"),
    about(Command::ExportTo, "export_to", "ctrl-shift-s", "save"),
    about(Command::ExportAll, "export_all", "", "languages"),
    about(Command::CloseProject, "close_project", "", "folder-x"),
    about(Command::Settings, "settings", "ctrl-,", "settings"),
    about(Command::Concordance, "concordance", "ctrl-k", "text-search"),
    about(Command::Memories, "memories", "", "database"),
    about(
        Command::Pretranslate,
        "pretranslate",
        "ctrl-r",
        "wand-sparkles",
    ),
    about(Command::Analyse, "analyse", "", "chart-column"),
    about(Command::MarkTags, "mark_tags", "", "tags"),
    about(Command::MatchColumn, "match_column", "", "percent"),
    // Ctrl+B goes to the next segment that is not confirmed, as in the Java version
    about(Command::Bold, "bold", "ctrl-shift-b", "bold"),
    about(Command::Italic, "italic", "ctrl-shift-i", "italic"),
    about(Command::Underline, "underline", "ctrl-shift-u", "underline"),
    about(Command::Faces, "faces", "", "type"),
    about(Command::Pseudo, "pseudo", "", "flask-conical"),
    about(Command::NewTerm, "new_term", "ctrl-e", "book-plus"),
    about(Command::QuickTerm, "quick_term", "ctrl-g", "book-marked"),
    about(Command::TermBases, "term_bases", "", "book-a"),
    about(Command::Quality, "quality", "f8", "shield-check"),
    about(Command::Checks, "checks", "", "list-checks"),
    about(Command::Limits, "limits", "", "ruler"),
    about(Command::Find, "find", "ctrl-f", "search"),
    about(Command::Replace, "replace", "ctrl-h", "replace"),
    about(Command::FindNext, "find_next", "f3", "search-check"),
    about(Command::Filter, "filter", "ctrl-shift-f", "funnel"),
    about(Command::FilterBar, "filter_bar", "", "list-filter"),
    about(Command::Pick, "pick", "ctrl-shift-q", "list-plus"),
    about(Command::Spelling, "spelling", "", "spell-check"),
    about(Command::TrackChanges, "track_changes", "", "pencil-line"),
    about(Command::ShowChanges, "show_changes", "", "eye"),
    about(
        Command::NextChange,
        "next_change",
        "alt-shift-n",
        "skip-forward",
    ),
    about(Command::Accept, "accept", "alt-shift-a", "check"),
    about(Command::Reject, "reject", "alt-shift-r", "x"),
    about(Command::AcceptSegment, "accept_segment", "", "check-check"),
    about(Command::RejectSegment, "reject_segment", "", "list-x"),
    about(Command::AcceptDocument, "accept_document", "", "file-check"),
    about(Command::RejectDocument, "reject_document", "", "file-x"),
    // the keys of the Java version
    about(Command::Highlight1, "highlight_1", "alt-1", "highlighter"),
    about(Command::Highlight2, "highlight_2", "alt-2", "highlighter"),
    about(Command::Highlight3, "highlight_3", "alt-3", "highlighter"),
    about(Command::Highlight4, "highlight_4", "alt-4", "highlighter"),
    about(Command::Highlight5, "highlight_5", "alt-5", "highlighter"),
    about(Command::NoHighlight, "no_highlight", "alt-0", "eraser"),
    about(Command::ExportReview, "export_review", "", "file-up"),
    about(Command::ImportReview, "import_review", "", "file-down"),
    about(Command::NewView, "new_view", "", "layers-plus"),
    about(Command::RenewView, "renew_view", "", "refresh-cw"),
    about(Command::Views, "views", "", "layers"),
    about(Command::Panes, "panes", "", "layout-dashboard"),
    about(Command::OtherLanguages, "other_languages", "", "languages"),
    about(Command::Keys, "keys", "", "keyboard"),
    about(Command::EditTag, "edit_tag", "f7", "code-xml"),
    about(Command::Home, "home", "", "folder-kanban"),
    about(Command::Library, "library", "", "library"),
    about(Command::Server, "server", "", "server"),
    about(
        Command::MyAssignments,
        "my_assignments",
        "ctrl-shift-y",
        "list-todo",
    ),
    about(Command::Dashboard, "dashboard", "", "layout-list"),
    about(Command::Update, "update", "", "file-diff"),
    about(
        Command::AskQuery,
        "ask_query",
        "ctrl-shift-a",
        "message-circle-plus",
    ),
    about(Command::Queries, "queries", "", "messages-square"),
    about(Command::QuerySheet, "query_sheet", "", "table-properties"),
    about(Command::Screenshots, "screenshots", "f12", "image"),
    about(
        Command::PasteScreenshot,
        "paste_screenshot",
        "ctrl-shift-v",
        "clipboard-paste",
    ),
    about(Command::ScreenshotSetup, "screenshot_setup", "", "images"),
    about(Command::Slices, "slices", "", "rows-3"),
    about(Command::Actions, "actions", "", "zap"),
    about(Command::Progress, "progress", "", "chart-column"),
    about(Command::Kits, "kits", "", "package"),
    about(Command::ExtractTerms, "extract_terms", "", "pickaxe"),
    about(
        Command::Align,
        "align",
        "",
        "align-horizontal-justify-center",
    ),
    about(
        Command::AddLqaError,
        "add_lqa_error",
        "ctrl-shift-l",
        "flag",
    ),
    about(Command::Lqa, "lqa", "", "clipboard-check"),
    about(Command::Corrections, "corrections", "", "table-2"),
    about(Command::Compare, "compare", "", "diff"),
    about(Command::TwoVersions, "two_versions", "", "git-compare"),
    about(Command::ReplaceInTms, "replace_in_tms", "", "replace-all"),
    about(Command::Palette, "palette", "ctrl-shift-p", "command"),
];

impl Command {
    pub fn all() -> impl Iterator<Item = Self> {
        ALL.iter().map(|a| a.command)
    }

    fn about(self) -> &'static About {
        // every command is in the list: a test says so
        ALL.iter().find(|a| a.command == self).unwrap_or(&ALL[0])
    }

    pub fn name(self) -> &'static str {
        self.about().name
    }

    pub fn icon(self) -> SharedString {
        format!("icons/{}.svg", self.about().icon).into()
    }

    /// Its whole name, for menus, tips and screen readers.
    pub fn label(self) -> String {
        t(&format!("command.{}", self.name()))
    }

    /// The short one of its ribbon button.
    pub fn short(self) -> String {
        let key = format!("ribbon.{}", self.name());
        let short = t(&key);
        if short == key { self.label() } else { short }
    }

    /// Its key now, as the toolkit writes it; empty when it has none.
    pub fn key(self, settings: &Settings) -> &str {
        settings
            .keys
            .get(self.name())
            .map_or(self.about().key, String::as_str)
    }

    pub fn usual_key(self) -> &'static str {
        self.about().key
    }

    /// Its key as people write it: "Ctrl+Shift+Z".
    pub fn key_shown(self, settings: &Settings) -> String {
        shown(self.key(settings))
    }

    /// The colour it marks with, from 1.
    pub fn highlight(self) -> Option<u8> {
        match self {
            Self::Highlight1 => Some(1),
            Self::Highlight2 => Some(2),
            Self::Highlight3 => Some(3),
            Self::Highlight4 => Some(4),
            Self::Highlight5 => Some(5),
            _ => None,
        }
    }

    /// It is about the grid's segments, so it needs an open project.
    pub fn needs_project(self) -> bool {
        !matches!(
            self,
            Self::NewProject
                | Self::OpenProject
                | Self::Settings
                | Self::Look
                | Self::Ribbon
                | Self::Keys
                | Self::Library
                | Self::Server
                | Self::MyAssignments
                | Self::ReplaceInTms
                | Self::Dashboard
                | Self::Palette
        )
    }
}

/// "ctrl-shift-z" as "Ctrl+Shift+Z".
pub fn shown(key: &str) -> String {
    let mut rest = key;
    let mut out = String::new();
    for (code, name) in [
        ("ctrl-", "Ctrl+"),
        ("alt-", "Alt+"),
        ("shift-", "Shift+"),
        ("win-", "Win+"),
        ("cmd-", "Cmd+"),
        ("super-", "Super+"),
    ] {
        if let Some(r) = rest.strip_prefix(code) {
            out.push_str(name);
            rest = r;
        }
    }
    let mut letters = rest.chars();
    if let Some(first) = letters.next() {
        out.extend(first.to_uppercase());
        out.push_str(letters.as_str());
    }
    out
}

/// Whether a key may be given to a command: not a plain letter, which is for typing, nor what the text box needs.
pub fn allowed(key: &Keystroke) -> bool {
    let function =
        key.key.len() > 1 && key.key.starts_with('f') && key.key[1..].parse::<u8>().is_ok();
    let with = key.modifiers.control || key.modifiers.alt || key.modifiers.platform;
    let taken = key.modifiers.control
        && !key.modifiers.shift
        && !key.modifiers.alt
        // the last ones insert the matches
        && (matches!(key.key.as_str(), "c" | "v" | "x" | "z" | "y" | "a")
            || (key.key.len() == 1 && key.key.contains(|c: char| c.is_ascii_digit() && c != '0')));
    (function || with) && !taken
}

/// Which other command has this key.
pub fn who_has(key: &str, settings: &Settings, but: Command) -> Option<Command> {
    Command::all().find(|&c| c != but && c.key(settings) == key)
}

fn system() -> OperatingSystem {
    if cfg!(windows) {
        OperatingSystem::Windows
    } else if cfg!(target_os = "macos") {
        OperatingSystem::Mac
    } else {
        OperatingSystem::Linux
    }
}

/// A key as the settings file writes it.
pub fn written(key: &Keystroke) -> String {
    key.unparse(system())
}

/// The keys of the toolkit's own text boxes and menus, as it gave them when it started.
struct ToolkitKeys(Vec<KeyBinding>);

impl Global for ToolkitKeys {}

/// Gives the program its keys anew.
pub fn bind(settings: &Settings, cx: &mut App) {
    if !cx.has_global::<ToolkitKeys>() {
        let keys = cx.key_bindings().borrow().bindings().cloned().collect();
        cx.set_global(ToolkitKeys(keys));
    }
    cx.clear_key_bindings();
    cx.bind_keys(cx.global::<ToolkitKeys>().0.clone());
    let mut keys = Vec::new();
    for command in Command::all() {
        let key = command.key(settings);
        // the toolkit keeps the key for ever; keys change only when a person changes one
        let key: &'static str = key.to_owned().leak();
        // one that somebody spoiled in the settings file is left out
        if Keystroke::parse_with_os(key, system()).is_ok() && !key.is_empty() {
            for context in ["Editor", "Grid > Input"] {
                keys.push(KeyBinding::new(key, Do(command), Some(context)));
            }
        }
    }
    for n in 1..=9 {
        let key: &'static str = format!("ctrl-{n}").leak();
        for context in ["Editor", "Grid > Input"] {
            keys.push(KeyBinding::new(key, InsertMatch(n - 1), Some(context)));
        }
    }
    // Tab belongs to the grid: in other places it goes from one control to the next
    keys.push(KeyBinding::new("tab", SwitchSide, Some("Grid > Input")));
    keys.push(KeyBinding::new(
        "shift-tab",
        SwitchSideBack,
        Some("Grid > Input"),
    ));
    cx.bind_keys(keys);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_its_words_and_its_own_key() {
        let settings = Settings::default();
        for c in Command::all() {
            assert_eq!(c.about().command, c);
            assert!(
                !c.label().starts_with("command."),
                "no text for {}",
                c.name()
            );
            let key = c.key(&settings);
            if !key.is_empty() {
                assert_eq!(who_has(key, &settings, c), None, "{key}");
            }
        }
    }

    #[test]
    fn keys_as_people_write_them() {
        assert_eq!(shown("ctrl-shift-z"), "Ctrl+Shift+Z");
        assert_eq!(shown("f9"), "F9");
        assert_eq!(shown("ctrl-,"), "Ctrl+,");
        assert_eq!(shown(""), "");
    }

    #[test]
    fn a_key_of_ones_own() {
        let mut s = Settings::default();
        s.keys.insert("confirm".into(), "f2".into());
        s.keys.insert("next".into(), String::new());
        assert_eq!(Command::Confirm.key_shown(&s), "F2");
        assert_eq!(Command::Next.key(&s), "");
        assert_eq!(who_has("f2", &s, Command::Next), Some(Command::Confirm));
        let key = |k: &'static str| Keystroke::parse(k).unwrap();
        assert!(allowed(&key("ctrl-k")) && allowed(&key("f2")) && allowed(&key("alt-x")));
        assert!(!allowed(&key("k")) && !allowed(&key("shift-k")) && !allowed(&key("ctrl-c")));
        assert!(!allowed(&key("ctrl-1")) && allowed(&key("ctrl-0")));
    }
}

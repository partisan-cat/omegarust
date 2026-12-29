// SPDX-License-Identifier: GPL-3.0-or-later
//! The colours of the UI specification, version 2: all of them come from `data/tokens.json`, as in the Java version.

use std::{collections::HashMap, sync::LazyLock};

use gpui_kit::{
    App, Hsla, Rgba,
    component::{Theme, ThemeMode},
    rgb,
};
use omegaq_core::customer::customer;
use serde::Deserialize;

#[derive(Deserialize)]
struct Tokens {
    themes: HashMap<String, HashMap<String, String>>,
}

static TOKENS: LazyLock<Option<Tokens>> =
    LazyLock::new(|| serde_json::from_str(include_str!("../data/tokens.json")).ok());

/// The colours of one theme, by their role.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub dark: bool,
    pub app: Rgba,
    pub panel: Rgba,
    pub editor: Rgba,
    pub raised: Rgba,
    pub selected: Rgba,
    pub border: Rgba,
    pub outline: Rgba,
    pub text: Rgba,
    pub text2: Rgba,
    pub text3: Rgba,
    pub disabled: Rgba,
    pub accent: Rgba,
    pub on_accent: Rgba,
    pub success: Rgba,
    pub warning: Rgba,
    pub error: Rgba,
    pub error_text: Rgba,
    pub error_fill: Rgba,
    /// Tags are red in every theme (Guido's decision, not the specification's lavender).
    pub tag: Rgba,
    /// Whose tracked change it is.
    pub authors: [Rgba; 6],
    /// Behind highlighted text.
    pub highlights: [Rgba; 5],
}

fn colour(theme: &str, name: &str) -> Option<Rgba> {
    if let Some(own) = customer().and_then(|c| c.colour(theme, name)) {
        return Some(rgb(own));
    }
    let code = TOKENS.as_ref()?.themes.get(theme)?.get(name)?;
    let code = u32::from_str_radix(code.strip_prefix('#')?, 16).ok()?;
    Some(rgb(code))
}

impl Look {
    pub fn new(dark: bool) -> Self {
        let theme = if dark { "dark" } else { "light" };
        // a name that is not in the file would be this pink: a test looks for it
        let c = |name: &str| colour(theme, name).unwrap_or(missing());
        Self {
            dark,
            app: c("bg-app"),
            panel: c("bg-panel"),
            editor: c("bg-editor"),
            raised: c("bg-raised"),
            selected: c("bg-selected"),
            border: c("border"),
            outline: c("outline"),
            text: c("text-primary"),
            text2: c("text-secondary"),
            text3: c("text-tertiary"),
            disabled: c("text-disabled"),
            accent: c("accent"),
            on_accent: c("on-accent"),
            success: c("success"),
            warning: c("warning"),
            error: c("error"),
            error_text: c("error-text"),
            error_fill: c("error-fill"),
            tag: rgb(0xC0504D),
            authors: [
                c("author-1"),
                c("author-2"),
                c("author-3"),
                c("author-4"),
                c("author-5"),
                c("author-6"),
            ],
            highlights: [
                c("highlight-1"),
                c("highlight-2"),
                c("highlight-3"),
                c("highlight-4"),
                c("highlight-5"),
            ],
        }
    }

    /// The toolkit's own parts (text boxes, menus, scroll bars) in the same colours.
    pub fn apply(&self, cx: &mut App) {
        let mode = if self.dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        Theme::change(mode, None, cx);
        let look = *self;
        Theme::update(cx, move |t| {
            let h = |c: Rgba| Hsla::from(c);
            t.background = h(look.editor);
            t.foreground = h(look.text);
            t.caret = h(look.accent);
            t.selection = h(look.accent).alpha(0.35);
            t.border = h(look.border);
            t.input = h(look.outline);
            t.ring = h(look.accent);
            t.muted = h(look.raised);
            t.muted_foreground = h(look.text2);
            t.accent = h(look.raised);
            t.accent_foreground = h(look.text);
            t.popover = h(look.raised);
            t.popover_foreground = h(look.text);
            t.primary = h(look.accent);
            t.primary_foreground = h(look.on_accent);
            t.button_primary = h(look.accent);
            t.button_primary_hover = h(look.accent).alpha(0.85);
            t.button_primary_active = h(look.accent).alpha(0.7);
            t.button_primary_foreground = h(look.on_accent);
        });
    }
}

fn missing() -> Rgba {
    rgb(0xFF00FF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_colour_is_in_the_file() {
        for dark in [true, false] {
            let look = format!("{:?}", Look::new(dark));
            assert!(!look.contains(&format!("{:?}", missing())), "{look}");
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The colours of the UI specification, version 2 (`tokens.json` of the Java version).

use gpui_kit::{
    App, Hsla, Rgba,
    component::{Theme, ThemeMode},
    rgb,
};

#[derive(Clone, Copy)]
pub struct Look {
    pub dark: bool,
    pub panel: Rgba,
    pub editor: Rgba,
    pub raised: Rgba,
    pub selected: Rgba,
    pub border: Rgba,
    pub text: Rgba,
    pub text2: Rgba,
    pub text3: Rgba,
    pub accent: Rgba,
    pub success: Rgba,
    pub warning: Rgba,
    pub error: Rgba,
    pub error_text: Rgba,
    pub error_fill: Rgba,
    /// Tags are red in every theme.
    pub tag: Rgba,
}

impl Look {
    pub fn new(dark: bool) -> Self {
        let c = |d: u32, l: u32| rgb(if dark { d } else { l });
        Self {
            dark,
            panel: c(0x20252A, 0xE8EDEF),
            editor: c(0x292F35, 0xFAFBFB),
            raised: c(0x323941, 0xFFFFFF),
            selected: c(0x2C4547, 0xDBE9E7),
            border: c(0x39424A, 0xCBD3D7),
            text: c(0xE6EAEB, 0x162027),
            text2: c(0xAEB8BC, 0x43515A),
            text3: c(0x8E999E, 0x566570),
            accent: c(0x3CC3AF, 0x0A6D61),
            success: c(0x91E9A2, 0x395E21),
            warning: c(0xD7A431, 0x7C630D),
            error: c(0xE45F6D, 0xC01249),
            error_text: c(0xF58F94, 0xC01249),
            error_fill: c(0x43343B, 0xF5E2E4),
            tag: rgb(0xC0504D),
        }
    }

    /// The toolkit's own parts (text boxes, buttons, scroll bar) in the same colours.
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
            t.muted = h(look.raised);
            t.muted_foreground = h(look.text2);
            t.primary = h(look.accent);
            t.button_primary = h(look.accent);
            t.button_primary_hover = h(look.accent).alpha(0.85);
            t.button_primary_active = h(look.accent).alpha(0.7);
            t.button_primary_foreground = h(rgb(if look.dark { 0x0E1F1C } else { 0xFFFFFF }));
        });
    }
}

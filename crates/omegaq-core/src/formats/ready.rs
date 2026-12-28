// SPDX-License-Identifier: GPL-3.0-or-later
//! The ready-made rules of what becomes a tag, those of OmegaQ's Java version (`CommonRegexRules`). Where Java has one
//! rule for the opening tags and another for the closing ones, there is one for both here.

use super::marks::MarkKind;

/// The kinds of rules, for showing them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Placeholders,
    Markup,
    Games,
    Platforms,
    Web,
    Codes,
}

impl Group {
    pub const ALL: [Self; 6] = [
        Self::Placeholders,
        Self::Markup,
        Self::Games,
        Self::Platforms,
        Self::Web,
        Self::Codes,
    ];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Placeholders => "placeholders",
            Self::Markup => "markup",
            Self::Games => "games",
            Self::Platforms => "platforms",
            Self::Web => "web",
            Self::Codes => "codes",
        }
    }
}

/// A ready-made rule.
#[derive(Clone, Copy, Debug)]
pub struct Ready {
    pub name: &'static str,
    pub group: Group,
    /// What it finds, with two spaces between.
    pub example: &'static str,
    pub pattern: &'static str,
    pub kind: MarkKind,
    /// What it finds is hardly ever text to translate.
    pub sure: bool,
}

pub const READY: [Ready; 40] = [
    Ready {
        name: "braces",
        group: Group::Placeholders,
        example: "{0}  {name}  {count:N2}",
        pattern: r"\{[A-Za-z0-9_.:#\-]*\}",
        kind: MarkKind::Alone,
        sure: true,
    },
    Ready {
        name: "double-braces",
        group: Group::Placeholders,
        example: "{{player}}  {{ item.name }}",
        pattern: r"\{\{[^{}]*\}\}",
        kind: MarkKind::Alone,
        sure: true,
    },
    Ready {
        name: "triple-braces",
        group: Group::Placeholders,
        example: "{{{player}}}  {{{ html }}}",
        pattern: r"\{\{\{[^{}]*\}\}\}",
        kind: MarkKind::Alone,
        sure: true,
    },
    Ready {
        name: "template",
        group: Group::Placeholders,
        example: "{% if vip %}  {%- endif -%}  {# note #}",
        pattern: r"\{%.*?%\}|\{#.*?#\}",
        kind: MarkKind::Alone,
        sure: true,
    },
    Ready {
        name: "dollar",
        group: Group::Placeholders,
        example: "${user}  $count",
        pattern: r"\$\{[^{}]+\}|\$[A-Za-z_][A-Za-z0-9_]*",
        kind: MarkKind::Alone,
        sure: true,
    },
    Ready {
        name: "printf",
        group: Group::Placeholders,
        example: "%s  %d  %1$s  %.2f  %@  %%",
        // Java's rule also takes a space after the "%", and so the "% d" of "50% discount"
        pattern: r"%(\d+\$)?[-+0#]*\d*(\.\d+)?(hh|h|ll|l|L|z|j|t)?[sdifuxXoeEgGcpaA@%]",
        kind: MarkKind::Alone,
        sure: true,
    },
    Ready {
        name: "named-percent",
        group: Group::Placeholders,
        example: "%(name)s  %(count)d",
        pattern: r"%\([A-Za-z_][A-Za-z0-9_]*\)[-+0#]*\d*(\.\d+)?[sdifuxXoeEgGcr]",
        kind: MarkKind::Alone,
        sure: true,
    },
    Ready {
        name: "ruby",
        group: Group::Placeholders,
        example: "%{name}  %<count>d",
        pattern: r"%\{[A-Za-z_][A-Za-z0-9_]*\}|%<[A-Za-z_][A-Za-z0-9_]*>[-+0#]*\d*(\.\d+)?[sdifuxXoeEgGc]",
        kind: MarkKind::Alone,
        sure: true,
    },
    Ready {
        name: "numbered-percent",
        group: Group::Placeholders,
        example: "%1  %2  %L1",
        pattern: r"%L?\d{1,2}(?![\d$])",
        kind: MarkKind::Alone,
        sure: false,
    },
    Ready {
        name: "percent-names",
        group: Group::Placeholders,
        example: "%USERPROFILE%  %PLAYER_NAME%",
        pattern: "%[A-Za-z_][A-Za-z0-9_]*%",
        kind: MarkKind::Alone,
        sure: true,
    },
    Ready {
        name: "icu",
        group: Group::Placeholders,
        example: "{count, number}  {when, date, short}  {0,number,#.##}",
        pattern: r"\{\s*[A-Za-z0-9_]+\s*,\s*(?:number|date|time|ordinal|duration|spellout)\s*(?:,\s*[^{}]+)?\}",
        kind: MarkKind::Alone,
        sure: true,
    },
    Ready {
        name: "format-fields",
        group: Group::Placeholders,
        example: "{name!r}  {0:N2}  {value:>10}  {item[0]}",
        pattern: r"\{[A-Za-z0-9_.\[\]]*(?:![rsa])?(?::[^{}]*)?\}",
        kind: MarkKind::Alone,
        sure: true,
    },
    Ready {
        name: "swift",
        group: Group::Placeholders,
        example: r"\(name)  \(count)",
        pattern: r"\\\([^()\s][^()]*\)",
        kind: MarkKind::Alone,
        sure: false,
    },
    Ready {
        name: "square-capitals",
        group: Group::Placeholders,
        example: "[PLAYER_NAME]  [0]  [ITEM]",
        pattern: r"\[[A-Z0-9_]+\]",
        kind: MarkKind::Alone,
        sure: false,
    },
    Ready {
        name: "square-small",
        group: Group::Placeholders,
        example: "[player_name]  [score]  [p.name]",
        pattern: r"\[[a-z_][a-z0-9_.]*\]",
        kind: MarkKind::Alone,
        sure: false,
    },
    Ready {
        name: "double-square",
        group: Group::Placeholders,
        example: "[[player]]  [[item_name]]",
        pattern: r"\[\[[^\[\]]+\]\]",
        kind: MarkKind::Alone,
        sure: false,
    },
    Ready {
        name: "angle",
        group: Group::Placeholders,
        example: "<PLAYER>  <0>",
        pattern: "<[A-Z0-9_]+>",
        kind: MarkKind::Alone,
        sure: false,
    },
    Ready {
        name: "html",
        group: Group::Markup,
        example: r#"<b>  </b>  <br/>  <color=red>  <a href="x">  </>"#,
        // "</>" closes whatever is open in Unreal's texts; Java has it only as a rule of its own
        pattern: r"</>|</?[A-Za-z][A-Za-z0-9_:.-]*(\s*=\s*[^<>]*|\s+[^<>]*)?/?>",
        kind: MarkKind::Auto,
        sure: true,
    },
    Ready {
        name: "square",
        group: Group::Markup,
        example: "[b]  [/b]  [color=red]  [url=http://x]",
        pattern: r"\[/?[A-Za-z][A-Za-z0-9_]*(=[^\[\]]*)?\]",
        kind: MarkKind::Auto,
        sure: false,
    },
    Ready {
        name: "curly",
        group: Group::Markup,
        example: "{b}  {/b}  {color=#f00}  {size=+10}",
        pattern: r"\{/?[a-z]+(?:=[^{}]*)?\}",
        kind: MarkKind::Auto,
        sure: false,
    },
    Ready {
        // not Java's: what a game puts together itself, with a sign that the other rules for braces do not know
        name: "sign-braces",
        group: Group::Placeholders,
        example: "{+}  {≤}  {ASTRALS[2+]}  {HP*2}",
        pattern: r"\{(?=[^{}\s=:%#]*[^{}\s=:%#\w.\-/!\[\]])[^{}\s=:%#]{1,60}\}",
        kind: MarkKind::Alone,
        sure: true,
    },
    Ready {
        name: "unreal",
        group: Group::Markup,
        example: "<RichText.Bold>  <Emphasis>  </>",
        pattern: r"</>|<[A-Z][A-Za-z0-9_]*(?:\.[A-Za-z0-9_]+)*>",
        kind: MarkKind::Auto,
        sure: false,
    },
    Ready {
        name: "escaped-html",
        group: Group::Markup,
        example: "&lt;b&gt;  &lt;/i&gt;  &lt;br/&gt;",
        pattern: "&lt;/?[A-Za-z][^&<>]*?/?&gt;",
        kind: MarkKind::Alone,
        sure: true,
    },
    Ready {
        name: "entities",
        group: Group::Markup,
        example: "&amp;  &nbsp;  &#169;  &#x00A9;",
        pattern: r"&(?:[A-Za-z][A-Za-z0-9]*|#\d+|#[xX][0-9A-Fa-f]+);",
        kind: MarkKind::Alone,
        sure: false,
    },
    Ready {
        name: "rpg-maker",
        group: Group::Games,
        example: r"\C[2]  \N[1]  \V[10]  \I[64]  \{  \!",
        pattern: r"\\[A-Za-z]{1,2}\[\d+\]|\\[.|!><^{}$]",
        kind: MarkKind::Alone,
        sure: false,
    },
    Ready {
        name: "paradox",
        group: Group::Games,
        example: "$KEY$  [Root.GetName]  §Y  §!  £gold£",
        pattern: r"\$[A-Za-z0-9_|.]+\$|§[A-Za-z!]|£[A-Za-z_]+£|\[[A-Z][A-Za-z0-9_]*(?:\.[A-Za-z0-9_()']+)+\]",
        kind: MarkKind::Alone,
        sure: false,
    },
    Ready {
        name: "minecraft",
        group: Group::Games,
        example: "§a  §l  §r",
        pattern: "§[0-9a-fk-orA-FK-OR]",
        kind: MarkKind::Alone,
        sure: false,
    },
    Ready {
        name: "capital-ids",
        group: Group::Games,
        example: "UI_MAIN_MENU  ITEM_SWORD_01",
        pattern: r"\b[A-Z][A-Z0-9]*(?:_[A-Z0-9]+)+\b",
        kind: MarkKind::Alone,
        sure: false,
    },
    Ready {
        name: "stringsdict",
        group: Group::Platforms,
        example: "%#@items@  %#@count@",
        pattern: "%#@[A-Za-z0-9_]+@",
        kind: MarkKind::Alone,
        sure: true,
    },
    Ready {
        name: "android",
        group: Group::Platforms,
        example: "@string/app_name  @drawable/icon",
        pattern: "@(?:string|drawable|color|dimen|style|plurals|array|mipmap|id|raw)/[A-Za-z0-9_.]+",
        kind: MarkKind::Alone,
        sure: true,
    },
    Ready {
        name: "colours",
        group: Group::Platforms,
        example: "#FF8800  #f80  #FF8800CC",
        pattern: r"(?<![&\w])#(?:[0-9A-Fa-f]{8}|[0-9A-Fa-f]{6}|[0-9A-Fa-f]{3})\b",
        kind: MarkKind::Alone,
        sure: false,
    },
    Ready {
        name: "urls",
        group: Group::Web,
        example: "https://example.com/page?id=1  www.example.com",
        pattern: r#"(?:https?|ftp)://[^\s<>"']*[^\s<>"'.,;:!?)\]]|www\.[^\s<>"']*[^\s<>"'.,;:!?)\]]"#,
        kind: MarkKind::Alone,
        sure: false,
    },
    Ready {
        name: "emails",
        group: Group::Web,
        example: "support@example.com",
        pattern: r"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}",
        kind: MarkKind::Alone,
        sure: false,
    },
    Ready {
        name: "files",
        group: Group::Web,
        example: "save.dat  logo.png  config.json  intro.mp4",
        pattern: r"\b[\w-]+\.(?:png|jpe?g|gif|svg|webp|bmp|tga|dds|wav|mp3|ogg|flac|mp4|webm|json|xml|ini|cfg|txt|csv|dat|sav|exe|dll|pak|zip|uasset)\b",
        kind: MarkKind::Alone,
        sure: false,
    },
    Ready {
        name: "windows-paths",
        group: Group::Web,
        example: r"C:\Program Files\Game\save.dat",
        pattern: r#"[A-Za-z]:\\(?:[^\\/:*?"<>|\r\n]+\\)*[^\\/:*?"<>|\r\n\s]*"#,
        kind: MarkKind::Alone,
        sure: false,
    },
    Ready {
        name: "unix-paths",
        group: Group::Web,
        example: "/usr/local/game/config.ini  ~/saves/slot1",
        pattern: r"(?<![\w/.])(?:~|\.{1,2})?/(?:[A-Za-z0-9._-]+/)+[A-Za-z0-9._-]*",
        kind: MarkKind::Alone,
        sure: false,
    },
    Ready {
        name: "escapes",
        group: Group::Codes,
        example: r#"\n  \t  \r  \""#,
        pattern: r#"\\[nrt"'\\]"#,
        kind: MarkKind::Alone,
        sure: false,
    },
    Ready {
        name: "unicode",
        group: Group::Codes,
        example: r"\u00A9  \x41  \U0001F600",
        pattern: r"\\u[0-9A-Fa-f]{4}|\\U[0-9A-Fa-f]{8}|\\x[0-9A-Fa-f]{2}",
        kind: MarkKind::Alone,
        sure: false,
    },
    Ready {
        name: "shortcuts",
        group: Group::Codes,
        example: "Ctrl+S  Alt+F4  Shift+Ctrl+Z",
        pattern: r"\b(?:(?:Ctrl|Alt|Shift|Cmd|Win|Meta)\+)+(?:F\d{1,2}|[A-Z0-9]|Tab|Esc|Enter|Space|Del)\b",
        kind: MarkKind::Alone,
        sure: false,
    },
    Ready {
        name: "versions",
        group: Group::Codes,
        example: "v1.2.3  1.0.0-beta",
        pattern: r"\bv?\d+\.\d+(\.\d+)+(-[A-Za-z0-9]+)?\b",
        kind: MarkKind::Alone,
        sure: false,
    },
];

/// Java's rules for one half of the pairs: the pattern, its names there and here, and the rule for both halves.
pub(super) const HALVES: [(&str, &str, &str); 6] = [
    (
        r"\[[A-Za-z][A-Za-z0-9_]*(=[^\[\]]*)?\]",
        "square-open",
        "square",
    ),
    (r"\[/[A-Za-z][A-Za-z0-9_]*\]", "square-close", "square"),
    (r"\{[a-z]+(?:=[^{}]*)?\}", "curly-open", "curly"),
    (r"\{/[a-z]+\}", "curly-close", "curly"),
    (
        r"<[A-Z][A-Za-z0-9_]*(?:\.[A-Za-z0-9_]+)*>",
        "unreal",
        "unreal",
    ),
    ("</>", "unreal-end", "unreal"),
];

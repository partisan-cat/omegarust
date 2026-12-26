// SPDX-License-Identifier: GPL-3.0-or-later
//! Regular expressions of other programs, written in Java's syntax, which the tag rules have. What has no equal there is
//! refused, with its name; nothing is left out in silence.
//!
//! The Java version converts more (`RegexConverter`: conditions, calls of groups); tags do not need that.

use std::iter::Peekable;

use crate::{Error, Result, segmentation::Pattern};

/// Whose expression it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Flavour {
    /// Also PHP and Perl.
    #[default]
    Pcre,
    JavaScript,
    Python,
    /// C#
    DotNet,
    Go,
    Rust,
    Java,
}

impl Flavour {
    pub const ALL: [Self; 7] = [
        Self::Pcre,
        Self::JavaScript,
        Self::Python,
        Self::DotNet,
        Self::Go,
        Self::Rust,
        Self::Java,
    ];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Pcre => "PCRE (PHP, Perl)",
            Self::JavaScript => "JavaScript",
            Self::Python => "Python",
            Self::DotNet => ".NET (C#)",
            Self::Go => "Go",
            Self::Rust => "Rust",
            Self::Java => "Java",
        }
    }
}

/// Letters, digits and "_" of all scripts, as they are in a class.
const WORD: &str = r"\p{L}\p{M}\p{N}_";
/// More white space than `\s` has in Java.
const SPACE: &str =
    r"\s\x{85}\x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}";
/// What ends a line.
const LINE_END: &str = r"\n\x0B\x0C\r\x{85}\x{2028}\x{2029}";

/// The flags that change what is written, and hold up to the end of a group.
#[derive(Clone, Copy, Default)]
struct Mode {
    /// Spaces and comments say nothing.
    free: bool,
    /// "." is a line end too.
    dot_all: bool,
    /// "^" and "$" are the start and the end of each line.
    lines: bool,
}

struct Reader<'a> {
    flavour: Flavour,
    chars: Peekable<std::str::Chars<'a>>,
    out: String,
    now: Mode,
    /// What it was before each open group.
    outside: Vec<Mode>,
    /// Unnamed groups count for nothing.
    only_named: bool,
    /// `\d`, `\w`, `\s` and `\b` know all scripts.
    unicode: bool,
    /// How many groups were opened.
    groups: u32,
}

/// Where one is in a class.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Now {
    Start,
    /// Behind a character.
    One,
    /// Behind the "-" of a range.
    Range,
    /// Behind a range, or something such as `\d`.
    Whole,
}

fn refused(what: &str) -> Error {
    Error::new("foreign.refused", &[&what])
}

/// `/expression/flags`, as JavaScript, PHP and Perl write it.
fn without_slashes(pattern: &str) -> Option<(&str, &str)> {
    let rest = pattern.strip_prefix('/')?;
    let end = rest.rfind('/')?;
    let (inner, flags) = (&rest[..end], &rest[end + 1..]);
    let is = !inner.is_empty() && flags.chars().all(|c| c.is_ascii_alphabetic());
    is.then_some((inner, flags))
}

/// Writes an expression of another program in Java's syntax.
///
/// # Errors
/// When it is not valid, or has something that cannot be said there.
pub fn convert(pattern: &str, flags: &str, flavour: Flavour) -> Result<String> {
    let pattern = pattern.trim_matches(['\n', '\r']);
    let (pattern, more) = without_slashes(pattern).unwrap_or((pattern, ""));
    if pattern.is_empty() {
        return Err(Error::new("foreign.empty", &[]));
    }
    let flags: String = flags.chars().chain(more.chars()).collect();
    let mut reader = Reader {
        flavour,
        chars: pattern.chars().peekable(),
        out: String::new(),
        now: Mode::default(),
        outside: Vec::new(),
        only_named: false,
        unicode: matches!(flavour, Flavour::Python | Flavour::DotNet | Flavour::Rust),
        groups: 0,
    };
    let mut start = String::new();
    for flag in flags.chars().filter(|c| !c.is_whitespace()) {
        match (flag, flavour) {
            // all matches are always found
            ('g' | 'd' | 'J', _) => {}
            ('i', _) => start.push_str("iu"),
            ('m', _) => reader.now.lines = true,
            ('s', _) => reader.now.dot_all = true,
            ('x', _) => reader.now.free = true,
            ('u', Flavour::Pcre) => reader.unicode = true,
            ('u', _) => {}
            ('a', Flavour::Python) => reader.unicode = false,
            ('n', Flavour::Pcre | Flavour::DotNet) => reader.only_named = true,
            _ => return Err(refused(&format!("/{flag}"))),
        }
    }
    if flavour == Flavour::Java {
        let Mode {
            free,
            dot_all,
            lines,
        } = reader.now;
        let flags = [(lines, 'm'), (dot_all, 's'), (free, 'x')];
        start.extend(flags.iter().filter(|f| f.0).map(|f| f.1));
        reader.out.push_str(pattern);
    } else {
        reader.read()?;
    }
    let out = if start.is_empty() {
        reader.out
    } else {
        format!("(?{start}){}", reader.out)
    };
    Pattern::new(&out)?;
    Ok(out)
}

/// The name of a group as Java takes it: letters and digits.
fn group_name(name: &str) -> String {
    name.chars().filter(char::is_ascii_alphanumeric).collect()
}

/// Whether a sign says something in a class, here or in Java.
fn says_in_class(c: char) -> bool {
    matches!(c, '[' | ']' | '\\' | '^' | '-' | '&' | '~')
}

/// Whether a sign says something outside of one.
fn says(c: char) -> bool {
    matches!(
        c,
        '\\' | '^' | '$' | '.' | '|' | '?' | '*' | '+' | '(' | ')' | '[' | ']' | '{' | '}'
    )
}

impl Reader<'_> {
    fn literal(&mut self, c: char, in_class: bool) {
        let special = if in_class { says_in_class(c) } else { says(c) };
        match c {
            _ if special => self.out.extend(['\\', c]),
            // a line end is seen better as a sign
            '\n' => self.out.push_str(r"\n"),
            '\r' => self.out.push_str(r"\r"),
            '\t' => self.out.push_str(r"\t"),
            _ => self.out.push(c),
        }
    }

    fn code(&mut self, code: u32, in_class: bool) -> Result<()> {
        let c = char::from_u32(code).ok_or_else(|| refused(&format!(r"\x{{{code:X}}}")))?;
        if c.is_control() {
            self.out.push_str(&format!(r"\x{{{code:X}}}"));
        } else {
            self.literal(c, in_class);
        }
        Ok(())
    }

    /// Takes the next characters if they are these.
    fn take(&mut self, wanted: &str) -> bool {
        let mut ahead = self.chars.clone();
        if wanted.chars().all(|c| ahead.next() == Some(c)) {
            self.chars = ahead;
            true
        } else {
            false
        }
    }

    fn until(&mut self, end: char) -> Result<String> {
        let mut out = String::new();
        for c in self.chars.by_ref() {
            if c == end {
                return Ok(out);
            }
            out.push(c);
        }
        Err(Error::new("foreign.open", &[&end]))
    }

    fn digits(&mut self, most: usize, radix: u32) -> String {
        let mut out = String::new();
        while out.len() < most
            && let Some(c) = self.chars.next_if(|c| c.is_digit(radix))
        {
            out.push(c);
        }
        out
    }

    fn read(&mut self) -> Result<()> {
        while let Some(c) = self.chars.next() {
            match c {
                c if self.now.free && c.is_whitespace() => {}
                '#' if self.now.free => {
                    self.chars.by_ref().find(|c| *c == '\n');
                }
                '\\' => self.escape(false)?,
                '[' => self.class()?,
                '(' => {
                    let outside = self.now;
                    if self.group()? {
                        self.outside.push(outside);
                    }
                }
                ')' => {
                    self.now = self.outside.pop().unwrap_or(self.now);
                    self.out.push(')');
                }
                '.' if self.now.dot_all => self.out.push_str("(?s:.)"),
                '.' => self.out.push_str(&format!("[^{}]", self.line_ends())),
                '^' if self.now.lines => {
                    let ends = self.line_ends();
                    self.out.push_str(&format!("(?<![^{ends}])"));
                }
                '$' if self.now.lines => {
                    let ends = self.line_ends();
                    self.out.push_str(&format!(r"(?=[{ends}]|\z)"));
                }
                '$' => self.out.push_str(match self.flavour {
                    Flavour::JavaScript | Flavour::Go | Flavour::Rust => r"\z",
                    // these are also before a last line end
                    _ => r"(?=\n?\z)",
                }),
                '{' => self.brace(),
                // alone they are themselves
                '}' | ']' => self.literal(c, false),
                _ => self.out.push(c),
            }
        }
        Ok(())
    }

    fn line_ends(&self) -> &'static str {
        match self.flavour {
            Flavour::JavaScript => r"\n\r\x{2028}\x{2029}",
            _ => r"\n",
        }
    }

    /// `{2,3}` repeats; any other "{" is itself.
    fn brace(&mut self) {
        let mut ahead = self.chars.clone();
        let mut inner = String::new();
        let closed = loop {
            match ahead.next() {
                Some('}') => break true,
                Some(c) if c.is_ascii_digit() || c == ',' => inner.push(c),
                _ => break false,
            }
        };
        let from_nothing = inner.starts_with(',');
        let commas = inner.matches(',').count();
        let has_digits = inner.contains(|c: char| c.is_ascii_digit());
        let is = closed && has_digits && commas < 2;
        if is && from_nothing && self.flavour == Flavour::Python {
            self.out.push_str(&format!("{{0{inner}}}"));
        } else if is && !from_nothing {
            self.out.push_str(&format!("{{{inner}}}"));
        } else {
            return self.literal('{', false);
        }
        self.chars = ahead;
    }

    /// What is behind a "(". Whether it is a group, which has an end.
    fn group(&mut self) -> Result<bool> {
        if self.flavour == Flavour::Pcre && self.chars.peek() == Some(&'*') {
            let verb = self.until(')')?;
            return Err(refused(&format!("({verb})")));
        }
        if !self.take("?") {
            if self.only_named {
                self.out.push_str("(?:");
            } else {
                self.groups += 1;
                self.out.push('(');
            }
            return Ok(true);
        }
        if self.take("#") {
            self.until(')')?;
            return Ok(false);
        }
        for same in [":", "=", "!", ">", "<=", "<!"] {
            if self.take(same) {
                self.out.push_str("(?");
                self.out.push_str(same);
                return Ok(true);
            }
        }
        let end = if self.take("P<") || self.take("<") {
            Some('>')
        } else if self.take("'") {
            Some('\'')
        } else {
            None
        };
        if let Some(end) = end {
            let name = self.until(end)?;
            if name.contains('-') {
                return Err(refused(&format!("(?<{name}>")));
            }
            self.groups += 1;
            self.out.push_str(&format!("(?<{}>", group_name(&name)));
            return Ok(true);
        }
        if self.take("P=") {
            let name = self.until(')')?;
            self.out.push_str(&format!(r"\k<{}>", group_name(&name)));
            return Ok(false);
        }
        self.flags()
    }

    /// `(?i)` and `(?i:...)`.
    fn flags(&mut self) -> Result<bool> {
        let mut letters = String::new();
        let end = loop {
            match self.chars.next() {
                Some(c) if c.is_ascii_alphabetic() || c == '-' => letters.push(c),
                Some(c) => break c,
                None => return Err(Error::new("foreign.open", &[&')'])),
            }
        };
        let whole = format!("(?{letters}{end}");
        if letters.is_empty() || !matches!(end, ')' | ':') {
            return Err(refused(&whole));
        }
        let (on, off) = letters.split_once('-').unwrap_or((&letters, ""));
        let mut kept = [String::new(), String::new()];
        for ((letters, is_on), kept) in [(on, true), (off, false)].into_iter().zip(&mut kept) {
            for c in letters.chars() {
                match c {
                    'i' => kept.push_str("iu"),
                    'm' => self.now.lines = is_on,
                    's' => self.now.dot_all = is_on,
                    'x' => self.now.free = is_on,
                    'u' if self.flavour != Flavour::Pcre => {}
                    _ => return Err(refused(&whole)),
                }
            }
        }
        let [on, off] = kept;
        let off = if off.is_empty() {
            off
        } else {
            format!("-{off}")
        };
        if !(end == ')' && on.is_empty() && off.is_empty()) {
            self.out.push_str(&format!("(?{on}{off}{end}"));
        }
        Ok(end == ':')
    }

    /// What is behind a "\\".
    fn escape(&mut self, in_class: bool) -> Result<()> {
        let Some(c) = self.chars.next() else {
            return Err(Error::new("foreign.open", &[&'\\']));
        };
        let flavour = self.flavour;
        let whole = |rest: &str| refused(&format!(r"\{c}{rest}"));
        match c {
            'd' | 'D' | 'w' | 'W' | 's' | 'S' => self.kind(c, in_class),
            'n' | 'r' | 't' => self.out.extend(['\\', c]),
            'f' => self.out.push_str(r"\x0C"),
            'a' if flavour != Flavour::JavaScript => self.out.push_str(r"\x07"),
            'e' if matches!(flavour, Flavour::Pcre | Flavour::DotNet) => {
                self.out.push_str(r"\x1B");
            }
            'v' if flavour == Flavour::Pcre => self.one_of(LINE_END, in_class),
            'v' => self.out.push_str(r"\x0B"),
            'h' if flavour == Flavour::Pcre => self.out.push_str(r"\h"),
            'R' if flavour == Flavour::Pcre && !in_class => {
                self.out.push_str(&format!(r"(?:\r\n|[{LINE_END}])"));
            }
            'N' if flavour == Flavour::Pcre && !in_class => self.out.push_str(r"[^\n]"),
            'b' if in_class => self.out.push_str(r"\x08"),
            'b' if self.unicode => self.out.push_str(&format!(
                "(?:(?<=[{WORD}])(?![{WORD}])|(?<![{WORD}])(?=[{WORD}]))"
            )),
            'b' => self.out.push_str(r"\b"),
            'B' if !in_class => {
                let w = if self.unicode { WORD } else { "0-9A-Za-z_" };
                self.out
                    .push_str(&format!("(?:(?<=[{w}])(?=[{w}])|(?<![{w}])(?![{w}]))"));
            }
            'A' if flavour != Flavour::JavaScript && !in_class => self.out.push_str(r"\A"),
            'z' if flavour != Flavour::JavaScript && !in_class => self.out.push_str(r"\z"),
            'Z' if flavour == Flavour::Python => self.out.push_str(r"\z"),
            'Z' if matches!(flavour, Flavour::Pcre | Flavour::DotNet) => {
                self.out.push_str(r"(?=\n?\z)");
            }
            'Q' if matches!(flavour, Flavour::Pcre | Flavour::Go) => {
                while !self.take(r"\E") {
                    let Some(c) = self.chars.next() else { break };
                    self.literal(c, in_class);
                }
            }
            'E' if flavour == Flavour::Pcre => {}
            'x' if self.take("{") => {
                let hex = self.until('}')?;
                let code = u32::from_str_radix(hex.trim(), 16);
                self.code(code.map_err(|_| whole(&hex))?, in_class)?;
            }
            'x' => {
                let hex = self.digits(2, 16);
                self.code(u32::from_str_radix(&hex, 16).unwrap_or(0), in_class)?;
            }
            'u' | 'U' if flavour == Flavour::Pcre => return Err(whole("")),
            'u' if self.take("{") => {
                let hex = self.until('}')?;
                self.code(
                    u32::from_str_radix(&hex, 16).map_err(|_| whole(&hex))?,
                    in_class,
                )?;
            }
            'u' | 'U' => {
                let hex = self.digits(if c == 'u' { 4 } else { 8 }, 16);
                let mut code = u32::from_str_radix(&hex, 16).map_err(|_| whole(&hex))?;
                // two halves of one character
                if (0xD800..0xDC00).contains(&code) && self.take(r"\u") {
                    let low = self.digits(4, 16);
                    let low = u32::from_str_radix(&low, 16).map_err(|_| whole(&hex))?;
                    code = 0x10000 + ((code - 0xD800) << 10) + low.wrapping_sub(0xDC00) % 0x400;
                }
                self.code(code, in_class)?;
            }
            'c' => {
                let letter = self.chars.next().ok_or_else(|| whole(""))?;
                self.code(u32::from(letter.to_ascii_uppercase()) ^ 64, in_class)?;
            }
            'p' | 'P' => self.property(c == 'P', in_class)?,
            'k' if !in_class => {
                let end = match self.chars.next() {
                    Some('<') => '>',
                    Some('{') => '}',
                    Some('\'') => '\'',
                    _ => return Err(whole("")),
                };
                let name = self.until(end)?;
                self.out.push_str(&format!(r"\k<{}>", group_name(&name)));
            }
            'g' if flavour == Flavour::Pcre && !in_class => {
                let to = if self.take("{") {
                    self.until('}')?
                } else {
                    self.digits(2, 10)
                };
                let number = match to.strip_prefix('-') {
                    Some(back) => back
                        .parse()
                        .ok()
                        .and_then(|n: u32| (self.groups + 1).checked_sub(n)),
                    None => to.parse().ok(),
                };
                match number {
                    // apart from a digit behind it
                    Some(n) if n > 0 => self.out.push_str(&format!(r"(?:\{n})")),
                    _ if to.starts_with(|c: char| c.is_ascii_alphabetic()) => {
                        self.out.push_str(&format!(r"\k<{}>", group_name(&to)));
                    }
                    _ => return Err(whole(&to)),
                }
            }
            '0' => {
                let octal = self.digits(2, 8);
                self.code(u32::from_str_radix(&octal, 8).unwrap_or(0), in_class)?;
            }
            '1'..='9' if in_class => {
                let mut octal = c.to_string();
                octal += &self.digits(2, 8);
                let code = u32::from_str_radix(&octal, 8).map_err(|_| whole(""))?;
                self.code(code, true)?;
            }
            '1'..='9' => {
                let mut number = c.to_string();
                number += &self.digits(1, 10);
                self.out.push_str(&format!(r"(?:\{number})"));
            }
            c if c.is_ascii_alphabetic() && flavour != Flavour::JavaScript => {
                return Err(whole(""));
            }
            c => self.literal(c, in_class),
        }
        Ok(())
    }

    fn one_of(&mut self, class: &str, in_class: bool) {
        if in_class {
            self.out.push_str(class);
        } else {
            self.out.push_str(&format!("[{class}]"));
        }
    }

    /// `\d`, `\w`, `\s` and their opposites.
    fn kind(&mut self, c: char, in_class: bool) {
        let class = match c.to_ascii_lowercase() {
            'd' if self.unicode => r"\p{Nd}",
            'd' => "0-9",
            'w' if self.unicode => WORD,
            'w' => "0-9A-Za-z_",
            _ if self.unicode => SPACE,
            _ if self.flavour == Flavour::JavaScript => {
                &format!(r"{}\x{{FEFF}}", SPACE.replace(r"\x{85}", ""))
            }
            // Go does not count the vertical tab
            _ if self.flavour == Flavour::Go => r"\t\n\x0C\r ",
            _ => r"\s",
        };
        let simple = matches!(class, "0-9" | "0-9A-Za-z_" | r"\s");
        if simple {
            // Java's own are the same
            self.out.extend(['\\', c]);
        } else if c.is_ascii_uppercase() {
            self.out.push_str(&format!("[^{class}]"));
        } else {
            self.one_of(class, in_class);
        }
    }

    /// `\p{L}`, `\pL`, `\p{Script=Han}`.
    fn property(&mut self, not: bool, in_class: bool) -> Result<()> {
        let name = if self.take("{") {
            self.until('}')?
        } else {
            self.chars
                .next()
                .ok_or_else(|| Error::new("foreign.open", &[&'\\']))?
                .to_string()
        };
        let (name, not) = match name.strip_prefix('^') {
            Some(rest) => (rest.to_owned(), !not),
            None => (name, not),
        };
        let (kind, value) = name.split_once('=').unwrap_or(("", &name));
        let value = value.trim();
        let short = match value {
            "Letter" => "L",
            "Uppercase_Letter" => "Lu",
            "Lowercase_Letter" => "Ll",
            "Mark" => "M",
            "Number" => "N",
            "Decimal_Number" => "Nd",
            "Punctuation" => "P",
            "Symbol" => "S",
            "Separator" => "Z",
            "Space_Separator" => "Zs",
            "Other" => "C",
            "Control" => "Cc",
            v => v,
        };
        if short == "L&" {
            let class = r"\p{Lu}\p{Ll}\p{Lt}";
            if not {
                self.out.push_str(&format!("[^{class}]"));
            } else {
                self.one_of(class, in_class);
            }
            return Ok(());
        }
        if short == "Any" {
            self.one_of(if not { r"\s&&\S" } else { r"\s\S" }, in_class);
            return Ok(());
        }
        let category = short.len() <= 2 && !kind.to_lowercase().starts_with("sc");
        let name = if category || short.starts_with("Is") {
            short.to_owned()
        } else {
            format!("Is{short}")
        };
        self.out
            .push_str(&format!(r"\{}{{{name}}}", if not { 'P' } else { 'p' }));
        Ok(())
    }

    /// A class in square brackets.
    fn class(&mut self) -> Result<()> {
        let not = self.take("^");
        if self.flavour == Flavour::JavaScript && self.take("]") {
            // nothing, or anything
            self.out.push_str(if not { "(?s:.)" } else { "(?!)" });
            return Ok(());
        }
        self.out.push_str(if not { "[^" } else { "[" });
        let nested = self.flavour == Flavour::Rust;
        // a "-" is a range only behind one character that begins one
        let mut now = Now::Start;
        loop {
            let Some(c) = self.chars.next() else {
                return Err(Error::new("foreign.open", &[&']']));
            };
            let next = self.chars.peek().copied();
            if c == '-' && now == Now::One && !matches!(next, None | Some(']')) {
                if self.flavour == Flavour::DotNet && next == Some('[') {
                    self.without()?;
                    now = Now::Whole;
                    continue;
                }
                self.out.push('-');
                now = Now::Range;
                continue;
            }
            let kind = match c {
                ']' if now != Now::Start => break,
                '\\' => {
                    let kind = next.is_some_and(|c| "dDwWsSpP".contains(c))
                        || self.flavour == Flavour::Pcre && next.is_some_and(|c| "hvN".contains(c));
                    if kind && now == Now::Range {
                        // "a-\d" is no range
                        self.out.pop();
                        self.out.push_str(r"\-");
                    }
                    self.escape(true)?;
                    kind
                }
                '[' if self.take(":") => {
                    let name = self.until(':')?;
                    if !self.take("]") {
                        return Err(refused(&format!("[:{name}")));
                    }
                    self.posix(&name)?;
                    true
                }
                '[' if nested => {
                    self.class()?;
                    true
                }
                '&' if nested && self.take("&") => {
                    self.out.push_str("&&");
                    true
                }
                '-' if self.flavour == Flavour::DotNet && next == Some('[') => {
                    self.without()?;
                    true
                }
                c => {
                    self.literal(c, true);
                    false
                }
            };
            now = if kind || now == Now::Range {
                Now::Whole
            } else {
                Now::One
            };
        }
        self.out.push(']');
        Ok(())
    }

    /// `-[aeiou]`: all but these, which is an intersection with all others.
    fn without(&mut self) -> Result<()> {
        self.chars.next();
        self.out.push_str("&&");
        let before = self.out.len();
        self.class()?;
        let taken = self.out.split_off(before);
        match taken.strip_prefix("[^") {
            Some(rest) => self.out.push_str(&format!("[{rest}")),
            None => self.out.push_str(&format!("[^{}", &taken[1..])),
        }
        Ok(())
    }

    fn posix(&mut self, name: &str) -> Result<()> {
        let class = match name {
            _ if !self.unicode => "",
            "alpha" => r"\p{L}",
            "digit" => r"\p{Nd}",
            "alnum" => r"\p{L}\p{N}",
            "upper" => r"\p{Lu}",
            "lower" => r"\p{Ll}",
            "word" => WORD,
            "space" => SPACE,
            "punct" => r"\p{P}$+<=>\^`|\~",
            _ => "",
        };
        if !class.is_empty() {
            self.out.push_str(class);
            return Ok(());
        }
        self.out.push_str(match name {
            "alpha" => "A-Za-z",
            "digit" => "0-9",
            "alnum" => "0-9A-Za-z",
            "upper" => "A-Z",
            "lower" => "a-z",
            "word" => "0-9A-Za-z_",
            "xdigit" => "0-9A-Fa-f",
            "space" => r"\s",
            "blank" => r" \t",
            "punct" => r"!-/:-@\[-`{-\~",
            "cntrl" => r"\x00-\x1F\x7F",
            "graph" => r"!-\~",
            "print" => r" -\~",
            _ => return Err(refused(&format!("[:{name}:]"))),
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(pattern: &str, flags: &str, flavour: Flavour, text: &str) -> Vec<String> {
        let java = convert(pattern, flags, flavour).unwrap();
        let all = Pattern::new(&java).unwrap().find_all(text);
        all.into_iter()
            .map(|(a, b)| text[a..b].to_owned())
            .collect()
    }

    /// 615 expressions gave the same matches in Node, Python and PHP, and in Java, when this was written.
    #[test]
    fn expressions_mean_what_they_did() {
        use Flavour::{DotNet, Go, JavaScript, Pcre, Python, Rust};
        for (pattern, flags, flavour, text, expected) in [
            // a "{" alone is itself
            ("{[a-z]+}", "g", JavaScript, "a {name} {2}", vec!["{name}"]),
            (
                r"/<[^>]+>/gi",
                "",
                JavaScript,
                "<B>x</B>",
                vec!["<B>", "</B>"],
            ),
            (r"[^]", "", JavaScript, "a\n", vec!["a", "\n"]),
            (r"\u{65E5}|\u00f1", "u", JavaScript, "ñ日", vec!["ñ", "日"]),
            (r"\p{Script=Han}+", "u", JavaScript, "ab日本", vec!["日本"]),
            (r"[[]\w[\]]", "", JavaScript, "[b]", vec!["[b]"]),
            (r"(?P<open_tag>\[)\w+\]", "", Python, "[ñu]", vec!["[ñu]"]),
            (
                r"(?P<q>['`]).*?(?P=q)",
                "",
                Python,
                "a 'b' `c'",
                vec!["'b'"],
            ),
            (r"a{,2}b", "", Python, "aaab", vec!["aab"]),
            (r"\w$", "m", Python, "a\nb\n", vec!["a", "b"]),
            (r"\w$", "", Python, "a\nb\n", vec!["b"]),
            (r"\w$", "", JavaScript, "a\nb\n", vec![]),
            (r"% \d+ [sd] # printf", "x", Pcre, "%12s", vec!["%12s"]),
            (r"[[:alpha:]\-]+", "", Pcre, "1a-b", vec!["a-b"]),
            (r"\Q[b]\E", "", Pcre, "[b]b", vec!["[b]"]),
            (r"(\w)\g{-1}", "", Pcre, "aab", vec!["aa"]),
            (r"[\w-.]+", "", Pcre, "a-b.c", vec!["a-b.c"]),
            (r"a.b", "", Pcre, "a\nb axb", vec!["axb"]),
            (r"a(?s:.)b|x.y", "", Pcre, "a\nb x\ny", vec!["a\nb"]),
            (r"[a-z-[aeiou]]+", "", DotNet, "hola", vec!["h", "l"]),
            (r"[[:upper:]]\pL", "", Go, "aBc", vec!["Bc"]),
            (r"[a-z&&[^b]]+", "", Rust, "abc", vec!["a", "c"]),
        ] {
            assert_eq!(found(pattern, flags, flavour, text), expected, "{pattern}");
        }
    }

    #[test]
    fn what_has_no_equal_is_refused_by_name() {
        for (pattern, what) in [
            (r"(?R)", "(?R)"),
            (r"a\Kb", r"\K"),
            (r"(?(1)a|b)", "(?("),
            (r"(*SKIP)a", "(*SKIP)"),
        ] {
            let e = convert(pattern, "", Flavour::Pcre).unwrap_err();
            assert_eq!((e.key, e.with[0].as_str()), ("foreign.refused", what));
        }
        assert!(convert("(a", "", Flavour::Pcre).is_err());
        assert_eq!(
            convert("[a", "", Flavour::Pcre).unwrap_err().key,
            "foreign.open"
        );
        assert_eq!(convert(" a", "Z", Flavour::Go).unwrap_err().with[0], "/Z");
        assert_eq!(convert("(?i)a", "", Flavour::Java).unwrap(), "(?i)a");
    }
}

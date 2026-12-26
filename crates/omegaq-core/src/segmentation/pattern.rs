// SPDX-License-Identifier: GPL-3.0-or-later
//! Regular expressions written for Java, as the sentence rules are (and every rule of the Java version).

use crate::{Error, Result};

/// A compiled pattern. The quick engine is used when it can; it has no look-around.
#[derive(Debug)]
pub enum Pattern {
    Quick(regex::Regex),
    Full(Box<fancy_regex::Regex>),
}

impl Pattern {
    /// # Errors
    /// When the pattern is not a valid one.
    pub fn new(java: &str) -> Result<Self> {
        // the rules say that "." matches line ends too
        let pattern = format!("(?s){}", translate(java));
        if let Ok(r) = regex::Regex::new(&pattern) {
            return Ok(Self::Quick(r));
        }
        // the full engine does not take ASCII's word ends, but those two sides of one
        let pattern = pattern.replace(
            WORD_END,
            "(?:(?<=[0-9A-Za-z_])(?![0-9A-Za-z_])|(?<![0-9A-Za-z_])(?=[0-9A-Za-z_]))",
        );
        fancy_regex::RegexBuilder::new(&pattern)
            // a pattern that would run for ever stops
            .backtrack_limit(200_000)
            .build()
            .map(|r| Self::Full(Box::new(r)))
            .map_err(|e| Error::new("pattern.wrong", &[&java, &e]))
    }

    /// Where the matches start and end, with the groups of each: the first one is the whole.
    #[must_use]
    pub fn find_groups(&self, text: &str) -> Vec<Vec<Option<(usize, usize)>>> {
        match self {
            Self::Quick(r) => r
                .captures_iter(text)
                .map(|c| c.iter().map(|m| m.map(|m| (m.start(), m.end()))).collect())
                .collect(),
            Self::Full(r) => r
                .captures_iter(text)
                .map_while(|c| {
                    let c = c.ok()?;
                    Some(c.iter().map(|m| m.map(|m| (m.start(), m.end()))).collect())
                })
                .collect(),
        }
    }

    /// How many groups it has, without the whole.
    #[must_use]
    pub fn groups(&self) -> usize {
        match self {
            Self::Quick(r) => r.captures_len() - 1,
            Self::Full(r) => r.captures_len() - 1,
        }
    }

    /// Where the matches start and end, one after the other.
    #[must_use]
    pub fn find_all(&self, text: &str) -> Vec<(usize, usize)> {
        match self {
            Self::Quick(r) => r.find_iter(text).map(|m| (m.start(), m.end())).collect(),
            Self::Full(r) => r
                .find_iter(text)
                .map_while(|m| m.ok().map(|m| (m.start(), m.end())))
                .collect(),
        }
    }
}

/// Java's syntax in the words of the Rust engines. In Java `\s`, `\d`, `\w` and `\b` know only ASCII.
fn translate(java: &str) -> String {
    let mut out = String::with_capacity(java.len() + 8);
    let mut depth = 0u32;
    let mut chars = java.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '[' => {
                depth += 1;
                out.push(c);
                if chars.peek() == Some(&'^') {
                    out.extend(chars.next());
                }
                // a "]" first is itself
                if chars.peek() == Some(&']') {
                    chars.next();
                    out.push_str("\\]");
                }
            }
            ']' => {
                depth = depth.saturating_sub(1);
                out.push(c);
            }
            '\\' => match chars.next() {
                Some('s') if depth > 0 => out.push_str(r"\t\n\x0B\x0C\r\x20"),
                Some('s') => out.push_str(r"[\t\n\x0B\x0C\r\x20]"),
                Some('S') => out.push_str(r"[^\t\n\x0B\x0C\r\x20]"),
                Some('d') if depth > 0 => out.push_str("0-9"),
                Some('d') => out.push_str("[0-9]"),
                Some('D') => out.push_str("[^0-9]"),
                Some('w') if depth > 0 => out.push_str("0-9A-Za-z_"),
                Some('w') => out.push_str("[0-9A-Za-z_]"),
                Some('W') => out.push_str("[^0-9A-Za-z_]"),
                Some('b') if depth == 0 => out.push_str(WORD_END),
                Some('h') if depth > 0 => out.push_str(BLANKS),
                Some('h') => {
                    out.push('[');
                    out.push_str(BLANKS);
                    out.push(']');
                }
                Some('u') => {
                    let hex: String = std::iter::from_fn(|| chars.next_if(char::is_ascii_hexdigit))
                        .take(4)
                        .collect();
                    out.push_str(r"\x{");
                    out.push_str(&hex);
                    out.push('}');
                }
                Some('Q') => {
                    let mut quoted = String::new();
                    for q in chars.by_ref() {
                        quoted.push(q);
                        if quoted.ends_with("\\E") {
                            quoted.truncate(quoted.len() - 2);
                            break;
                        }
                    }
                    out.push_str(&regex::escape(&quoted));
                }
                Some(p @ ('p' | 'P')) if chars.peek() == Some(&'{') => {
                    out.push('\\');
                    out.push(p);
                    let name: String = chars.by_ref().take_while(|&c| c != '}').skip(1).collect();
                    out.push('{');
                    out.push_str(category(&name));
                    out.push('}');
                }
                // punctuation behind a "\" that may not need one
                Some(p) if p.is_ascii_punctuation() || p == ' ' => {
                    out.push_str(&regex::escape(&p.to_string()));
                }
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push_str(r"\\"),
            },
            _ => out.push(c),
        }
    }
    out
}

const WORD_END: &str = r"(?-u:\b)";

/// Java's own names of character classes that differ from Unicode's.
fn category(name: &str) -> &str {
    match name {
        "javaUpperCase" | "IsUppercase" => "Uppercase",
        "javaLowerCase" | "IsLowercase" => "Lowercase",
        "IsAlphabetic" => "Alphabetic",
        "IsDigit" => "Nd",
        "IsPunctuation" | "IsP" => "P",
        "IsL" => "L",
        // scripts and the like: "IsHan"
        _ => name.strip_prefix("Is").unwrap_or(name),
    }
}

const BLANKS: &str = r"\t\x20\x{A0}\x{1680}\x{180E}\x{2000}-\x{200A}\x{202F}\x{205F}\x{3000}";

#[cfg(test)]
mod tests {
    use super::*;

    fn all(p: &str, t: &str) -> Vec<(usize, usize)> {
        Pattern::new(p).unwrap().find_all(t)
    }

    #[test]
    fn as_java_reads_them() {
        assert_eq!(all(r"\s", "a\u{A0}b c"), [(4, 5)]);
        assert_eq!(all(r"[\s\u00A0]+", "a\u{A0} b"), [(1, 4)]);
        assert_eq!(all(r"\bno\.", "eno. ñno. no."), [(7, 10), (11, 14)]);
        assert_eq!(all(r"\!\ \Qa.b\E", "! a.b ! axb"), [(0, 5)]);
        assert_eq!(all(r"\p{Lu}\P{Lu}", "AbÉa"), [(0, 2), (2, 5)]);
        assert_eq!(all(r"(?i)É.", "é\n"), [(0, 3)]);
        assert_eq!(all(r"(?<=a)b", "ab bb"), [(1, 2)]);
        assert_eq!(all(r"(?<=a)b\b", "abc ab abé"), [(5, 6), (8, 9)]);
        assert!(Pattern::new("(").is_err());
    }

    #[test]
    fn a_pattern_that_never_ends_is_stopped() {
        let t = "a".repeat(60) + "!";
        assert!(all(r"(?=x|(a+)+$)(a+)+$", &t).is_empty());
    }
}

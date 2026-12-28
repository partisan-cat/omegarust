// SPDX-License-Identifier: GPL-3.0-or-later
//! Languages, written as BCP 47 does ("es-AR"), whatever way a file or a person writes them.

use std::{fmt, str::FromStr};

use crate::{Error, Result};

/// The scripts (ISO 15924) that languages are written in today.
const SCRIPTS: &str = "Adlm Arab Armn Beng Cans Cher Cyrl Deva Ethi Geor Grek Gujr Guru Hans Hant Hebr Jpan Khmr Knda \
                       Kore Laoo Latn Mlym Mong Mtei Mymr Nkoo Olck Orya Sinh Syrc Taml Telu Tfng Thaa Thai Tibt \
                       Vaii Yiii";

/// A language, with or without its region.
#[derive(
    Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub struct Language(String);

impl TryFrom<String> for Language {
    type Error = Error;

    fn try_from(code: String) -> Result<Self> {
        code.parse()
    }
}

impl From<Language> for String {
    fn from(language: Language) -> Self {
        language.0
    }
}

impl FromStr for Language {
    type Err = Error;

    /// Takes "es-AR", "es_AR", "ES-ar", "pt_BR@latin"; Latin American Spanish is es-419, also written es-XL, es-LA.
    fn from_str(code: &str) -> Result<Self> {
        let plain = code.trim().split(['@', '.']).next().unwrap_or_default();
        let mut parts = plain.split(['-', '_']);
        let first = parts.next().unwrap_or_default().to_ascii_lowercase();
        if !(2..=3).contains(&first.len()) || !first.bytes().all(|b| b.is_ascii_lowercase()) {
            return Err(Error::new("language.unknown", &[&code]));
        }
        // the codes Java and old files still use
        let mut out = match first.as_str() {
            "iw" => "he".to_owned(),
            "in" => "id".to_owned(),
            "ji" => "yi".to_owned(),
            _ => first,
        };
        for part in parts {
            if part.is_empty() || part.len() > 8 || !part.bytes().all(|b| b.is_ascii_alphanumeric())
            {
                return Err(Error::new("language.unknown", &[&code]));
            }
            let upper = part.to_ascii_uppercase();
            out.push('-');
            match part.len() {
                2 if out == "es-" && matches!(upper.as_str(), "XL" | "LA") => out.push_str("419"),
                2 => out.push_str(&upper),
                4 if part.bytes().all(|b| b.is_ascii_alphabetic()) => {
                    // "es-ARes-AR" is two languages run together, not a script called "Ares"
                    if !SCRIPTS.split(' ').any(|s| s.eq_ignore_ascii_case(part)) {
                        return Err(Error::new("language.unknown", &[&code]));
                    }
                    out.push_str(&upper[..1]);
                    out.push_str(&part[1..].to_ascii_lowercase());
                }
                _ => out.push_str(&part.to_ascii_lowercase()),
            }
        }
        Ok(Self(out))
    }
}

impl fmt::Display for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Language {
    #[must_use]
    pub fn code(&self) -> &str {
        &self.0
    }

    /// The language without its region: "es" of "es-AR".
    #[must_use]
    pub fn base(&self) -> &str {
        self.0.split('-').next().unwrap_or(&self.0)
    }

    fn region(&self) -> Option<&str> {
        self.0
            .split('-')
            .skip(1)
            .find(|p| p.len() == 2 || (p.len() == 3 && p.bytes().all(|b| b.is_ascii_digit())))
    }

    /// As gettext writes it: "`es_AR`".
    #[must_use]
    pub fn gettext(&self) -> String {
        self.region().map_or_else(
            || self.base().to_owned(),
            |r| format!("{}_{r}", self.base()),
        )
    }

    /// Whether sentences are written with a space between them.
    #[must_use]
    pub fn spaced(&self) -> bool {
        !matches!(self.base(), "zh" | "ja" | "bo")
    }

    /// English, for when nothing else is known.
    #[must_use]
    pub fn english() -> Self {
        Self("en".to_owned())
    }

    /// Whether it is written from right to left.
    #[must_use]
    pub fn is_rtl(&self) -> bool {
        let mut parts = self.code().split(['-', '_']).skip(1);
        match parts.find(|p| p.len() == 4) {
            Some(script) => ["Arab", "Hebr", "Thaa", "Syrc", "Nkoo", "Adlm", "Rohg"]
                .iter()
                .any(|s| s.eq_ignore_ascii_case(script)),
            None => matches!(
                self.base(),
                "ar" | "he"
                    | "iw"
                    | "fa"
                    | "ur"
                    | "yi"
                    | "ps"
                    | "sd"
                    | "ug"
                    | "dv"
                    | "ckb"
                    | "syr"
                    | "nqo"
            ),
        }
    }

    /// Whether the two are the same language, whatever the region.
    #[must_use]
    pub fn same_base(&self, other: &Self) -> bool {
        self.base() == other.base()
    }

    /// The plural forms gettext has for this language.
    #[must_use]
    pub fn plurals(&self) -> Option<Plurals> {
        let code = self.gettext();
        PLURALS
            .iter()
            .find(|(langs, ..)| langs.split(' ').any(|l| l == code))
            .or_else(|| {
                PLURALS
                    .iter()
                    .find(|(langs, ..)| langs.split(' ').any(|l| l == self.base()))
            })
            .map(|&(_, count, rule)| Plurals { count, rule })
    }
}

/// How many forms a noun has beside a number, and which one goes with `n`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plurals {
    pub count: u8,
    pub rule: &'static str,
}

impl fmt::Display for Plurals {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "nplurals={}; plural={};", self.count, self.rule)
    }
}

/// The most forms any language has (Arabic).
pub const MOST_PLURALS: u8 = 6;

/// From GNU gettext's plural-table.c, then the Translate Toolkit's list, as in the Java version.
const PLURALS: &[(&str, u8, &str)] = &[
    ("pt_BR", 2, "(n > 1)"),
    (
        "ja vi ko zh th id ms lo km my bo dz ka su jbo ay cgg sah tt ug wo",
        1,
        "0",
    ),
    (
        "en de nl sv da no nb nn fo es pt it bg el fi et he eo hu tr ca af an ast az bn brx doi eu ff fur fy gl gu ha \
         hi hy kn ku lb mai ml mn mni mr nah nap ne nso or pa pap pms ps rm rw sat sco sd se si so son sq sw ta te tk \
         ur yo zu xh",
        2,
        "(n != 1)",
    ),
    (
        "fr ach ak am arn br fa fil tl ln mfe mg mi oc tg ti uz wa",
        2,
        "(n > 1)",
    ),
    ("is", 2, "(n%10!=1 || n%100==11)"),
    ("mk", 2, "(n==1 || n%10==1 ? 0 : 1)"),
    ("lv", 3, "(n%10==1 && n%100!=11 ? 0 : n != 0 ? 1 : 2)"),
    ("ga", 3, "n==1 ? 0 : n==2 ? 1 : 2"),
    (
        "ro",
        3,
        "n==1 ? 0 : (n==0 || (n%100 > 0 && n%100 < 20)) ? 1 : 2",
    ),
    (
        "lt",
        3,
        "(n%10==1 && n%100!=11 ? 0 : n%10>=2 && (n%100<10 || n%100>=20) ? 1 : 2)",
    ),
    (
        "ru uk be sr hr bs",
        3,
        "(n%10==1 && n%100!=11 ? 0 : n%10>=2 && n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2)",
    ),
    ("cs sk", 3, "(n==1) ? 0 : (n>=2 && n<=4) ? 1 : 2"),
    (
        "pl csb",
        3,
        "(n==1 ? 0 : n%10>=2 && n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2)",
    ),
    ("mnk", 3, "(n==0 ? 0 : n==1 ? 1 : 2)"),
    (
        "sl",
        4,
        "(n%100==1 ? 0 : n%100==2 ? 1 : n%100==3 || n%100==4 ? 2 : 3)",
    ),
    (
        "cy",
        4,
        "(n==1) ? 0 : (n==2) ? 1 : (n != 8 && n != 11) ? 2 : 3",
    ),
    (
        "gd",
        4,
        "(n==1 || n==11) ? 0 : (n==2 || n==12) ? 1 : (n > 2 && n < 20) ? 2 : 3",
    ),
    (
        "mt",
        4,
        "(n==1 ? 0 : n==0 || ( n%100>1 && n%100<11) ? 1 : (n%100>10 && n%100<20 ) ? 2 : 3)",
    ),
    (
        "ar",
        6,
        "(n==0 ? 0 : n==1 ? 1 : n==2 ? 2 : n%100>=3 && n%100<=10 ? 3 : n%100>=11 ? 4 : 5)",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn lang(s: &str) -> Language {
        s.parse().unwrap()
    }

    #[test]
    fn many_ways_of_writing_one_language() {
        for (from, to) in [
            ("es_AR", "es-AR"),
            ("ES-ar", "es-AR"),
            ("es-XL", "es-419"),
            ("es-LA", "es-419"),
            ("es_419", "es-419"),
            ("lo-LA", "lo-LA"),
            ("iw_IL", "he-IL"),
            ("zh-hans-cn", "zh-Hans-CN"),
            ("pt_BR.UTF-8", "pt-BR"),
            ("fil", "fil"),
        ] {
            assert_eq!(lang(from).code(), to);
        }
        for bad in [
            "",
            "e",
            "spanish",
            "es-ARes-AR",
            "12",
            "es--AR",
            "es-../x",
            "spa nish",
        ] {
            assert!(bad.parse::<Language>().is_err(), "{bad}");
        }
    }

    #[test]
    fn gettext_codes_and_plurals() {
        assert_eq!(lang("es-419").gettext(), "es_419");
        assert_eq!(lang("zh-Hans-CN").gettext(), "zh_CN");
        assert_eq!(lang("pt-BR").plurals().unwrap().rule, "(n > 1)");
        assert_eq!(lang("pt-PT").plurals().unwrap().rule, "(n != 1)");
        assert_eq!(lang("ar").plurals().unwrap().count, MOST_PLURALS);
        assert_eq!(
            lang("ja").plurals().unwrap().to_string(),
            "nplurals=1; plural=0;"
        );
        assert!(lang("tlh").plurals().is_none());
        assert!(PLURALS.iter().all(|p| p.1 <= MOST_PLURALS));
    }
}

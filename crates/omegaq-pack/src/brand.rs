// SPDX-License-Identifier: GPL-3.0-or-later
//! Whose packages are made: OmegaQ as it is, or a customer's (`--customer FOLDER`, docs/CUSTOMERS.md). A customer's
//! folder is looked at before anything is built, so that nobody finds out later that a text or a colour has no effect.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use image::{ImageFormat, RgbaImage, imageops::FilterType};
use omegaq_core::{
    customer::{self, Customer},
    library::Template,
    message::Texts,
};
use serde_json::Value;

use crate::Result;

const APP: &str = "OmegaQ Editor";
/// The sizes that Windows shows, besides the largest.
const SIZES: [u32; 6] = [16, 20, 24, 32, 48, 64];
const LARGEST: u32 = 256;

pub struct Brand {
    /// Empty: OmegaQ as it is.
    pub id: String,
    /// What the program and its folder are called.
    pub app: String,
    /// What the names of the packages begin with.
    pub stem: String,
    folder: Option<PathBuf>,
}

impl Brand {
    pub fn new(folder: Option<&Path>) -> Result<Self> {
        let Some(folder) = folder else {
            return Ok(Self {
                id: String::new(),
                app: APP.into(),
                stem: "OmegaQ-Editor".into(),
                folder: None,
            });
        };
        let one = Customer::open(folder)
            .map_err(|e| format!("The customer in {}: {e}", folder.display()))?;
        Ok(Self {
            stem: one.id.clone(),
            id: one.id,
            app: one.name,
            folder: Some(folder.to_owned()),
        })
    }

    /// For what the computer keeps by a name that nobody sees.
    pub fn class(&self) -> &str {
        if self.is_customer() {
            &self.id
        } else {
            "OmegaQ"
        }
    }

    pub const fn is_customer(&self) -> bool {
        self.folder.is_some()
    }

    /// Looks for what would have no effect or could not be read, and prints what is only odd.
    pub fn look(&self, root: &Path) -> Result<()> {
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        let one = Customer::open(folder).map_err(|e| e.to_string())?;
        let tokens = fs::read_to_string(root.join("crates/omegaq-editor/data/tokens.json"))?;
        let tokens: Value = serde_json::from_str(&tokens)?;
        let wrong = [wrong_texts(&one), wrong_colours(&one, &tokens["themes"])].concat();
        if !wrong.is_empty() {
            return Err(wrong.join("\n").into());
        }
        let mut odd = hard_to_read(&one, &tokens["themes"]);
        if let Ok(project) = fs::read(folder.join("project.json")) {
            odd.extend(without_effect(&project)?);
        }
        if one.server.is_empty() {
            odd.push("customer.txt has no server: people will have to type its address.".into());
        }
        for line in odd {
            println!("Note: {line}");
        }
        Ok(())
    }

    /// The file beside the programs that makes them the customer's.
    pub fn write_customer(&self, files: &Path) -> Result<()> {
        if let Some(folder) = &self.folder {
            Customer::write(folder, &files.join(customer::FILE)).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Their picture for the program, or OmegaQ's: for Linux as it is, and for Windows with all sizes in one file, which
    /// is written to `made`.
    pub fn icons(&self, root: &Path, made: &Path) -> Result<(PathBuf, PathBuf)> {
        let usual = root.join("crates/omegaq-editor/data");
        let own = self.folder.as_ref().map(|f| f.join("icon.png"));
        let Some(png) = own.filter(|p| p.is_file()) else {
            return Ok((usual.join("icon.png"), usual.join("icon.ico")));
        };
        let wrong = |e: &dyn std::fmt::Display| format!("{}: {e}", png.display());
        let image = image::load_from_memory_with_format(&fs::read(&png)?, ImageFormat::Png);
        let image = image.map_err(|e| wrong(&e))?.to_rgba8();
        if image.width() != image.height() || image.width() < LARGEST {
            return Err(wrong(&"a square of 256 pixels or more is needed").into());
        }
        fs::create_dir_all(made)?;
        let small = made.join("icon.png");
        let ico = made.join("icon.ico");
        let resized = |size| image::imageops::resize(&image, size, size, FilterType::Lanczos3);
        resized(LARGEST).save_with_format(&small, ImageFormat::Png)?;
        let mut all: Vec<(u32, Vec<u8>)> = SIZES.map(|s| (s, bitmap(&resized(s)))).into();
        all.push((LARGEST, fs::read(&small)?));
        fs::write(&ico, icon(&all)?)?;
        Ok((small, ico))
    }
}

/// A picture as it is in an icon: a bitmap from the bottom to the top, without the head of a file, and with a mask that
/// nobody has looked at since Windows XP.
fn bitmap(image: &RgbaImage) -> Vec<u8> {
    let (w, h) = image.dimensions();
    let mut out = Vec::new();
    for n in [40, w, h * 2] {
        out.extend(n.to_le_bytes());
    }
    // one plane, 32 bits
    out.extend([1, 0, 32, 0]);
    out.extend([0; 24]);
    for row in image.rows().rev() {
        for p in row {
            let [r, g, b, a] = p.0;
            out.extend([b, g, r, a]);
        }
    }
    let line = w.div_ceil(32) * 4;
    out.resize(out.len() + (line * h) as usize, 0);
    out
}

fn icon(all: &[(u32, Vec<u8>)]) -> Result<Vec<u8>> {
    let count = u16::try_from(all.len())?;
    let mut out = vec![0, 0, 1, 0];
    out.extend(count.to_le_bytes());
    let mut at = u32::from(count) * 16 + 6;
    for (size, bytes) in all {
        // 0 is 256
        let side = u8::try_from(*size).unwrap_or(0);
        out.extend([side, side, 0, 0, 1, 0, 32, 0]);
        let long = u32::try_from(bytes.len())?;
        out.extend(long.to_le_bytes());
        out.extend(at.to_le_bytes());
        at += long;
    }
    out.extend(all.iter().flat_map(|(_, bytes)| bytes));
    Ok(out)
}

fn wrong_texts(one: &Customer) -> Vec<String> {
    let known = [
        include_str!("../../omegaq-editor/data/texts-en.txt"),
        include_str!("../../omegaq-core/data/texts-en.txt"),
    ]
    .map(Texts::read);
    let known: HashSet<&str> = known.iter().flat_map(Texts::keys).collect();
    let mut wrong: Vec<String> = one
        .texts()
        .filter_map(|key| {
            if key.starts_with("about.") {
                Some(format!(
                    "texts-en.txt: {key} says where the program comes from, and stays as it is."
                ))
            } else if known.contains(key) {
                None
            } else {
                Some(format!("texts-en.txt: the program has no text {key}."))
            }
        })
        .collect();
    wrong.sort();
    wrong
}

fn wrong_colours(one: &Customer, themes: &Value) -> Vec<String> {
    let unknown = one.colours().filter(|(t, n, _)| themes[t][n].is_null());
    let mut wrong: Vec<String> = unknown
        .map(|(theme, name, _)| format!("colours.json: there is no colour {name} in \"{theme}\"."))
        .collect();
    wrong.sort();
    wrong
}

/// How far two colours are apart, as the accessibility guidelines (WCAG 2) count it: 1 to 21.
fn contrast(a: u32, b: u32) -> f64 {
    let light = |code: u32| {
        let [_, r, g, b] = code.to_be_bytes().map(|n| {
            let c = f64::from(n) / 255.;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126_f64.mul_add(r, 0.7152_f64.mul_add(g, 0.0722 * b)) + 0.05
    };
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

/// Pairs of a text and what is behind it that are too near to each other, where the customer has changed one of them.
fn hard_to_read(one: &Customer, themes: &Value) -> Vec<String> {
    const PAIRS: [(&str, &str, f64); 6] = [
        ("text-primary", "bg-editor", 4.5),
        ("text-secondary", "bg-editor", 4.5),
        ("text-primary", "bg-panel", 4.5),
        ("text-primary", "bg-selected", 4.5),
        ("on-accent", "accent", 4.5),
        ("accent", "bg-editor", 3.),
    ];
    let mut out = Vec::new();
    for theme in ["dark", "light"] {
        let of = |name: &str| {
            let usual = themes[theme][name].as_str().and_then(customer::colour);
            (one.colour(theme, name), usual)
        };
        for (text, behind, least) in PAIRS {
            let ((own, a), (own_behind, b)) = (of(text), of(behind));
            let (Some(a), Some(b)) = (own.or(a), own_behind.or(b)) else {
                continue;
            };
            let far = contrast(a, b);
            if (own.is_some() || own_behind.is_some()) && far < least {
                out.push(format!(
                    "colours.json, {theme}: {text} on {behind} is hard to read ({far:.1}:1, and {least}:1 is needed)."
                ));
            }
        }
    }
    out
}

/// Parts of `project.json` that change nothing: they are misspelt, or as usual.
fn without_effect(project: &[u8]) -> Result<Vec<String>> {
    let Value::Object(all) = serde_json::from_slice(project)? else {
        return Err("project.json is no template".into());
    };
    let whole: Template = serde_json::from_value(Value::Object(all.clone()))?;
    let mut out = Vec::new();
    for key in all.keys().filter(|k| *k != "name") {
        let mut less = all.clone();
        less.remove(key);
        if serde_json::from_value::<Template>(Value::Object(less))? == whole {
            out.push(key.as_str());
        }
    }
    // a template that the program has saved has all of them
    Ok(if out.is_empty() || all.len() > 10 {
        Vec::new()
    } else {
        vec![format!(
            "project.json: these change nothing: {}.",
            out.join(", ")
        )]
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn colours_are_far_enough_apart() {
        assert!((contrast(0, 0xFF_FF_FF) - 21.).abs() < 0.01);
        assert!((contrast(0x12_34_56, 0x12_34_56) - 1.).abs() < 0.01);
    }

    /// Those that are in the repository can be made; at their maker's, that is all of theirs.
    #[test]
    fn every_customer_here_can_be_made() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let made = std::env::temp_dir().join(format!("omegaq-brand-{}", std::process::id()));
        let mut ids = HashSet::new();
        for entry in fs::read_dir(root.join("customers")).unwrap() {
            let folder = entry.unwrap().path();
            if !folder.is_dir() {
                continue;
            }
            let brand = Brand::new(Some(&folder)).unwrap();
            brand.look(&root).unwrap();
            assert!(ids.insert(brand.id.clone()), "twice: {}", brand.id);
            let (png, ico) = brand.icons(&root, &made).unwrap();
            assert!(png.is_file());
            let ico = fs::read(ico).unwrap();
            assert_eq!(ico[..6], [0, 0, 1, 0, 7, 0]);
            brand.write_customer(&made).unwrap();
            assert_eq!(
                Customer::open(&made.join(customer::FILE)).unwrap().id,
                brand.id
            );
        }
        assert!(ids.contains("example"));
        fs::remove_dir_all(&made).unwrap();
    }

    #[test]
    fn what_has_no_effect_is_said() {
        let folder = std::env::temp_dir().join(format!("omegaq-odd-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let write = |name: &str, text: &str| fs::write(folder.join(name), text).unwrap();
        write("customer.txt", "id = odd\nname = Odd\n");
        write("texts-en.txt", "app.titel = x\nabout.made_with = me\n");
        write("colours.json", r##"{"dark":{"acent":"#000000"}}"##);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let brand = Brand::new(Some(&folder)).unwrap();
        let said = brand.look(&root).unwrap_err().to_string();
        for word in ["app.titel", "about.made_with", "acent"] {
            assert!(said.contains(word), "{said}");
        }
        let odd = without_effect(br#"{"whole":true,"brakes":1,"source":""}"#).unwrap();
        assert!(odd[0].ends_with(": brakes, source."), "{odd:?}");
        fs::remove_dir_all(&folder).unwrap();
    }
}

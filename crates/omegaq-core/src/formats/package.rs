// SPDX-License-Identifier: GPL-3.0-or-later
//! Files that are packages of files (ZIP): Word, Excel, PowerPoint, memoQ's `.mqxlz`. The parts that do not change are
//! put in the new package as they are packed, to the last byte.

use std::{
    collections::HashMap,
    io::{Cursor, Read as _, Write as _},
};

use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

use crate::{Error, Result};

/// A part that unpacks to more than this is no document.
const MOST: u64 = 1 << 30;
/// Nor is a package of more parts.
const PARTS: usize = 100_000;

pub(crate) struct Package<'a> {
    archive: ZipArchive<Cursor<&'a [u8]>>,
    /// What is still allowed to come out of it.
    left: u64,
}

fn wrong(e: &dyn std::fmt::Display) -> Error {
    Error::new("package.wrong", &[e])
}

impl<'a> Package<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Self> {
        let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|e| wrong(&e))?;
        if archive.len() > PARTS {
            return Err(wrong(&archive.len()));
        }
        // a part that cannot be copied is known now, and not when the translation is written
        for i in 0..archive.len() {
            archive.by_index_raw(i).map_err(|e| wrong(&e))?;
        }
        Ok(Self {
            archive,
            left: MOST,
        })
    }

    #[cfg(test)]
    pub fn names(&self) -> Vec<String> {
        self.archive
            .file_names()
            .filter_map(|n| Some(n.ok()?.into_owned()))
            .collect()
    }

    pub fn has(&self, name: &str) -> bool {
        self.archive.index_for_name(name).is_some()
    }

    /// A part; `None` if there is none of that name.
    pub fn part(&mut self, name: &str) -> Result<Option<Vec<u8>>> {
        let Some(i) = self.archive.index_for_name(name) else {
            return Ok(None);
        };
        let part = self.archive.by_index(i).map_err(|e| wrong(&e))?;
        let mut out = Vec::new();
        part.take(self.left + 1)
            .read_to_end(&mut out)
            .map_err(|e| wrong(&e))?;
        let size = u64::try_from(out.len()).unwrap_or(u64::MAX);
        self.left = self
            .left
            .checked_sub(size)
            .ok_or_else(|| Error::new("package.large", &[]))?;
        Ok(Some(out))
    }
}

/// The package with other contents for some of its parts, in the same order.
pub(super) fn with_parts(bytes: &[u8], new: &HashMap<String, Vec<u8>>) -> Result<Vec<u8>> {
    if new.is_empty() {
        return Ok(bytes.to_vec());
    }
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|e| wrong(&e))?;
    let mut out = ZipWriter::new(Cursor::new(Vec::with_capacity(bytes.len())));
    for i in 0..archive.len() {
        let part = archive.by_index_raw(i).map_err(|e| wrong(&e))?;
        let name = part.name().map_err(|e| wrong(&e))?.into_owned();
        match new.get(&name) {
            Some(contents) => {
                let options = SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated)
                    .last_modified_time(part.last_modified().unwrap_or_default());
                out.start_file(name, options).map_err(|e| wrong(&e))?;
                out.write_all(contents).map_err(|e| wrong(&e))?;
            }
            None => out.raw_copy_file(part).map_err(|e| wrong(&e))?,
        }
    }
    let out = out.finish().map_err(|e| wrong(&e))?;
    Ok(out.into_inner())
}

/// A new package with these parts, in this order.
pub(crate) fn made_of(parts: &[(String, String)]) -> Result<Vec<u8>> {
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, contents) in parts {
        out.start_file(name.as_str(), options)
            .map_err(|e| wrong(&e))?;
        out.write_all(contents.as_bytes()).map_err(|e| wrong(&e))?;
    }
    Ok(out.finish().map_err(|e| wrong(&e))?.into_inner())
}

/// Whether the bytes start as those of a package do.
pub(crate) fn looks_like(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_other_parts_stay_as_they_are() {
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in [("a.xml", "<a/>"), ("b/c.bin", "123"), ("d", "x")] {
            w.start_file(name, SimpleFileOptions::default()).unwrap();
            w.write_all(text.as_bytes()).unwrap();
        }
        let bytes = w.finish().unwrap().into_inner();
        let new = HashMap::from([("a.xml".to_owned(), b"<b/>".to_vec())]);
        let out = with_parts(&bytes, &new).unwrap();
        let mut p = Package::open(&out).unwrap();
        assert_eq!(p.names(), ["a.xml", "b/c.bin", "d"]);
        assert_eq!(p.part("a.xml").unwrap().unwrap(), b"<b/>");
        assert_eq!(p.part("b/c.bin").unwrap().unwrap(), b"123");
        assert_eq!(p.part("e").unwrap(), None);
        assert!(p.has("d") && looks_like(&out));
        p.left = 0;
        assert_eq!(p.part("d").unwrap_err().key, "package.large");
        assert_eq!(
            Package::open(b"PK\x03\x04").err().unwrap().key,
            "package.wrong"
        );
    }
}

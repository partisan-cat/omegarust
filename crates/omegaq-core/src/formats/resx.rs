// SPDX-License-Identifier: GPL-3.0-or-later
//! The resources of .NET: `<data name="..."><value>...</value><comment>...</comment></data>`.

use super::{
    Changes, Unit,
    encoding::Decoded,
    fields::{self, Event, Fields, Role, Walk},
    records, xml,
};
use crate::Result;

const DATA: &str = "/root/data";

fn walk(bytes: &[u8]) -> Result<(Decoded, Walk)> {
    let file = xml::decode(bytes)?;
    let mut walk = records::walk(&file.text)?;
    // pictures, colours and the notes of the window designer are no texts
    let data = walk.path(DATA);
    let types = ["@type", "@mimetype"].map(|n| walk.path(&format!("{DATA}/{n}")));
    let name = walk.path(&format!("{DATA}/@name"));
    let mut events: Vec<Event> = Vec::with_capacity(walk.events.len());
    let mut start = None;
    let mut other = false;
    for event in std::mem::take(&mut walk.events) {
        match &event {
            Event::Open(p) if *p == data => {
                start = Some(events.len());
                other = false;
            }
            Event::Value(v) => {
                other |= types.contains(&v.path) || v.path == name && v.text.starts_with(">>");
            }
            Event::Close(p) if *p == data && other => {
                events.truncate(start.unwrap_or_default());
                continue;
            }
            _ => {}
        }
        events.push(event);
    }
    walk.events = events;
    Ok((file, walk))
}

fn roles() -> Fields {
    Fields {
        record: Some(DATA.into()),
        roles: vec![
            ("@name".into(), Role::Id),
            ("value".into(), Role::Translate),
            ("comment".into(), Role::Comment),
        ],
    }
}

pub(super) fn read(bytes: &[u8]) -> Result<Vec<Unit>> {
    let (_, walk) = walk(bytes)?;
    let units = fields::units(&walk, &roles());
    Ok(units.into_iter().map(|(u, _)| u).collect())
}

pub(super) fn write(bytes: &[u8], changes: &Changes) -> Result<Vec<u8>> {
    let (file, walk) = walk(bytes)?;
    let text = fields::write(&file.text, &walk, &roles(), changes, |v, new| {
        records::put(&file, v, new)
    });
    file.encode(&text)
}

#[cfg(test)]
mod tests {
    use super::super::{Format, tests::fill};
    use super::*;

    #[test]
    fn texts_and_not_pictures() {
        let s = "<root><resheader name=\"v\"><value>2.0</value></resheader>\
                 <data name=\"a.Text\" xml:space=\"preserve\"><value>Open</value><comment>A button</comment></data>\
                 <data name=\"b\" type=\"System.Drawing.Size\"><value>1, 2</value></data>\
                 <data name=\">&gt;a.Name\"><value>a</value></data></root>";
        let units = read(s.as_bytes()).unwrap();
        assert_eq!(units.len(), 1);
        assert_eq!((units[0].id.as_str(), units[0].notes.len()), ("a.Text", 1));
        let out = fill(Format::Resx, s.as_bytes(), &["<ñ>"]);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            s.replace("Open", "&lt;ñ&gt;")
        );
    }
}

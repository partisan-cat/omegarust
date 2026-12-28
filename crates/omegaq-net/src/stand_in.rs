// SPDX-License-Identifier: GPL-3.0-or-later
//! For tests: a small web server on this computer that stands in for a service, and what a browser does.
#![allow(clippy::unwrap_used)]

use std::{
    io::{BufRead as _, BufReader, Read as _, Write as _},
    net::{TcpListener, TcpStream},
    path::Path,
};

use omegaq_core::{
    formats::table::Grid,
    queries::{Asked, Format, read_with_pictures},
};

/// What was asked of the server.
#[derive(Debug, Default)]
pub struct Asking {
    /// `GET /a?b=c`
    pub line: String,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Asking {
    pub fn header(&self, name: &str) -> &str {
        let found = self.headers.iter().find(|(n, _)| n == name);
        found.map_or("", |(_, v)| v)
    }
}

/// The status, more headers, and the body.
pub type Answer = (u16, String, Vec<u8>);

/// Starts a server; `answer` also gets its address, which comes back.
pub fn serve(answer: impl Fn(&Asking, &str) -> Answer + Send + 'static) -> String {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.local_addr().unwrap());
    let own = base.clone();
    std::thread::spawn(move || {
        for stream in server.incoming().flatten() {
            let mut read = BufReader::new(stream);
            let (mut first, mut line) = (String::new(), String::new());
            read.read_line(&mut first).unwrap();
            let mut asking = Asking {
                line: first.trim().trim_end_matches(" HTTP/1.1").to_owned(),
                ..Asking::default()
            };
            while read.read_line(&mut line).is_ok_and(|n| n > 2) {
                let (key, value) = line.trim().split_once(": ").unwrap();
                asking.headers.push((key.to_lowercase(), value.to_owned()));
                line.clear();
            }
            let long = asking.header("content-length").parse().unwrap_or(0);
            asking.body = vec![0; long];
            read.read_exact(&mut asking.body).unwrap();
            let (code, more, body) = answer(&asking, &own);
            let head = format!(
                "HTTP/1.1 {code} X\r\n{more}Connection: close\r\nContent-Length: {}\r\n\r\n",
                body.len()
            );
            let out = read.get_mut();
            out.write_all(head.as_bytes()).ok();
            out.write_all(&body).ok();
        }
    });
    base
}

pub fn decoded(text: &str) -> String {
    let mut out = Vec::new();
    let mut all = text.bytes();
    while let Some(b) = all.next() {
        out.push(match b {
            b'%' => {
                let two = [all.next().unwrap(), all.next().unwrap()];
                u8::from_str_radix(std::str::from_utf8(&two).unwrap(), 16).unwrap()
            }
            b'+' => b' ',
            b => b,
        });
    }
    String::from_utf8(out).unwrap()
}

/// A value of an address, or of a form that was sent.
pub fn value(address: &str, key: &str) -> String {
    let all = address.split_once('?').map_or(address, |(_, all)| all);
    let mut all = all.split('&').filter_map(|p| p.split_once('='));
    let found = all.find(|(k, _)| *k == key);
    found.map(|(_, v)| decoded(v)).unwrap_or_default()
}

/// What a browser does with an address of this computer.
pub fn open(address: &str) -> String {
    let rest = address.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host
        .split('?')
        .next()
        .unwrap()
        .replace("localhost", "127.0.0.1");
    let mut stream = TcpStream::connect(host).unwrap();
    let path = path.trim_start_matches('/');
    write!(stream, "GET /{path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    let mut out = String::new();
    stream.read_to_string(&mut out).unwrap();
    out
}

pub fn format_of(bytes: &[u8], name: &str) -> (Format, Grid) {
    let grid = read_with_pictures(Path::new(name), bytes).unwrap().0;
    let guess = |s| Format::guess(s, Format::heading_row(s));
    let mut all = grid.sheets.iter().map(guess);
    let mut format = all.find(Format::is_enough).unwrap();
    format.guess_states(&grid);
    (format, grid)
}

pub fn asked() -> Asked {
    Asked {
        id: "menu.quit".into(),
        source: "=Quit".into(),
        question: "=Is this a button?".into(),
        language: "es-AR".into(),
        by: "Ana".into(),
        on: "2026-12-27".into(),
        ..Asked::default()
    }
}

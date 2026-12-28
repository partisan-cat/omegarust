// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures on the web. Only what a link of a project leads to is asked for, and only if a person has said that
//! screenshots may be fetched. Nothing about the project goes with it, and nobody is signed in.

use std::time::Duration;

use omegaq_core::{Error, Result, screenshots::ending_of};
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig, TlsProvider},
};

/// A larger file is no screenshot.
const MOST: u64 = 40 << 20;

/// Asks the web for pictures. The connections stay open for the next ones.
#[derive(Clone, Debug)]
pub struct Web {
    agent: Agent,
}

/// The name of the computer in an address.
fn host(link: &str) -> &str {
    let rest = link.split_once("//").map_or(link, |(_, rest)| rest);
    let name = rest.split(['/', '?', '#']).next().unwrap_or_default();
    name.rsplit('@').next().unwrap_or_default()
}

fn is_of(host: &str, name: &str) -> bool {
    let host = host.to_lowercase();
    host == name || host.ends_with(&format!(".{name}"))
}

/// Where the picture itself is, for clouds whose links lead to a page around it.
fn direct(link: &str) -> String {
    let host = host(link);
    let (address, question) = link.split_once('?').unwrap_or((link, ""));
    let question = question.split('#').next().unwrap_or_default();
    let with = |new: &str| {
        let name = new.split('=').next().unwrap_or_default();
        let kept = question.split('&').filter(|p| {
            let of = p.split('=').next().unwrap_or_default();
            !p.is_empty() && of != name && of != "dl"
        });
        let all: Vec<&str> = kept.chain([new]).collect();
        format!("{address}?{}", all.join("&"))
    };
    if is_of(host, "drive.google.com") {
        let mut parts = address.split('/').skip_while(|p| *p != "d").skip(1);
        let asked = question.split('&').find_map(|p| p.strip_prefix("id="));
        if let Some(id) = parts.next().filter(|p| !p.is_empty()).or(asked) {
            return format!("https://drive.google.com/uc?export=download&id={id}");
        }
    }
    if is_of(host, "dropbox.com") {
        return with("raw=1");
    }
    if is_of(host, "sharepoint.com") && address.contains("/:i:/") {
        return with("download=1");
    }
    link.to_owned()
}

impl Default for Web {
    fn default() -> Self {
        Self::new()
    }
}

impl Web {
    #[must_use]
    pub fn new() -> Self {
        // the operating system's own encryption and certificates: a company may have some of its own
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let agent = Agent::config_builder()
            .tls_config(tls)
            .https_only(!cfg!(test))
            .timeout_global(Some(Duration::from_secs(60)))
            .timeout_connect(Some(Duration::from_secs(10)))
            .max_redirects(8)
            .user_agent("OmegaQ")
            .build()
            .into();
        Self { agent }
    }

    /// The picture that a link leads to.
    ///
    /// # Errors
    /// When the address is not `https`, cannot be reached, wants somebody to sign in, or leads to something else.
    pub fn picture(&self, link: &str) -> Result<Vec<u8>> {
        let link = link.trim();
        let mut address = direct(link);
        if !cfg!(test)
            && address
                .get(..7)
                .is_some_and(|s| s.eq_ignore_ascii_case("http://"))
        {
            address.replace_range(..4, "https");
        }
        if !cfg!(test)
            && !address
                .get(..8)
                .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
        {
            return Err(Error::new("screenshots.https", &[&link]));
        }
        let host = host(link).to_owned();
        let mut answer = self.agent.get(&address).call().map_err(|e| match e {
            ureq::Error::StatusCode(401 | 403 | 407) => Error::new("screenshots.sign_in", &[&host]),
            ureq::Error::StatusCode(404 | 410) => Error::new("screenshots.not_there", &[&link]),
            e => Error::new("screenshots.not_reached", &[&host, &e]),
        })?;
        let body = answer.body_mut().with_config().limit(MOST);
        let bytes = body
            .read_to_vec()
            .map_err(|e| Error::new("screenshots.not_reached", &[&host, &e]))?;
        if ending_of(&bytes).is_some() {
            return Ok(bytes);
        }
        // a page: of a cloud it is the one where one signs in
        let start = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_lowercase();
        let page = start.contains("<html") || start.contains("<!doctype");
        let signs = address != link || start.contains("sign in") || start.contains("log in");
        Err(if page && signs {
            Error::new("screenshots.sign_in", &[&host])
        } else if page {
            Error::new("screenshots.page", &[])
        } else {
            Error::new("screenshots.no_picture", &[&link])
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    use super::*;

    #[test]
    fn links_of_clouds() {
        for (link, to) in [
            (
                "https://drive.google.com/file/d/1aB_c/view?usp=sharing",
                "https://drive.google.com/uc?export=download&id=1aB_c",
            ),
            (
                "https://drive.google.com/open?id=1aB&x=1",
                "https://drive.google.com/uc?export=download&id=1aB",
            ),
            (
                "https://www.dropbox.com/scl/fi/ab/a.png?rlkey=xy&dl=0",
                "https://www.dropbox.com/scl/fi/ab/a.png?rlkey=xy&raw=1",
            ),
            (
                "https://t.sharepoint.com/:i:/s/loc/Eab?e=4",
                "https://t.sharepoint.com/:i:/s/loc/Eab?e=4&download=1",
            ),
            (
                "https://example.com/a.png?v=2",
                "https://example.com/a.png?v=2",
            ),
            // one that only looks like it
            (
                "https://drive.google.com.evil.org/d/1",
                "https://drive.google.com.evil.org/d/1",
            ),
        ] {
            assert_eq!(direct(link), to);
        }
    }

    #[test]
    fn answers() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        let answer = |path: &str| -> (&str, &str, Vec<u8>) {
            match path {
                "/moved" => ("302 Found", "Location: /a.png\r\n", vec![]),
                "/a.png" => ("200 OK", "", b"\x89PNG\r\n\x1a\nabc".to_vec()),
                "/private" => ("403 Forbidden", "", vec![]),
                "/page" => ("200 OK", "", b"<!DOCTYPE html><p>Hello".to_vec()),
                "/login" => ("200 OK", "", b"<html><title>Sign in</title>".to_vec()),
                "/text" => ("200 OK", "", b"hello".to_vec()),
                _ => ("404 Not Found", "", vec![]),
            }
        };
        std::thread::spawn(move || {
            for stream in server.incoming().flatten() {
                let mut read = BufReader::new(stream);
                let mut line = String::new();
                read.read_line(&mut line).unwrap();
                let path = line.split(' ').nth(1).unwrap_or_default().to_owned();
                while read.read_line(&mut line).is_ok_and(|n| n > 2) {}
                let (status, more, body) = answer(&path);
                let head = format!(
                    "HTTP/1.1 {status}\r\n{more}Connection: close\r\nContent-Length: {}\r\n\r\n",
                    body.len()
                );
                let out = read.get_mut();
                out.write_all(head.as_bytes()).unwrap();
                out.write_all(&body).unwrap();
            }
        });
        let web = Web::new();
        let get = |p: &str| web.picture(&format!("{base}{p}"));
        assert!(get("/a.png").unwrap().ends_with(b"abc"));
        assert!(get("/moved").unwrap().ends_with(b"abc"));
        for (path, key) in [
            ("/private", "screenshots.sign_in"),
            ("/login", "screenshots.sign_in"),
            ("/page", "screenshots.page"),
            ("/text", "screenshots.no_picture"),
            ("/none", "screenshots.not_there"),
        ] {
            assert_eq!(get(path).unwrap_err().key, key, "{path}");
        }
    }

    /// `OMEGAQ_LINK=https://... cargo test -p omegaq-net -- --ignored real`
    #[test]
    #[ignore = "it needs the web"]
    fn a_real_one() {
        let link = std::env::var("OMEGAQ_LINK").unwrap();
        let bytes = Web::new().picture(&link).unwrap();
        println!("{} bytes of {:?}", bytes.len(), ending_of(&bytes));
    }
}

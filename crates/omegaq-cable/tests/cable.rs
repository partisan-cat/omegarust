// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    time::Duration,
};

use omegaq_cable::Cable;

/// Says back what it hears.
fn echo() -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for one in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut to = one.try_clone().unwrap();
                let mut from = one;
                let _ = std::io::copy(&mut from, &mut to);
            });
        }
    });
    address
}

fn says(line: &mut TcpStream, text: &[u8]) -> bool {
    let mut back = vec![0; text.len()];
    line.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    line.write_all(text).is_ok() && line.read_exact(&mut back).is_ok() && back == text
}

#[test]
fn a_cable_is_cut_and_put_back() {
    let cable = Cable::lay(0, echo()).unwrap();
    let mut line = TcpStream::connect(cable.address()).unwrap();
    assert!(says(&mut line, b"one"));
    assert!(says(&mut line, &[7; 200_000]));
    assert!(!cable.is_cut());
    cable.cut();
    assert!(cable.is_cut());
    assert!(!says(&mut line, b"two"));
    // nobody else gets through either
    if let Ok(mut other) = TcpStream::connect(cable.address()) {
        assert!(!says(&mut other, b"three"));
    }
    cable.put_back();
    let mut line = TcpStream::connect(cable.address()).unwrap();
    assert!(says(&mut line, b"four"));
}

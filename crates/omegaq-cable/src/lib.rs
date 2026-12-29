// SPDX-License-Identifier: GPL-3.0-or-later
//! A cable between a program and a server on the same computer. It passes everything on without looking at it, and it can
//! be cut and put back, to see what the program does meanwhile. Nothing outside of this computer reaches it.

use std::{
    io::Result,
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// What goes over it now; `None`: it is cut.
type Lines = Arc<Mutex<Option<Vec<TcpStream>>>>;

pub struct Cable {
    lines: Lines,
    address: SocketAddr,
}

fn lock(lines: &Lines) -> MutexGuard<'_, Option<Vec<TcpStream>>> {
    lines.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Passes on what comes in at one end, until one of the ends is closed.
fn pass(mut from: TcpStream, mut to: TcpStream) {
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut from, &mut to);
        let _ = from.shutdown(Shutdown::Both);
        let _ = to.shutdown(Shutdown::Both);
    });
}

fn connect(one: TcpStream, server: SocketAddr, lines: &Lines) -> Result<()> {
    let other = TcpStream::connect_timeout(&server, Duration::from_secs(5))?;
    let ends = [one.try_clone()?, other.try_clone()?];
    {
        let mut lines = lock(lines);
        let Some(all) = lines.as_mut() else {
            // it was cut meanwhile
            return Ok(());
        };
        // those that have ended
        all.retain(|l| l.peer_addr().is_ok());
        all.extend(ends);
    }
    pass(one.try_clone()?, other.try_clone()?);
    pass(other, one);
    Ok(())
}

impl Cable {
    /// Lays a cable from a port of this computer (0: any that is free) to a server.
    ///
    /// # Errors
    /// When the port is taken.
    pub fn lay(port: u16, server: SocketAddr) -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let address = listener.local_addr()?;
        let lines: Lines = Arc::new(Mutex::new(Some(Vec::new())));
        let own = Arc::clone(&lines);
        std::thread::spawn(move || {
            for one in listener.incoming().flatten() {
                if lock(&own).is_none() {
                    continue;
                }
                let own = Arc::clone(&own);
                std::thread::spawn(move || connect(one, server, &own));
            }
        });
        Ok(Self { lines, address })
    }

    /// Where a program finds the server through it.
    #[must_use]
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Cuts it, in the middle of whatever goes over it.
    pub fn cut(&self) {
        for line in lock(&self.lines).take().into_iter().flatten() {
            let _ = line.shutdown(Shutdown::Both);
        }
    }

    pub fn put_back(&self) {
        lock(&self.lines).get_or_insert_default();
    }

    #[must_use]
    pub fn is_cut(&self) -> bool {
        lock(&self.lines).is_none()
    }
}

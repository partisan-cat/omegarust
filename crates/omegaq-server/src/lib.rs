// SPDX-License-Identifier: GPL-3.0-or-later
//! `OmegaQ`'s server. It keeps projects for many people, and everybody sees only what they may.
//!
//! [`routes`] lists every request and who may make it, [`gate`] checks it, [`access`] has the rules for projects.

pub mod access;
mod certificate;
pub mod gate;
mod http;
mod limits;
mod passwords;
mod projects;
pub mod routes;
mod serve;
mod store;

use std::{
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    sync::Arc,
};

use omegaq_core::{
    Error, Result,
    wire::{Kind, Person},
};
use tokio::sync::Semaphore;

pub use certificate::fingerprint;
pub use http::{Method, Takes};
pub use serve::Running;

/// How many requests are worked on at the same time.
const PLACES: usize = 48;
/// The same for those who are not in yet: each takes 19 MiB for a password.
const DOORS: usize = 8;

/// How the server is started.
#[derive(Clone, Debug)]
pub struct Options {
    /// Where everything is kept.
    pub data: PathBuf,
    pub address: SocketAddr,
    /// Without HTTPS; only for this computer, or a proxy on it.
    pub plain: bool,
    /// A proxy on this computer passes the requests on, and says from whom.
    pub behind_proxy: bool,
    /// Names and addresses that people call it by, if it cannot know them itself.
    pub names: Vec<String>,
    /// Files with a certificate from an authority, and its key.
    pub certificate: Option<(PathBuf, PathBuf)>,
    /// The most bytes of a project that somebody brings.
    pub largest: u64,
}

impl Options {
    #[must_use]
    pub fn new(data: PathBuf) -> Self {
        Self {
            data,
            address: SocketAddr::from(([0, 0, 0, 0], PORT)),
            plain: false,
            behind_proxy: false,
            names: Vec::new(),
            certificate: None,
            largest: 2 * 1024 * 1024 * 1024,
        }
    }
}

/// Where the server is, unless somebody says something else.
pub const PORT: u16 = omegaq_core::wire::PORT;

/// The server, for its requests.
pub struct Server {
    pub(crate) options: Options,
    pub(crate) store: store::Store,
    pub(crate) projects: projects::Projects,
    pub(crate) sign_ins: limits::SignIns,
    pub(crate) accounts: limits::Counted<i64>,
    pub(crate) connections: limits::Counted<IpAddr>,
    pub(crate) lines: Arc<Semaphore>,
    pub(crate) places: Arc<Semaphore>,
    pub(crate) doors: Arc<Semaphore>,
    /// The server's own; none if it was given a certificate, or has none.
    pub(crate) authority: Option<Arc<certificate::Authority>>,
}

impl Server {
    /// A place for a file on its way.
    fn arriving(&self) -> Result<PathBuf> {
        let name = u128::from_le_bytes(passwords::random()?);
        Ok(self
            .options
            .data
            .join("arriving")
            .join(format!("{name:032x}")))
    }
}

/// Makes a folder that only the server's own account may read.
fn folder(path: &Path) -> Result<()> {
    let wrong = |e| Error::new("file.not_written", &[&path.display(), &e]);
    std::fs::create_dir_all(path).map_err(wrong)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).map_err(wrong)?;
    }
    Ok(())
}

/// Opens what the server keeps, and makes it the first time.
fn open(options: &Options) -> Result<Server> {
    if options.plain && !options.address.ip().is_loopback() {
        return Err(Error::new("server.plain", &[]));
    }
    let data = &options.data;
    folder(data)?;
    folder(&data.join("projects"))?;
    let store = store::Store::open(&data.join("server.db"))?;
    // what was on its way when the server ended
    let _ = std::fs::remove_dir_all(data.join("arriving"));
    folder(&data.join("arriving"))?;
    let authority = if options.plain || options.certificate.is_some() {
        None
    } else {
        let own = certificate::Authority::open(data, options.names.clone())?;
        Some(Arc::new(own))
    };
    Ok(Server {
        projects: projects::Projects::new(data.join("projects")),
        options: options.clone(),
        store,
        sign_ins: limits::SignIns::default(),
        accounts: limits::Counted::default(),
        connections: limits::Counted::default(),
        lines: Arc::new(Semaphore::new(serve::CONNECTIONS as usize)),
        places: Arc::new(Semaphore::new(PLACES)),
        doors: Arc::new(Semaphore::new(DOORS)),
        authority,
    })
}

/// Makes an administrator, or gives a new password to the account of this name and makes it one again. The server must
/// not run meanwhile. This is for whoever has the server's computer.
///
/// # Errors
/// When the server runs, or its files cannot be written.
pub fn make_admin(data: &Path, user: &str) -> Result<String> {
    folder(data)?;
    let store = store::Store::open(&data.join("server.db"))?;
    let password = passwords::made()?;
    let hash = passwords::hash(&password)?;
    if let Some((person, _)) = store.by_user(user)? {
        store.change_person(&Person {
            kind: Kind::Admin,
            active: true,
            ..person.clone()
        })?;
        store.set_password(person.id, &hash, true, 0)?;
    } else {
        let person = Person {
            user: user.trim().to_owned(),
            name: user.trim().to_owned(),
            kind: Kind::Admin,
            active: true,
            new_password: true,
            ..Person::default()
        };
        store.add_person(&person, &hash)?;
    }
    store.note(None, "", "made_admin", user)?;
    Ok(password)
}

/// Whether anybody has an account.
///
/// # Errors
/// When the server runs already, or its files cannot be read.
pub fn has_people(data: &Path) -> Result<bool> {
    folder(data)?;
    let store = store::Store::open(&data.join("server.db"))?;
    Ok(!store.people()?.is_empty())
}

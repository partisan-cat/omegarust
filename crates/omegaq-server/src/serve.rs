// SPDX-License-Identifier: GPL-3.0-or-later
//! The connections: how many there may be, how they are secured, and how the server starts and stops.

use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use hyper::server::conn::http1;
use hyper_util::rt::{TokioIo, TokioTimer};
use omegaq_core::{Error, Result};
use rustls::ServerConfig;
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::{TcpListener, TcpStream},
    runtime::Runtime,
    sync::watch,
};
use tokio_rustls::TlsAcceptor;
use tower_service::Service;

use crate::{Options, Server, certificate, forgetting, http, limits::network, open};

/// The most connections, and the most of them from one address.
pub const CONNECTIONS: u32 = 900;
const FROM_ADDRESS: usize = 300;
/// How long a connection may take to say what it wants, also between two requests.
const HEADERS_TIME: Duration = Duration::from_secs(15);
const HEADERS: usize = 64;
/// How often it looks whether it is time for a backup.
const LOOK: Duration = Duration::from_mins(1);
const HEADERS_SIZE: usize = 32 * 1024;

/// A server that runs.
pub struct Running {
    server: Arc<Server>,
    runtime: Option<Runtime>,
    stop: watch::Sender<bool>,
    address: SocketAddr,
}

/// How each address of this computer is secured.
struct Secured {
    given: Option<Arc<ServerConfig>>,
    own: Mutex<HashMap<IpAddr, Arc<ServerConfig>>>,
}

impl Secured {
    fn at(&self, server: &Server, at: IpAddr) -> Result<Option<Arc<ServerConfig>>> {
        if let Some(given) = &self.given {
            return Ok(Some(Arc::clone(given)));
        }
        let Some(authority) = &server.authority else {
            return Ok(None);
        };
        let mut own = self.own.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(config) = own.get(&at) {
            return Ok(Some(Arc::clone(config)));
        }
        let config = Arc::new(certificate::own(authority, at)?);
        own.insert(at, Arc::clone(&config));
        Ok(Some(config))
    }
}

async fn talk(
    server: &Arc<Server>,
    peer: IpAddr,
    io: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
    mut stop: watch::Receiver<bool>,
) {
    let router = http::router(server, peer);
    let answer =
        hyper::service::service_fn(move |request: hyper::Request<hyper::body::Incoming>| {
            let mut router = router.clone();
            router.call(request.map(axum::body::Body::new))
        });
    let connection = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(HEADERS_TIME)
        .max_headers(HEADERS)
        .max_buf_size(HEADERS_SIZE)
        .serve_connection(TokioIo::new(io), answer);
    let mut connection = std::pin::pin!(connection);
    tokio::select! {
        _ = connection.as_mut() => {}
        _ = stop.changed() => {
            // what is being answered is finished
            connection.as_mut().graceful_shutdown();
            let _ = tokio::time::timeout(Duration::from_secs(5), connection).await;
        }
    }
}

async fn connect(
    server: Arc<Server>,
    secured: Arc<Secured>,
    stream: TcpStream,
    peer: IpAddr,
    stop: watch::Receiver<bool>,
) {
    let _ = stream.set_nodelay(true);
    let at = stream.local_addr().map_or(peer, |a| a.ip().to_canonical());
    match secured.at(&server, at) {
        Ok(None) => talk(&server, peer, stream, stop).await,
        Ok(Some(config)) => {
            let hand = TlsAcceptor::from(config).accept(stream);
            if let Ok(Ok(stream)) = tokio::time::timeout(HEADERS_TIME, hand).await {
                talk(&server, peer, stream, stop).await;
            }
        }
        Err(e) => server.log.wrong(&e.to_string()),
    }
}

async fn listen(
    server: Arc<Server>,
    secured: Arc<Secured>,
    listener: TcpListener,
    mut stop: watch::Receiver<bool>,
) {
    let mut tidy = tokio::time::interval(Duration::from_hours(6));
    loop {
        let (stream, peer) = tokio::select! {
            _ = stop.changed() => return,
            _ = tidy.tick() => {
                let server = Arc::clone(&server);
                tokio::task::spawn_blocking(move || server.store.tidy());
                continue;
            }
            next = listener.accept() => match next {
                Ok(next) => next,
                Err(_) => {
                    // no more files can be open: in a moment there are again
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                }
            },
        };
        let peer = peer.ip().to_canonical();
        // a proxy brings everybody from one address
        let most = if server.options.behind_proxy {
            CONNECTIONS as usize
        } else {
            FROM_ADDRESS
        };
        let Some(one) = server.connections.one(network(peer), most) else {
            continue;
        };
        let Ok(place) = Arc::clone(&server.lines).try_acquire_owned() else {
            continue;
        };
        let (server, secured, stop) = (Arc::clone(&server), Arc::clone(&secured), stop.clone());
        tokio::spawn(async move {
            connect(server, secured, stream, peer, stop).await;
            drop((one, place));
        });
    }
}

/// Makes the backups, beside everything else.
async fn keep(server: Arc<Server>, mut stop: watch::Receiver<bool>) {
    // not at once: whoever starts the server first wants to use it
    let begin = tokio::time::Instant::now() + LOOK;
    let mut time = tokio::time::interval_at(begin, LOOK);
    loop {
        tokio::select! {
            _ = stop.changed() => return,
            _ = time.tick() => {}
            () = server.backups.wake.notified() => {}
        }
        let own = Arc::clone(&server);
        let work = move || {
            // first, so that the name is in no new backup
            forgetting::work(&own);
            own.backups.work(&own);
        };
        let _ = tokio::task::spawn_blocking(work).await;
    }
}

impl Running {
    /// Starts a server. It runs until [`Self::stop`], or until this goes.
    ///
    /// # Errors
    /// When its files cannot be opened or its address is taken.
    pub fn start(options: &Options) -> Result<Self> {
        let server = Arc::new(open(options)?);
        let given = match &options.certificate {
            Some((all, key)) => Some(Arc::new(certificate::given(all, key)?)),
            None => None,
        };
        let secured = Arc::new(Secured {
            given,
            own: Mutex::default(),
        });
        let taken = |e: std::io::Error| Error::new("server.address", &[&options.address, &e]);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(taken)?;
        let listener = runtime
            .block_on(TcpListener::bind(options.address))
            .map_err(taken)?;
        let address = listener.local_addr().map_err(taken)?;
        server.log.did(&format!(
            "version {} begins at {address}",
            env!("CARGO_PKG_VERSION")
        ));
        let (stop, stopped) = watch::channel(false);
        runtime.spawn(keep(Arc::clone(&server), stopped.clone()));
        runtime.spawn(listen(Arc::clone(&server), secured, listener, stopped));
        Ok(Self {
            server,
            runtime: Some(runtime),
            stop,
            address,
        })
    }

    /// Where it is, with the port that it has got.
    #[must_use]
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// What people compare when they connect for the first time; `None`: an authority says who it is.
    #[must_use]
    pub fn fingerprint(&self) -> Option<String> {
        let own = self.server.authority.as_ref()?;
        Some(crate::fingerprint(own.der()))
    }

    /// Waits until somebody presses Ctrl+C, or the computer asks for the end.
    pub fn wait(&self) {
        let Some(runtime) = &self.runtime else {
            return;
        };
        runtime.block_on(async {
            #[cfg(unix)]
            {
                use tokio::signal::unix::{SignalKind, signal};
                if let Ok(mut end) = signal(SignalKind::terminate()) {
                    tokio::select! {
                        _ = end.recv() => {}
                        _ = tokio::signal::ctrl_c() => {}
                    }
                    return;
                }
            }
            let _ = tokio::signal::ctrl_c().await;
        });
    }

    /// Ends it: what is being answered is finished, and everything is in its files.
    pub fn stop(mut self) {
        self.end();
    }

    fn end(&mut self) {
        let _ = self.stop.send(true);
        self.server.backups.end();
        if let Some(runtime) = self.runtime.take() {
            let lines = Arc::clone(&self.server.lines);
            // until the last connection has ended
            runtime.block_on(async {
                let all = lines.acquire_many(CONNECTIONS);
                let _ = tokio::time::timeout(Duration::from_secs(6), all).await;
            });
            runtime.shutdown_timeout(Duration::from_secs(10));
            self.server.projects.close_all();
            self.server.log.did("ends");
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.end();
    }
}

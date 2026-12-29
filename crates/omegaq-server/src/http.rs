// SPDX-License-Identifier: GPL-3.0-or-later
//! Requests and answers: how they are read, and how much of each there may be.

use std::{
    net::IpAddr,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};

use axum::{
    Router,
    body::{Body, Bytes},
    extract::{RawPathParams, Request},
    http::{HeaderValue, Response, StatusCode, header},
    routing::{MethodFilter, on},
};
use http_body_util::BodyExt;
use hyper::body::Frame;
use omegaq_core::{Error, wire};
use serde::{Serialize, de::DeserializeOwned};
use tokio::{
    fs::File,
    io::{AsyncRead, AsyncWriteExt, ReadBuf},
};

use crate::{
    Server, gate,
    routes::{ROUTES, Route},
};

/// The most bytes of a request that is no file.
const JSON: usize = 1024 * 1024;
/// How long such a request may take to come.
const JSON_TIME: Duration = Duration::from_secs(20);
/// After so many bytes of a file it is seen whether there is still room.
const ROOM: u64 = 64 * 1024 * 1024;
/// How long the next part of a file may take to come.
const PART_TIME: Duration = Duration::from_secs(30);
/// How long a request waits for its turn.
const TURN: Duration = Duration::from_secs(10);
/// The most requests that one account makes at the same time.
const PER_ACCOUNT: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    Delete,
}

impl Method {
    fn filter(self) -> MethodFilter {
        match self {
            Self::Get => MethodFilter::GET,
            Self::Post => MethodFilter::POST,
            Self::Put => MethodFilter::PUT,
            Self::Delete => MethodFilter::DELETE,
        }
    }
}

/// What a request brings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Takes {
    Nothing,
    Json,
    File,
}

/// A request, read.
pub struct Call {
    pub address: IpAddr,
    pub token: Option<String>,
    parts: Vec<(String, String)>,
    from: usize,
    body: Bytes,
    file: Option<Arriving>,
}

impl Call {
    /// A part of the address.
    #[must_use]
    pub fn part(&self, name: &str) -> Option<&str> {
        let found = self.parts.iter().find(|(n, _)| n == name);
        found.map(|(_, value)| value.as_str())
    }

    /// A part of the address that is a number, as all of them are but the languages. No name and no path is ever one.
    #[must_use]
    pub fn number(&self, name: &str) -> Option<i64> {
        self.part(name)?.parse().ok()
    }

    /// The place in a list where the answer begins.
    #[must_use]
    pub fn from(&self) -> usize {
        self.from
    }

    /// # Errors
    /// When it is not what was asked for.
    pub fn json<T: DeserializeOwned>(&self) -> Result<T, Refusal> {
        serde_json::from_slice(&self.body).map_err(|_| Refusal::new(400, "server.odd_request"))
    }

    /// The file that came.
    ///
    /// # Errors
    /// When none did.
    pub fn file(&self) -> Result<&Path, Refusal> {
        let file = self.file.as_ref().map(|f| f.0.as_path());
        file.ok_or_else(|| Refusal::new(400, "server.odd_request"))
    }
}

/// A file on its way in or out. It goes when nobody needs it.
struct Arriving(PathBuf);

impl Drop for Arriving {
    fn drop(&mut self) {
        // it is not there any more when it has become a project
        let _ = std::fs::remove_file(&self.0);
        for beside in ["-wal", "-shm"] {
            let mut name = self.0.clone().into_os_string();
            name.push(beside);
            let _ = std::fs::remove_file(name);
        }
    }
}

enum What {
    Nothing,
    Json(Vec<u8>),
    File { path: PathBuf, stays: bool },
}

pub struct Answer(What);

impl Answer {
    #[must_use]
    pub fn json(what: &impl Serialize) -> Self {
        Self(What::Json(serde_json::to_vec(what).unwrap_or_default()))
    }

    #[must_use]
    pub fn done() -> Self {
        Self(What::Nothing)
    }

    /// A file of the server that is sent and stays.
    #[must_use]
    pub fn kept(path: PathBuf) -> Self {
        Self(What::File { path, stays: true })
    }

    /// A file that is sent and then deleted.
    #[must_use]
    pub fn file(path: PathBuf) -> Self {
        Self(What::File { path, stays: false })
    }
}

/// Why a request was refused.
#[derive(Debug)]
pub struct Refusal {
    pub status: u16,
    pub error: Error,
    /// The answer comes after this time.
    wait: Duration,
    /// What is only for the server's log.
    inside: Option<Error>,
}

impl Refusal {
    #[must_use]
    pub fn new(status: u16, key: &'static str) -> Self {
        Self {
            status,
            error: Error::new(key, &[]),
            wait: Duration::ZERO,
            inside: None,
        }
    }

    /// An error that is told as it is.
    #[must_use]
    pub fn of(status: u16, error: Error) -> Self {
        Self {
            status,
            error,
            wait: Duration::ZERO,
            inside: None,
        }
    }

    /// The same, with something for the server's log.
    #[must_use]
    pub fn with(self, inside: Error) -> Self {
        let inside = Some(inside);
        Self { inside, ..self }
    }

    #[must_use]
    pub fn after(self, wait: Duration) -> Self {
        Self { wait, ..self }
    }
}

impl From<Error> for Refusal {
    fn from(error: Error) -> Self {
        // what is told outside; everything else can name files of this computer
        let status = match error.key {
            "server.trouble" | "server.certificate" => 500,
            "server.no_segment" | "segment.missing" | "server.no_resource"
            | "server.no_document" | "server.no_picture" | "server.no_backup"
            | "server.no_project" | "server.no_update" | "lqa.gone" => 404,
            "server.too_large" => 413,
            "server.full" => 507,
            "server.update" => 426,
            "server.changed" => 409,
            "server.not_yours"
            | "server.not_allowed"
            | "server.turn"
            | "server.delivered"
            | "server.not_delivered"
            | "server.delivered_later"
            | "server.cuts_by_manager"
            | "server.export_by_manager"
            | "server.terms_are_managers" => 403,
            k if [
                "server.",
                "segment.",
                "workflow.",
                "language.",
                "concordance.",
                "cut.",
                "lqa.",
                "export.",
            ]
            .iter()
            .any(|p| k.starts_with(p)) =>
            {
                400
            }
            // about a file that somebody has sent, without its place here
            "update.not_one" => 400,
            "project.not_one" | "project.newer" | "project.old" | "project.damaged"
                if error.with.iter().all(|w| !w.contains(['/', '\\'])) =>
            {
                400
            }
            _ => 500,
        };
        if status == 500 {
            Self::new(500, "server.failed").with(error)
        } else {
            Self::of(status, error)
        }
    }
}

/// A file as the body of an answer.
struct Sent {
    file: File,
    left: u64,
    _gone: Option<Arriving>,
}

impl hyper::body::Body for Sent {
    type Data = Bytes;
    type Error = std::io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, std::io::Error>>> {
        let mut room = vec![0; 64 * 1024];
        let mut buf = ReadBuf::new(&mut room);
        match Pin::new(&mut self.file).poll_read(cx, &mut buf) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(e)) => Poll::Ready(Some(Err(e))),
            Poll::Ready(Ok(())) if buf.filled().is_empty() => Poll::Ready(None),
            Poll::Ready(Ok(())) => {
                let part = Bytes::copy_from_slice(buf.filled());
                self.left = self.left.saturating_sub(part.len() as u64);
                Poll::Ready(Some(Ok(Frame::data(part))))
            }
        }
    }

    fn size_hint(&self) -> hyper::body::SizeHint {
        hyper::body::SizeHint::with_exact(self.left)
    }
}

fn respond(status: u16, kind: &'static str, body: Body) -> Response<Body> {
    let mut out = Response::new(body);
    *out.status_mut() = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let headers = out.headers_mut();
    for (name, value) in [
        (header::CONTENT_TYPE, kind),
        // nothing of this is for a page, and nothing stays in a browser or a proxy
        (header::CACHE_CONTROL, "no-store"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; frame-ancestors 'none'",
        ),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    headers.insert(wire::SPEAKS, HeaderValue::from(wire::VERSION));
    out
}

const IS_JSON: &str = "application/json";

fn refused(refusal: Refusal) -> Response<Body> {
    let no = wire::No::from(refusal.error);
    let body = serde_json::to_vec(&no).unwrap_or_default();
    let mut out = respond(refusal.status, IS_JSON, body.into());
    if (refusal.status, no.key.as_str()) != (401, "server.wrong") && refusal.status != 401 {
        return out;
    }
    let ask = HeaderValue::from_static("Bearer");
    out.headers_mut().insert(header::WWW_AUTHENTICATE, ask);
    out
}

async fn answered(answer: Answer) -> Result<Response<Body>, Refusal> {
    let wrong = |_| Refusal::new(500, "server.failed");
    Ok(match answer.0 {
        What::Nothing => respond(200, IS_JSON, "{}".into()),
        What::Json(body) => respond(200, IS_JSON, body.into()),
        What::File { path, stays } => {
            let gone = (!stays).then(|| Arriving(path.clone()));
            let file = File::open(&path).await.map_err(wrong)?;
            let left = file.metadata().await.map_err(wrong)?.len();
            let sent = Sent {
                file,
                left,
                _gone: gone,
            };
            respond(200, "application/octet-stream", Body::new(sent))
        }
    })
}

/// Reads what is no file.
async fn read_json(body: Body) -> Result<Bytes, Refusal> {
    let limited = http_body_util::Limited::new(body, JSON);
    match tokio::time::timeout(JSON_TIME, limited.collect()).await {
        Err(_) => Err(Refusal::new(408, "server.too_slow")),
        Ok(Ok(all)) => Ok(all.to_bytes()),
        Ok(Err(e)) if e.is::<http_body_util::LengthLimitError>() => {
            Err(Refusal::new(413, "server.too_large"))
        }
        Ok(Err(_)) => Err(Refusal::new(400, "server.odd_request")),
    }
}

/// Writes a file down as it comes.
async fn read_file(server: &Server, mut body: Body) -> Result<Arriving, Refusal> {
    let wrong = |_| Refusal::new(500, "server.failed");
    let file = Arriving(server.arriving()?);
    let mut to = File::create_new(&file.0).await.map_err(wrong)?;
    let mut size: u64 = 0;
    // others bring files at the same time
    let mut look = ROOM;
    loop {
        let next = tokio::time::timeout(PART_TIME, body.frame()).await;
        let next = next.map_err(|_| Refusal::new(408, "server.too_slow"))?;
        let Some(frame) = next else { break };
        let frame = frame.map_err(|_| Refusal::new(400, "server.odd_request"))?;
        let Ok(part) = frame.into_data() else {
            continue;
        };
        size += part.len() as u64;
        if size > server.options.largest {
            return Err(Refusal::new(413, "server.too_large"));
        }
        if size > look {
            server.has_room()?;
            look = size + ROOM;
        }
        to.write_all(&part).await.map_err(wrong)?;
    }
    to.flush().await.map_err(wrong)?;
    Ok(file)
}

/// Who asks: whoever is connected, or, behind a proxy on this computer, whoever that one says.
fn address(server: &Server, peer: IpAddr, request: &Request) -> IpAddr {
    if !server.options.behind_proxy || !peer.is_loopback() {
        return peer;
    }
    let last = request
        .headers()
        .get_all("x-forwarded-for")
        .iter()
        .next_back();
    // the proxy has added the last one; what is before it can be anything
    last.and_then(|v| v.to_str().ok())
        .and_then(|v| v.rsplit(',').next()?.trim().parse().ok())
        .unwrap_or(peer)
}

/// Runs something that takes its time, beside the connections.
async fn beside<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Refusal> + Send + 'static,
) -> Result<T, Refusal> {
    let done = tokio::task::spawn_blocking(work).await;
    done.unwrap_or_else(|e| {
        let inside = Error::new("server.trouble", &[&e]);
        Err(Refusal::new(500, "server.failed").with(inside))
    })
}

/// All of a request, from its first line to its answer.
async fn serve(
    server: &Arc<Server>,
    route: &'static Route,
    peer: IpAddr,
    parts: Vec<(String, String)>,
    request: Request,
) -> Result<Response<Body>, Refusal> {
    // whoever is too old can still find out about it, and get a newer program
    let open = matches!(route.run, gate::Run::Anybody(_) | gate::Run::Early(_))
        || route.path.starts_with("/update");
    let speaks = request.headers().get(wire::SPEAKS);
    let speaks = wire::spoken(speaks.and_then(|v| v.to_str().ok()));
    if speaks < wire::OLDEST && !open {
        return Err(Refusal::new(426, "server.update"));
    }
    let bearer = request.headers().get(header::AUTHORIZATION);
    let token = bearer
        .and_then(|v| v.to_str().ok()?.strip_prefix("Bearer "))
        // ours are of 43 letters
        .filter(|t| t.len() <= 100)
        .map(str::to_owned);
    let query = request.uri().query().unwrap_or_default();
    let from = query.strip_prefix("from=").and_then(|n| n.parse().ok());
    let mut call = Call {
        address: address(server, peer, &request),
        token,
        parts,
        from: from.unwrap_or_default(),
        body: Bytes::new(),
        file: None,
    };
    let busy = |_| Refusal::new(503, "server.busy");
    // signing in has its own places, so that nobody who is in can keep the others out, nor the other way round
    let places = match route.run {
        gate::Run::Anybody(_) => &server.doors,
        _ => &server.places,
    };
    let turn = || tokio::time::timeout(TURN, places.clone().acquire_owned());
    // before anything of it is read
    let place = turn().await.map_err(|_| Refusal::new(503, "server.busy"))?;
    let place = place.map_err(busy)?;
    let known = Arc::clone(server);
    let (who, asked) = beside(move || Ok((gate::may(&known, route.run, &call)?, call))).await?;
    call = asked;
    drop(place);
    let _one = match who {
        None => None,
        Some(id) => {
            let one = server.accounts.one(id, PER_ACCOUNT);
            Some(one.ok_or_else(|| Refusal::new(429, "server.too_many"))?)
        }
    };
    match route.takes {
        Takes::Nothing => {}
        Takes::Json => call.body = read_json(request.into_body()).await?,
        Takes::File => call.file = Some(read_file(server, request.into_body()).await?),
    }
    let place = turn().await.map_err(|_| Refusal::new(503, "server.busy"))?;
    let place = place.map_err(busy)?;
    let known = Arc::clone(server);
    let answer = beside(move || gate::pass(&known, route.run, &call)).await;
    drop(place);
    answered(answer?).await
}

/// The program's part of the server: each line of [`ROUTES`], and nothing else.
pub fn router(server: &Arc<Server>, peer: IpAddr) -> Router {
    let mut out = Router::new();
    for route in ROUTES {
        let server = Arc::clone(server);
        let run = move |parts: RawPathParams, request: Request| {
            let server = Arc::clone(&server);
            async move {
                let parts = parts
                    .iter()
                    .map(|(n, v)| (n.to_owned(), v.to_owned()))
                    .collect();
                // languages and numbers, and no names
                let what = format!("{} {}", request.method(), request.uri().path());
                match serve(&server, route, peer, parts, request).await {
                    Ok(answer) => answer,
                    Err(refusal) => {
                        if let Some(inside) = &refusal.inside {
                            server.log.wrong(&format!("{what}: {inside}"));
                        }
                        tokio::time::sleep(refusal.wait).await;
                        refused(refusal)
                    }
                }
            }
        };
        let path = format!("{}{}", wire::PLACE, route.path);
        out = out.route(&path, on(route.method.filter(), run));
    }
    out.fallback(|| async { refused(Refusal::new(404, "server.no_request")) })
        .method_not_allowed_fallback(|| async { refused(Refusal::new(405, "server.no_request")) })
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The server's certificate. A server without one from an authority makes its own authority, once. A program that has
//! seen its fingerprint trusts this authority for this server and nothing else. The certificates themselves are made as
//! they are needed, for whatever name or address the server is called by; so nobody has to say how it is called.

use std::{
    collections::HashMap,
    fmt::{Debug, Formatter},
    net::IpAddr,
    path::Path,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use omegaq_core::{Error, Result};
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa,
    Issuer, KeyPair, KeyUsagePurpose, SanType,
};
use rustls::{
    ServerConfig,
    crypto::ring::sign::any_supported_type,
    pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
    server::{ClientHello, ResolvesServerCert},
    sign::CertifiedKey,
};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;

const DAY: Duration = Duration::from_hours(24);
/// A certificate is good for so long, and a new one is made before.
const GOOD: Duration = Duration::from_hours(24 * 90);
const RENEWED: Duration = Duration::from_hours(24 * 30);
/// The most names that certificates are kept for.
const NAMES: usize = 200;

fn trouble(e: impl std::fmt::Display) -> Error {
    Error::new("server.certificate", &[&e])
}

/// Those that are made, by the address and the name, and since when.
type Made = HashMap<(IpAddr, String), (Arc<CertifiedKey>, Instant)>;

/// The server's own authority.
pub struct Authority {
    issuer: Issuer<'static, KeyPair>,
    der: CertificateDer<'static>,
    /// Names that people call it by, besides the address and the name that they ask for.
    names: Vec<String>,
    made: Mutex<Made>,
}

impl Debug for Authority {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "Authority({})", fingerprint(&self.der))
    }
}

/// What people compare: the SHA-256 of the authority, in groups that can be read out.
#[must_use]
pub fn fingerprint(der: &[u8]) -> String {
    omegaq_core::wire::fingerprint(&Sha256::digest(der))
}

fn authority() -> CertificateParams {
    let mut params = CertificateParams::default();
    let mut name = DistinguishedName::new();
    name.push(DnType::CommonName, "OmegaQ server");
    params.distinguished_name = name;
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let now = OffsetDateTime::now_utc();
    params.not_before = now - DAY * 2;
    params.not_after = now + DAY * 365 * 20;
    params
}

/// Writes a file that only the server's own account may read.
fn write_secret(to: &Path, text: &str) -> Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(to).map_err(trouble)?;
    file.write_all(text.as_bytes()).map_err(trouble)?;
    file.sync_all().map_err(trouble)
}

/// Its files in the server's folder.
pub const FILES: [&str; 2] = ["authority.key", "authority.pem"];

impl Authority {
    /// Reads it from a folder, or makes it there.
    ///
    /// # Errors
    /// When the files cannot be read or written. It is never made anew if a part of it is missing: every program would
    /// refuse the server then, and somebody should know why.
    pub fn open(folder: &Path, names: Vec<String>) -> Result<Self> {
        let [key_file, file] = FILES.map(|f| folder.join(f));
        if !key_file.exists() && !file.exists() {
            let key = KeyPair::generate().map_err(trouble)?;
            let own = authority().self_signed(&key).map_err(trouble)?;
            write_secret(&key_file, &key.serialize_pem())?;
            omegaq_core::files::write_whole(&file, own.pem().as_bytes())?;
        }
        let key = std::fs::read_to_string(&key_file).map_err(trouble)?;
        let key = KeyPair::from_pem(&key).map_err(trouble)?;
        let der = CertificateDer::from_pem_file(&file).map_err(trouble)?;
        Ok(Self {
            issuer: Issuer::new(authority(), key),
            der,
            names,
            made: Mutex::default(),
        })
    }

    #[must_use]
    pub fn der(&self) -> &[u8] {
        &self.der
    }

    /// A certificate for the address that somebody has reached, and the name that they called.
    fn certificate(&self, at: IpAddr, called: &str) -> Result<Arc<CertifiedKey>> {
        let place = (at, called.to_owned());
        let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((key, since)) = made.get(&place)
            && since.elapsed() < RENEWED
        {
            return Ok(Arc::clone(key));
        }
        let mut names: Vec<String> = vec!["localhost".into(), "127.0.0.1".into(), at.to_string()];
        names.extend(self.names.iter().cloned());
        if !called.is_empty() {
            names.push(called.to_owned());
        }
        names.sort();
        names.dedup();
        let mut params = CertificateParams::default();
        for name in names {
            if let Ok(address) = name.parse() {
                params.subject_alt_names.push(SanType::IpAddress(address));
            } else if let Ok(name) = name.try_into() {
                params.subject_alt_names.push(SanType::DnsName(name));
            }
        }
        let mut name = DistinguishedName::new();
        name.push(DnType::CommonName, "OmegaQ");
        params.distinguished_name = name;
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.use_authority_key_identifier_extension = true;
        let now = OffsetDateTime::now_utc();
        params.not_before = now - DAY * 2;
        params.not_after = now + GOOD;
        let key = KeyPair::generate().map_err(trouble)?;
        let one = params.signed_by(&key, &self.issuer).map_err(trouble)?;
        let key = PrivateKeyDer::try_from(key.serialize_der()).map_err(trouble)?;
        let key = any_supported_type(&key).map_err(trouble)?;
        let all = vec![one.der().clone(), self.der.clone()];
        let one = Arc::new(CertifiedKey::new(all, key));
        if made.len() >= NAMES {
            made.clear();
        }
        made.insert(place, (Arc::clone(&one), Instant::now()));
        Ok(one)
    }
}

/// Finds the certificate for a connection to one address of this computer.
#[derive(Debug)]
struct At(Arc<Authority>, IpAddr);

impl ResolvesServerCert for At {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let called = hello.server_name().unwrap_or_default().to_lowercase();
        self.0.certificate(self.1, &called).ok()
    }
}

fn versions() -> Result<rustls::ConfigBuilder<ServerConfig, rustls::server::WantsServerCert>> {
    // the other provider withstands quantum computers of the future, but its C and assembler need more tools to build
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    // 1.2 and 1.3; rustls has nothing older
    Ok(ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(trouble)?
        .with_no_client_auth())
}

/// How connections to an address of this computer are secured, with the server's own authority.
///
/// # Errors
/// Never, as far as anybody knows.
pub fn own(authority: &Arc<Authority>, at: IpAddr) -> Result<ServerConfig> {
    Ok(versions()?.with_cert_resolver(Arc::new(At(Arc::clone(authority), at))))
}

/// The same with files that an authority has given.
///
/// # Errors
/// When they cannot be read or do not belong together.
pub fn given(certificate: &Path, key: &Path) -> Result<ServerConfig> {
    let all = CertificateDer::pem_file_iter(certificate)
        .map_err(trouble)?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(trouble)?;
    let key = PrivateKeyDer::from_pem_file(key).map_err(trouble)?;
    versions()?.with_single_cert(all, key).map_err(trouble)
}

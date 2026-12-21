//! **Which certificates of a server are trusted**: one that is vouched for, as any site's is, and
//! one that the player accepted. A server at home mostly made its own, so the app asks, as a browser
//! does, and shows its SHA-256. What was accepted is kept after the server's address
//! (`https://host:8443#sha256=...`). Nothing is sent, the key neither, before that.

use std::sync::{Arc, Mutex, PoisonError};

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{
    ClientConfig, ClientConnection, DigitallySignedStruct, RootCertStore, SignatureScheme,
    StreamOwned,
};
use sha2::{Digest, Sha256};
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::{
    Buffers, ConnectProxyConnector, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout,
    TcpConnector, Transport, TransportAdapter,
};

/// What is between an address and the certificate that was accepted for it.
const MARK: &str = "#sha256=";

/// An address with the certificate that was accepted for it.
pub fn with_certificate(url: &str, sha256: &str) -> String {
    format!("{}{MARK}{sha256}", split(url).0)
}

/// An address, and the SHA-256 (in hex) of the certificate that was accepted for it.
pub fn split(url: &str) -> (&str, Option<&str>) {
    url.split_once(MARK).map_or((url, None), |(url, sha256)| (url, Some(sha256)))
}

/// The certificate that a server showed and that is not trusted yet.
pub type Unknown = Arc<Mutex<Option<String>>>;

#[derive(Debug)]
struct Verifier {
    accepted: Option<String>,
    vouched: Arc<WebPkiServerVerifier>,
    provider: Arc<CryptoProvider>,
    unknown: Unknown,
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let sha256 = Sha256::digest(certificate).iter().map(|b| format!("{b:02x}")).collect();
        if self.accepted.as_ref() == Some(&sha256) {
            return Ok(ServerCertVerified::assertion());
        }
        let vouched = self.vouched.verify_server_cert(certificate, intermediates, name, ocsp, now);
        if vouched.is_err() {
            *self.unknown.lock().unwrap_or_else(PoisonError::into_inner) = Some(sha256);
        }
        vouched
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let known = &self.provider.signature_verification_algorithms;
        verify_tls12_signature(message, certificate, signed, known)
            .or_else(|e| self.by_its_key(message, certificate, signed).ok_or(e))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let known = &self.provider.signature_verification_algorithms;
        verify_tls13_signature(message, certificate, signed, known)
            .or_else(|e| self.by_its_key(message, certificate, signed).ok_or(e))
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

impl Verifier {
    /// The server has the key of its certificate. For those that the library does not read, such as
    /// the X.509 version 1 of `openssl x509 -signkey`.
    fn by_its_key(
        &self,
        message: &[u8],
        certificate: &[u8],
        signed: &DigitallySignedStruct,
    ) -> Option<HandshakeSignatureValid> {
        let (algorithm, key) = public_key(certificate)?;
        let schemes = self.provider.signature_verification_algorithms.mapping;
        let (_, ways) = schemes.iter().find(|(scheme, _)| *scheme == signed.scheme)?;
        ways.iter()
            .filter(|way| way.public_key_alg_id().as_ref() == algorithm)
            .any(|way| way.verify_signature(key, message, signed.signature()).is_ok())
            .then(HandshakeSignatureValid::assertion)
    }
}

/// The next DER value: its tag, what it holds, and what is after it.
fn der(bytes: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = bytes.split_first()?;
    let (&first, mut rest) = rest.split_first()?;
    let mut len = usize::from(first);
    if first & 0x80 != 0 {
        let (bytes, after) = rest.split_at_checked(usize::from(first & 0x7F))?;
        if bytes.len() > 4 {
            return None;
        }
        len = bytes.iter().fold(0, |len, b| len << 8 | usize::from(*b));
        rest = after;
    }
    let (value, after) = rest.split_at_checked(len)?;
    Some((tag, value, after))
}

/// The algorithm and the bits of a certificate's public key.
fn public_key(certificate: &[u8]) -> Option<(&[u8], &[u8])> {
    let (_, whole, _) = der(certificate)?;
    let (_, mut at, _) = der(whole)?;
    // Its version is left out in version 1.
    if let (0xA0, _, after) = der(at)? {
        at = after;
    }
    // The serial number, the signature's algorithm, the issuer, the dates and the subject.
    for _ in 0..5 {
        at = der(at)?.2;
    }
    let (_, info, _) = der(at)?;
    let (_, algorithm, after) = der(info)?;
    let (_, bits, _) = der(after)?;
    Some((algorithm, bits.strip_prefix(&[0])?))
}

/// An agent that trusts those certificates, and says which other one it was shown.
/// The TLS of a connection that trusts those certificates, and says which other one it was shown.
pub fn client_config(accepted: Option<&str>) -> Result<(Arc<ClientConfig>, Unknown), String> {
    // The one that the HTTP library has.
    #[expect(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    let vouched = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
        .build()
        .map_err(|e| e.to_string())?;
    let unknown = Unknown::default();
    let verifier = Verifier {
        accepted: accepted.map(str::to_ascii_lowercase),
        vouched,
        provider: provider.clone(),
        unknown: unknown.clone(),
    };
    let tls = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    Ok((Arc::new(tls), unknown))
}

/// An agent that trusts those certificates, and says which other one it was shown.
pub fn agent(
    config: ureq::config::Config,
    accepted: Option<&str>,
) -> Result<(ureq::Agent, Unknown), String> {
    let (tls, unknown) = client_config(accepted)?;
    let connector =
        ().chain(ConnectProxyConnector::default())
            .chain(TcpConnector::default())
            .chain(Tls(tls));
    Ok((ureq::Agent::with_parts(config, connector, DefaultResolver::default()), unknown))
}

#[derive(Debug)]
struct Tls(Arc<ClientConfig>);

impl<In: Transport> Connector<In> for Tls {
    type Out = Either<In, Secure>;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<In>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        let Some(below) = chained else { return Ok(None) };
        if !details.needs_tls() || below.is_tls() {
            return Ok(Some(Either::A(below)));
        }
        let host = details.uri.host().unwrap_or_default().trim_matches(['[', ']']).to_owned();
        let name = ServerName::try_from(host).map_err(|_| ureq::Error::Tls("not a host's name"))?;
        let mut conn = ClientConnection::new(self.0.clone(), name)?;
        let mut sock = TransportAdapter::new(below.boxed(), details.current_time.clone());
        sock.set_timeout(details.timeout);
        conn.complete_io(&mut sock)?;
        let buffers = LazyBuffers::new(
            details.config.input_buffer_size(),
            details.config.output_buffer_size(),
        );
        Ok(Some(Either::B(Secure { buffers, stream: StreamOwned { conn, sock } })))
    }
}

struct Secure {
    buffers: LazyBuffers,
    stream: StreamOwned<ClientConnection, TransportAdapter>,
}

impl std::fmt::Debug for Secure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Secure").finish_non_exhaustive()
    }
}

impl Transport for Secure {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        self.stream.get_mut().set_timeout(timeout);
        let output = &self.buffers.output()[..amount];
        std::io::Write::write_all(&mut self.stream, output)?;
        Ok(())
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        self.stream.get_mut().set_timeout(timeout);
        let input = self.buffers.input_append_buf();
        let amount = std::io::Read::read(&mut self.stream, input)?;
        self.buffers.input_appended(amount);
        Ok(amount > 0)
    }

    fn is_open(&mut self) -> bool {
        self.stream.get_mut().get_mut().is_open()
    }

    fn is_tls(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_keeps_the_certificate_that_was_accepted_for_it() {
        let marked = with_certificate("https://nas:8443", "00ff");
        assert_eq!(split(&marked), ("https://nas:8443", Some("00ff")));
        assert_eq!(with_certificate(&marked, "11"), "https://nas:8443#sha256=11");
        assert_eq!(split("http://nas:8000"), ("http://nas:8000", None));
        // It goes through a pairing key, with which the app pairs once it was accepted.
        let spec = crate::qr::parse_pairing(&format!("efk_1_2@{marked}")).expect("a pairing key");
        assert_eq!(spec.url, marked);
    }
}

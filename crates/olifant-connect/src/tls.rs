use crate::error::ConnectError;
use crate::profile::{DirectSettings, SslMode};
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, aws_lc_rs};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, ClientConfig, DigitallySignedStruct, Error as TlsError, RootCertStore, SignatureScheme};
use std::sync::Arc;

fn provider() -> Arc<CryptoProvider> {
    Arc::new(aws_lc_rs::default_provider())
}

fn read_pem_certs(path: &std::path::Path) -> Result<Vec<CertificateDer<'static>>, ConnectError> {
    let bytes = std::fs::read(path)
        .map_err(|e| ConnectError::Tls(format!("cannot read {}: {e}", path.display())))?;
    rustls_pemfile::certs(&mut bytes.as_slice())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| ConnectError::Tls(format!("bad certificate in {}: {e}", path.display())))
}

fn roots(extra: Option<&std::path::Path>) -> Result<Arc<RootCertStore>, ConnectError> {
    let mut store = RootCertStore::empty();
    store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Some(p) = extra {
        for c in read_pem_certs(p)? {
            store
                .add(c)
                .map_err(|e| ConnectError::Tls(format!("bad root certificate: {e}")))?;
        }
    }
    Ok(Arc::new(store))
}

/// Accepts any certificate: libpq `sslmode=require` without a root certificate.
#[derive(Debug)]
struct NoVerify(Arc<CryptoProvider>);

impl ServerCertVerifier for NoVerify {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, TlsError> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, TlsError> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// Verifies the chain but ignores the host name: libpq `verify-ca`.
#[derive(Debug)]
struct ChainOnly(Arc<WebPkiServerVerifier>);

impl ServerCertVerifier for ChainOnly {
    fn verify_server_cert(
        &self,
        end: &CertificateDer<'_>,
        inter: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        match self.0.verify_server_cert(end, inter, name, ocsp, now) {
            Err(TlsError::InvalidCertificate(
                CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
            )) => Ok(ServerCertVerified::assertion()),
            other => other,
        }
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, TlsError> {
        self.0.verify_tls12_signature(m, c, d)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, TlsError> {
        self.0.verify_tls13_signature(m, c, d)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_verify_schemes()
    }
}

/// Build the rustls config for a direct connection from the profile.
pub fn direct_config(d: &DirectSettings) -> Result<ClientConfig, ConnectError> {
    let p = provider();
    let builder = ClientConfig::builder_with_provider(p.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| ConnectError::Tls(e.to_string()))?;

    let builder = match d.ssl_mode {
        SslMode::Disable | SslMode::Require | SslMode::Prefer if d.ca_cert_path.is_none() => {
            builder.dangerous().with_custom_certificate_verifier(Arc::new(NoVerify(p.clone())))
        }
        SslMode::VerifyCa => {
            let v = WebPkiServerVerifier::builder_with_provider(roots(d.ca_cert_path.as_deref())?, p.clone())
                .build()
                .map_err(|e| ConnectError::Tls(e.to_string()))?;
            builder.dangerous().with_custom_certificate_verifier(Arc::new(ChainOnly(v)))
        }
        // VerifyFull, and Require/Prefer with a root certificate supplied.
        _ => builder.with_root_certificates(roots(d.ca_cert_path.as_deref())?),
    };

    match (&d.client_cert_path, &d.client_key_path) {
        (Some(c), Some(k)) => {
            let chain = read_pem_certs(c)?;
            let key_bytes = std::fs::read(k)
                .map_err(|e| ConnectError::Tls(format!("cannot read {}: {e}", k.display())))?;
            let key = rustls_pemfile::private_key(&mut key_bytes.as_slice())
                .map_err(|e| ConnectError::Tls(format!("bad client key: {e}")))?
                .ok_or_else(|| ConnectError::Tls("no private key found in client key file".into()))?;
            builder
                .with_client_auth_cert(chain, key)
                .map_err(|e| ConnectError::Tls(format!("client certificate rejected: {e}")))
        }
        _ => Ok(builder.with_no_client_auth()),
    }
}

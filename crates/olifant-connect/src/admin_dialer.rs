//! Cloud SQL dialer built directly on the Admin API, so it can reach the
//! instance's private (private services access) or Private Service Connect
//! address. The `cloud-sql-connector` crate only dials the primary public
//! address.
//!
//! It does what the Cloud SQL Auth Proxy does: generate an RSA key pair, ask
//! the Admin API to sign a short-lived client certificate for it, then open
//! mutual TLS 1.3 to port 3307 of the chosen address and verify the server
//! against the instance's own CA. A connector never creates a network path:
//! a private address is only reachable from inside, or routed to, the VPC.

use crate::error::ConnectError;
use crate::profile::IpType;
use async_trait::async_trait;
use aws_lc_rs::encoding::{AsDer as _, Pkcs8V1Der, PublicKeyX509Der};
use aws_lc_rs::rsa::{KeyPair, KeySize};
use aws_lc_rs::signature::KeyPair as _;
use rustls::RootCertStore;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

/// The port Cloud SQL's server-side proxy listens on.
pub const CLOUD_SQL_PORT: u16 = 3307;

/// Renew the certificate this long before it expires.
pub const REFRESH_MARGIN: Duration = Duration::from_secs(4 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressKind {
    Primary,
    Outgoing,
    Private,
}

/// What the Admin API says about an instance, reduced to what dialing needs.
#[derive(Debug, Clone)]
pub struct InstanceSettings {
    pub server_ca_pem: String,
    pub addresses: Vec<(AddressKind, String)>,
    /// DNS name of the Private Service Connect endpoint, when the instance has one.
    pub psc_dns_name: Option<String>,
}

/// Where to connect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Ip(IpAddr),
    Host(String),
}

/// Pick the address for the profile's IP type. The error says what the
/// instance does offer, so a wrong choice is easy to fix.
pub fn select_address(s: &InstanceSettings, want: IpType) -> Result<Target, ConnectError> {
    let find = |k: AddressKind| s.addresses.iter().find(|(kind, _)| *kind == k).map(|(_, a)| a.as_str());
    let parse = |a: &str| {
        a.parse::<IpAddr>()
            .map(Target::Ip)
            .map_err(|_| ConnectError::CloudSql(format!("the Admin API returned an invalid address `{a}`")))
    };
    match want {
        IpType::Public => match find(AddressKind::Primary) {
            Some(a) => parse(a),
            None => Err(unavailable("public", s)),
        },
        IpType::Private => match find(AddressKind::Private) {
            Some(a) => parse(a),
            None => Err(unavailable("private", s)),
        },
        IpType::PrivateServiceConnect => match s.psc_dns_name.as_deref().filter(|d| !d.is_empty()) {
            Some(d) => Ok(Target::Host(d.trim_end_matches('.').to_string())),
            None => Err(unavailable("Private Service Connect", s)),
        },
    }
}

fn unavailable(wanted: &str, s: &InstanceSettings) -> ConnectError {
    let mut offers: Vec<&str> = Vec::new();
    if s.addresses.iter().any(|(k, _)| *k == AddressKind::Primary) {
        offers.push("public");
    }
    if s.addresses.iter().any(|(k, _)| *k == AddressKind::Private) {
        offers.push("private");
    }
    if s.psc_dns_name.as_deref().is_some_and(|d| !d.is_empty()) {
        offers.push("Private Service Connect");
    }
    let offered = if offers.is_empty() { "none".to_string() } else { offers.join(", ") };
    ConnectError::IpTypeUnavailable(format!("{wanted} (this instance offers: {offered})"))
}

/// The two Admin API calls a dial needs. A trait so tests can stand in for Google.
#[async_trait]
pub trait AdminApi: Send + Sync {
    async fn connect_settings(&self) -> Result<InstanceSettings, ConnectError>;
    /// Sign a client certificate for `public_key_pem` (SubjectPublicKeyInfo).
    /// Returns the certificate as PEM.
    async fn ephemeral_cert(&self, public_key_pem: &str) -> Result<String, ConnectError>;
}

struct ConnectInfo {
    target: Target,
    config: Arc<rustls::ClientConfig>,
    refresh_at: SystemTime,
}

pub struct AdminDialer {
    api: Arc<dyn AdminApi>,
    ip_type: IpType,
    port: u16,
    key: KeyPair,
    cache: Mutex<Option<Arc<ConnectInfo>>>,
}

impl AdminDialer {
    pub fn new(api: Arc<dyn AdminApi>, ip_type: IpType) -> Result<Self, ConnectError> {
        Self::with_port(api, ip_type, CLOUD_SQL_PORT)
    }

    /// Like [`AdminDialer::new`] with another port, for tests.
    pub fn with_port(api: Arc<dyn AdminApi>, ip_type: IpType, port: u16) -> Result<Self, ConnectError> {
        let key = KeyPair::generate(KeySize::Rsa2048)
            .map_err(|_| ConnectError::CloudSql("could not generate an RSA key".into()))?;
        Ok(Self { api, ip_type, port, key, cache: Mutex::new(None) })
    }

    async fn fetch(&self) -> Result<ConnectInfo, ConnectError> {
        let (settings, cert_pem) = {
            let public_pem = self.public_key_pem()?;
            let (s, c) = tokio::join!(self.api.connect_settings(), self.api.ephemeral_cert(&public_pem));
            (s?, c?)
        };
        let target = select_address(&settings, self.ip_type)?;
        let ca = parse_cert(&settings.server_ca_pem, "server CA")?;
        let client = parse_cert(&cert_pem, "client")?;
        let not_after = not_after(&client)?;
        let key_der: Pkcs8V1Der<'static> = self.key.as_der().map_err(|_| ConnectError::CloudSql("could not encode the RSA key".into()))?;
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key_der.as_ref().to_vec()));
        let config = build_config(ca, client, key)?;
        Ok(ConnectInfo {
            target,
            config: Arc::new(config),
            refresh_at: not_after.checked_sub(REFRESH_MARGIN).unwrap_or(not_after),
        })
    }

    fn public_key_pem(&self) -> Result<String, ConnectError> {
        let der: PublicKeyX509Der<'static> = self
            .key
            .public_key()
            .as_der()
            .map_err(|_| ConnectError::CloudSql("could not encode the RSA public key".into()))?;
        pem_rfc7468::encode_string("PUBLIC KEY", pem_rfc7468::LineEnding::LF, der.as_ref())
            .map_err(|_| ConnectError::CloudSql("could not encode the RSA public key".into()))
    }

    async fn info(&self, force: bool) -> Result<Arc<ConnectInfo>, ConnectError> {
        let mut cache = self.cache.lock().await;
        if !force && let Some(i) = cache.as_ref() && SystemTime::now() < i.refresh_at {
            return Ok(i.clone());
        }
        let fresh = Arc::new(self.fetch().await?);
        *cache = Some(fresh.clone());
        Ok(fresh)
    }

    async fn open(&self, info: &ConnectInfo) -> Result<TlsStream<TcpStream>, ConnectError> {
        let (tcp, name) = match &info.target {
            Target::Ip(ip) => (
                TcpStream::connect((*ip, self.port)).await,
                ServerName::IpAddress((*ip).into()),
            ),
            Target::Host(h) => (
                TcpStream::connect((h.as_str(), self.port)).await,
                ServerName::try_from(h.clone())
                    .map_err(|_| ConnectError::CloudSql(format!("`{h}` is not a valid DNS name")))?,
            ),
        };
        let tcp = tcp.map_err(|e| self.unreachable(info, e))?;
        let _ = tcp.set_nodelay(true);
        TlsConnector::from(info.config.clone())
            .connect(name, tcp)
            .await
            .map_err(|e| ConnectError::Tls(format!("handshake with the instance failed: {e}")))
    }

    fn unreachable(&self, info: &ConnectInfo, e: std::io::Error) -> ConnectError {
        let what = match &info.target {
            Target::Ip(ip) => format!("{ip}:{}", self.port),
            Target::Host(h) => format!("{h}:{}", self.port),
        };
        match self.ip_type {
            IpType::Public => ConnectError::Network(format!("{what}: {e}")),
            other => ConnectError::PrivateAddressUnreachable(format!("{} ({what}: {e})", other.label())),
        }
    }

    /// Open a stream. If opening fails, the cached settings may be stale (a
    /// failover, a rotated CA), so fetch fresh ones and try once more.
    pub async fn dial(&self) -> Result<TlsStream<TcpStream>, ConnectError> {
        let info = self.info(false).await?;
        match self.open(&info).await {
            Ok(s) => Ok(s),
            Err(first) => {
                let info = self.info(true).await?;
                self.open(&info).await.map_err(|_| first)
            }
        }
    }
}

fn parse_cert(pem: &str, what: &str) -> Result<CertificateDer<'static>, ConnectError> {
    CertificateDer::from_pem_slice(pem.as_bytes())
        .map_err(|e| ConnectError::CloudSql(format!("the Admin API returned an unreadable {what} certificate: {e}")))
}

fn not_after(cert: &CertificateDer<'_>) -> Result<SystemTime, ConnectError> {
    let (_, parsed) = x509_parser::parse_x509_certificate(cert)
        .map_err(|_| ConnectError::CloudSql("could not read the client certificate".into()))?;
    let secs = u64::try_from(parsed.validity().not_after.timestamp())
        .map_err(|_| ConnectError::CloudSql("the client certificate expiry is out of range".into()))?;
    Ok(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
}

/// Verifies the server chain against the instance CA only. The server
/// certificate's name is not the address, and no other server can hold a
/// certificate signed by this instance's CA.
#[derive(Debug)]
struct InstanceCaVerifier {
    provider: Arc<rustls::crypto::CryptoProvider>,
    roots: Arc<RootCertStore>,
}

impl ServerCertVerifier for InstanceCaVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let cert = rustls::server::ParsedCertificate::try_from(end_entity)?;
        rustls::client::verify_server_cert_signed_by_trust_anchor(
            &cert,
            &self.roots,
            intermediates,
            now,
            self.provider.signature_verification_algorithms.all,
        )?;
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::PeerIncompatible(rustls::PeerIncompatible::ServerTlsVersionIsDisabledByOurConfig))
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.provider.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

fn build_config(
    ca: CertificateDer<'static>,
    client: CertificateDer<'static>,
    key: PrivateKeyDer<'static>,
) -> Result<rustls::ClientConfig, ConnectError> {
    let mut roots = RootCertStore::empty();
    roots.add(ca).map_err(|e| ConnectError::Tls(format!("bad instance CA certificate: {e}")))?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = InstanceCaVerifier { provider: provider.clone(), roots: Arc::new(roots) };
    rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| ConnectError::Tls(e.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_client_auth_cert(vec![client], key)
        .map_err(|e| ConnectError::Tls(format!("client certificate rejected: {e}")))
}

// ---- the real Admin API ---------------------------------------------------

/// Google's Cloud SQL Admin API through `google-cloud-sql-v1`.
pub struct GoogleAdmin {
    client: google_cloud_sql_v1::client::SqlConnectService,
    project: String,
    instance: String,
}

impl GoogleAdmin {
    pub fn new(client: google_cloud_sql_v1::client::SqlConnectService, project: &str, instance: &str) -> Self {
        Self { client, project: project.into(), instance: instance.into() }
    }

    fn classify(&self, e: &google_cloud_sql_v1::Error) -> ConnectError {
        crate::cloudsql::classify_api_failure(&self.project, &self.instance, e.http_status_code(), &e.to_string())
    }
}

#[async_trait]
impl AdminApi for GoogleAdmin {
    async fn connect_settings(&self) -> Result<InstanceSettings, ConnectError> {
        use google_cloud_sql_v1::model::SqlIpAddressType as T;
        use google_cloud_sql_v1::model::dns_name_mapping::ConnectionType as C;
        let s = self
            .client
            .get_connect_settings()
            .set_project(&self.project)
            .set_instance(&self.instance)
            .send()
            .await
            .map_err(|e| self.classify(&e))?;
        let ca = s
            .server_ca_cert
            .map(|c| c.cert)
            .filter(|c| !c.is_empty())
            .ok_or_else(|| ConnectError::CloudSql("the Admin API returned no server CA certificate".into()))?;
        let addresses = s
            .ip_addresses
            .iter()
            .filter_map(|m| {
                let k = match m.r#type {
                    T::Primary => AddressKind::Primary,
                    T::Outgoing => AddressKind::Outgoing,
                    T::Private => AddressKind::Private,
                    _ => return None,
                };
                Some((k, m.ip_address.clone()))
            })
            .collect();
        // Private Service Connect is reached by DNS name. Prefer the explicit
        // PSC mapping, fall back to the instance's `dns_name` when PSC is on.
        let psc_dns_name = s
            .dns_names
            .iter()
            .find(|d| d.connection_type == C::PrivateServiceConnect && !d.name.is_empty())
            .map(|d| d.name.clone())
            .or_else(|| (s.psc_enabled && !s.dns_name.is_empty()).then(|| s.dns_name.clone()));
        Ok(InstanceSettings { server_ca_pem: ca, addresses, psc_dns_name })
    }

    async fn ephemeral_cert(&self, public_key_pem: &str) -> Result<String, ConnectError> {
        let r = self
            .client
            .generate_ephemeral_cert()
            .set_project(&self.project)
            .set_instance(&self.instance)
            .set_public_key(public_key_pem)
            .send()
            .await
            .map_err(|e| self.classify(&e))?;
        r.ephemeral_cert
            .map(|c| c.cert)
            .filter(|c| !c.is_empty())
            .ok_or_else(|| ConnectError::CloudSql("the Admin API returned no client certificate".into()))
    }
}

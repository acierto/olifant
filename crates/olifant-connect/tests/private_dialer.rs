//! The Admin-API dialer against a fake Admin API and a local TLS server that
//! stands in for the Cloud SQL instance (it requires a client certificate).
use async_trait::async_trait;
use olifant_connect::ConnectError;
use olifant_connect::IpType;
use olifant_connect::admin_dialer::*;
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair, SubjectPublicKeyInfo};
use rustls::RootCertStore;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

struct Ca {
    issuer: Issuer<'static, KeyPair>,
    pem: String,
    der: CertificateDer<'static>,
}

fn make_ca(name: &str) -> Ca {
    let mut params = CertificateParams::new(vec![]).unwrap();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.distinguished_name.push(rcgen::DnType::CommonName, name);
    let key = KeyPair::generate().unwrap();
    let cert = params.self_signed(&key).unwrap();
    Ca { pem: cert.pem(), der: cert.der().clone(), issuer: Issuer::new(params, key) }
}

struct FakeAdmin {
    issuer: Issuer<'static, KeyPair>,
    /// The CA the API reports as the instance's server CA.
    reported_ca_pem: String,
    addresses: Vec<(AddressKind, String)>,
    psc: Option<String>,
    cert_lifetime: Duration,
    settings_calls: AtomicUsize,
    cert_calls: AtomicUsize,
}

#[async_trait]
impl AdminApi for FakeAdmin {
    async fn connect_settings(&self) -> Result<InstanceSettings, ConnectError> {
        self.settings_calls.fetch_add(1, Ordering::SeqCst);
        Ok(InstanceSettings {
            server_ca_pem: self.reported_ca_pem.clone(),
            addresses: self.addresses.clone(),
            psc_dns_name: self.psc.clone(),
        })
    }
    async fn ephemeral_cert(&self, public_key_pem: &str) -> Result<String, ConnectError> {
        self.cert_calls.fetch_add(1, Ordering::SeqCst);
        // The dialer must send a real SubjectPublicKeyInfo PEM.
        assert!(public_key_pem.starts_with("-----BEGIN PUBLIC KEY-----"));
        let spki = SubjectPublicKeyInfo::from_pem(public_key_pem).expect("valid public key");
        let mut p = CertificateParams::new(vec![]).unwrap();
        let now = time::OffsetDateTime::now_utc();
        p.not_before = now - time::Duration::minutes(1);
        p.not_after = now + self.cert_lifetime;
        Ok(p.signed_by(&spki, &self.issuer).unwrap().pem())
    }
}

/// A TLS server that requires a client certificate signed by `client_ca`
/// and answers "pong" to anything it reads. Returns its address and a
/// counter of handshakes that presented a client certificate.
async fn start_server(server_ca: &Ca, client_ca_der: CertificateDer<'static>) -> (SocketAddr, Arc<AtomicUsize>) {
    let key = KeyPair::generate().unwrap();
    let mut p = CertificateParams::new(vec!["localhost".into(), "127.0.0.1".into()]).unwrap();
    p.distinguished_name.push(rcgen::DnType::CommonName, "project:instance");
    let cert = p.signed_by(&key, &server_ca.issuer).unwrap();

    let mut roots = RootCertStore::empty();
    roots.add(client_ca_der).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = rustls::server::WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider.clone())
        .build()
        .unwrap();
    let cfg = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_client_cert_verifier(verifier)
        .with_single_cert(
            vec![cert.der().clone()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
        )
        .unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(cfg));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(AtomicUsize::new(0));
    let seen2 = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else { break };
            let acceptor = acceptor.clone();
            let seen = seen2.clone();
            tokio::spawn(async move {
                let Ok(mut tls) = acceptor.accept(tcp).await else { return };
                if tls.get_ref().1.peer_certificates().is_some() {
                    seen.fetch_add(1, Ordering::SeqCst);
                }
                let mut buf = [0u8; 4];
                if tls.read_exact(&mut buf).await.is_ok() {
                    let _ = tls.write_all(b"pong").await;
                    let _ = tls.flush().await;
                }
            });
        }
    });
    (addr, seen)
}

struct Setup {
    admin: Arc<FakeAdmin>,
    addr: SocketAddr,
    handshakes: Arc<AtomicUsize>,
}

async fn setup(lifetime: Duration, ip: AddressKind, psc: Option<&str>) -> Setup {
    let ca = make_ca("instance CA");
    let (addr, handshakes) = start_server(&ca, ca.der.clone()).await;
    let admin = Arc::new(FakeAdmin {
        reported_ca_pem: ca.pem.clone(),
        issuer: ca.issuer,
        addresses: vec![(ip, addr.ip().to_string())],
        psc: psc.map(String::from),
        cert_lifetime: lifetime,
        settings_calls: AtomicUsize::new(0),
        cert_calls: AtomicUsize::new(0),
    });
    Setup { admin, addr, handshakes }
}

async fn ping(d: &AdminDialer) -> Result<String, ConnectError> {
    let mut s = d.dial().await?;
    s.write_all(b"ping").await.unwrap();
    s.flush().await.unwrap();
    let mut out = [0u8; 4];
    s.read_exact(&mut out).await.unwrap();
    Ok(String::from_utf8(out.to_vec()).unwrap())
}

const HOUR: Duration = Duration::from_secs(3600);

#[tokio::test]
async fn private_address_dial_uses_mutual_tls() {
    let s = setup(HOUR, AddressKind::Private, None).await;
    let d = AdminDialer::with_port(s.admin.clone(), IpType::Private, s.addr.port()).unwrap();
    assert_eq!(ping(&d).await.unwrap(), "pong");
    assert_eq!(s.handshakes.load(Ordering::SeqCst), 1, "the server saw a client certificate");
}

#[tokio::test]
async fn private_service_connect_dials_the_dns_name() {
    // No IP addresses at all: only the PSC DNS name is offered.
    let s = setup(HOUR, AddressKind::Outgoing, Some("localhost.")).await;
    let d = AdminDialer::with_port(s.admin.clone(), IpType::PrivateServiceConnect, s.addr.port()).unwrap();
    assert_eq!(ping(&d).await.unwrap(), "pong");
}

#[tokio::test]
async fn a_server_not_signed_by_the_instance_ca_is_refused() {
    let real = make_ca("real CA");
    let impostor = make_ca("impostor CA");
    // The server's certificate comes from the impostor, but the API reports the real CA.
    let (addr, _) = start_server(&impostor, real.der.clone()).await;
    let admin = Arc::new(FakeAdmin {
        reported_ca_pem: real.pem.clone(),
        issuer: real.issuer,
        addresses: vec![(AddressKind::Private, addr.ip().to_string())],
        psc: None,
        cert_lifetime: HOUR,
        settings_calls: AtomicUsize::new(0),
        cert_calls: AtomicUsize::new(0),
    });
    let d = AdminDialer::with_port(admin, IpType::Private, addr.port()).unwrap();
    let err = d.dial().await.err().unwrap();
    assert!(matches!(err, ConnectError::Tls(_)), "{err:?}");
}

#[tokio::test]
async fn the_certificate_is_reused_until_it_nears_expiry() {
    let s = setup(HOUR, AddressKind::Private, None).await;
    let d = AdminDialer::with_port(s.admin.clone(), IpType::Private, s.addr.port()).unwrap();
    ping(&d).await.unwrap();
    ping(&d).await.unwrap();
    ping(&d).await.unwrap();
    assert_eq!(s.admin.cert_calls.load(Ordering::SeqCst), 1);
    assert_eq!(s.admin.settings_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_certificate_inside_the_refresh_margin_is_renewed_before_use() {
    // Valid for 2 minutes, but the margin is 4: every dial fetches a new one.
    let s = setup(Duration::from_secs(120), AddressKind::Private, None).await;
    let d = AdminDialer::with_port(s.admin.clone(), IpType::Private, s.addr.port()).unwrap();
    ping(&d).await.unwrap();
    ping(&d).await.unwrap();
    assert_eq!(s.admin.cert_calls.load(Ordering::SeqCst), 2);
    assert_eq!(s.handshakes.load(Ordering::SeqCst), 2, "both connections worked");
}

#[tokio::test]
async fn an_unreachable_private_address_says_a_vpn_or_bastion_is_needed() {
    let s = setup(HOUR, AddressKind::Private, None).await;
    // Nothing listens on this port.
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port();
    let d = AdminDialer::with_port(s.admin.clone(), IpType::Private, closed).unwrap();
    let err = d.dial().await.err().unwrap();
    assert!(matches!(err, ConnectError::PrivateAddressUnreachable(_)), "{err:?}");
    assert!(err.to_string().contains("VPN or bastion"));
    // A failed open refetches the settings once and retries.
    assert_eq!(s.admin.settings_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn an_unreachable_public_address_is_a_plain_network_error() {
    let s = setup(HOUR, AddressKind::Primary, None).await;
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port();
    let d = AdminDialer::with_port(s.admin.clone(), IpType::Public, closed).unwrap();
    assert!(matches!(d.dial().await.err().unwrap(), ConnectError::Network(_)));
}

fn settings(addrs: &[(AddressKind, &str)], psc: Option<&str>) -> InstanceSettings {
    InstanceSettings {
        server_ca_pem: String::new(),
        addresses: addrs.iter().map(|(k, a)| (*k, a.to_string())).collect(),
        psc_dns_name: psc.map(String::from),
    }
}

#[test]
fn each_ip_type_picks_its_own_address() {
    let s = settings(&[(AddressKind::Primary, "34.1.2.3"), (AddressKind::Private, "10.0.0.5")], Some("abc.europe-west4.sql.goog."));
    assert_eq!(select_address(&s, IpType::Public).unwrap(), Target::Ip("34.1.2.3".parse().unwrap()));
    assert_eq!(select_address(&s, IpType::Private).unwrap(), Target::Ip("10.0.0.5".parse().unwrap()));
    assert_eq!(
        select_address(&s, IpType::PrivateServiceConnect).unwrap(),
        Target::Host("abc.europe-west4.sql.goog".into()),
        "the trailing dot is dropped"
    );
}

#[test]
fn outgoing_addresses_are_never_dialed() {
    let s = settings(&[(AddressKind::Outgoing, "35.9.9.9")], None);
    for t in [IpType::Public, IpType::Private, IpType::PrivateServiceConnect] {
        assert!(select_address(&s, t).is_err(), "{t:?}");
    }
}

#[test]
fn a_missing_address_type_names_what_the_instance_offers() {
    let s = settings(&[(AddressKind::Primary, "34.1.2.3")], None);
    let e = select_address(&s, IpType::Private).unwrap_err().to_string();
    assert!(e.contains("private") && e.contains("offers: public"), "{e}");
    let e = select_address(&settings(&[], None), IpType::Public).unwrap_err().to_string();
    assert!(e.contains("offers: none"), "{e}");
    let e = select_address(&s, IpType::PrivateServiceConnect).unwrap_err().to_string();
    assert!(e.contains("Private Service Connect"), "{e}");
}

#[test]
fn an_empty_psc_name_counts_as_missing() {
    let s = settings(&[(AddressKind::Private, "10.0.0.5")], Some(""));
    assert!(select_address(&s, IpType::PrivateServiceConnect).is_err());
}

#[test]
fn a_garbled_address_is_reported_not_panicked_on() {
    let s = settings(&[(AddressKind::Private, "not-an-ip")], None);
    assert!(matches!(select_address(&s, IpType::Private), Err(ConnectError::CloudSql(_))));
}

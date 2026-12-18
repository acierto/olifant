//! Direct connections against the Docker fixtures (`scripts/fixture-up.sh`).
#![cfg(feature = "docker-tests")]

use olifant_connect::*;
use std::time::{Duration, Instant};

const PLAIN_PORT: u16 = 55432;
const TLS_PORT: u16 = 55433;

fn cert_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docker/ca.crt")
}

fn profile(port: u16, ssl: SslMode) -> Profile {
    let mut p = Profile::new_direct("fixture", "olifant");
    p.database = "olifant".into();
    p.mode = ConnectionMode::Direct(DirectSettings {
        host: "127.0.0.1".into(),
        port,
        ssl_mode: ssl,
        ..Default::default()
    });
    p
}

async fn open(p: &Profile, pw: Option<&str>) -> Result<Connection, ConnectError> {
    let d = build_dialer(p.clone()).await?;
    connect(d.clone(), p.clone(), None, pw.map(String::from), std::future::pending()).await
}

#[tokio::test]
async fn plain_connection_works() {
    let c = open(&profile(PLAIN_PORT, SslMode::Disable), Some("olifant")).await.unwrap();
    let row = c.client.query_one("select 1 + 1", &[]).await.unwrap();
    assert_eq!(row.get::<_, i32>(0), 2);
    assert!(!c.server_version.is_empty());
}

#[tokio::test]
async fn wrong_password_shows_the_server_error() {
    let err = open(&profile(PLAIN_PORT, SslMode::Disable), Some("nope")).await.err().unwrap();
    match err {
        ConnectError::Server(m) => assert!(m.contains("password authentication failed"), "{m}"),
        other => panic!("expected a server error, got {other:?}"),
    }
}

#[tokio::test]
async fn missing_password_is_reported_before_dialing() {
    let err = open(&profile(PLAIN_PORT, SslMode::Disable), None).await.err().unwrap();
    assert!(matches!(err, ConnectError::PasswordRequired));
}

#[tokio::test]
async fn refused_port_is_a_network_error() {
    let err = open(&profile(1, SslMode::Disable), Some("x")).await.err().unwrap();
    assert!(matches!(err, ConnectError::Network(_)), "{err:?}");
}

#[tokio::test]
async fn require_uses_tls_without_verifying() {
    let c = open(&profile(TLS_PORT, SslMode::Require), Some("olifant")).await.unwrap();
    let row = c.client.query_one("select ssl from pg_stat_ssl where pid = pg_backend_pid()", &[]).await.unwrap();
    assert!(row.get::<_, bool>(0), "connection must be encrypted");
}

#[tokio::test]
async fn verify_full_fails_for_an_untrusted_certificate() {
    let err = open(&profile(TLS_PORT, SslMode::VerifyFull), Some("olifant")).await.err().unwrap();
    assert!(matches!(err, ConnectError::Tls(_)), "{err:?}");
    assert!(err.to_string().to_lowercase().contains("certificate") || err.to_string().to_lowercase().contains("unknown"), "{err}");
}

#[tokio::test]
async fn verify_ca_and_full_pass_when_the_ca_is_trusted() {
    for mode in [SslMode::VerifyCa, SslMode::VerifyFull] {
        let mut p = profile(TLS_PORT, mode);
        if let ConnectionMode::Direct(d) = &mut p.mode {
            d.ca_cert_path = Some(cert_path());
        }
        let c = open(&p, Some("olifant")).await.unwrap_or_else(|e| panic!("{mode:?}: {e}"));
        let row = c.client.query_one("select ssl from pg_stat_ssl where pid = pg_backend_pid()", &[]).await.unwrap();
        assert!(row.get::<_, bool>(0));
    }
}

#[tokio::test]
async fn host_name_is_checked_by_verify_full_but_not_verify_ca() {
    // The certificate is valid for localhost and 127.0.0.1 only. 0.0.0.0 reaches
    // the same local port but is not in the certificate.
    let mk = |mode| {
        let mut p = profile(TLS_PORT, mode);
        if let ConnectionMode::Direct(d) = &mut p.mode {
            d.host = "0.0.0.0".into();
            d.ca_cert_path = Some(cert_path());
        }
        p
    };
    let err = open(&mk(SslMode::VerifyFull), Some("olifant")).await.err().unwrap();
    assert!(matches!(err, ConnectError::Tls(_)), "{err:?}");
    open(&mk(SslMode::VerifyCa), Some("olifant")).await.expect("verify-ca ignores the host name");
}

#[tokio::test]
async fn prefer_falls_back_to_plain_on_a_non_tls_server() {
    let c = open(&profile(PLAIN_PORT, SslMode::Prefer), Some("olifant")).await.unwrap();
    let row = c.client.query_one("select ssl from pg_stat_ssl where pid = pg_backend_pid()", &[]).await.unwrap();
    assert!(!row.get::<_, bool>(0));
}

#[tokio::test]
async fn cancelling_an_unreachable_attempt_returns_quickly() {
    // 10.255.255.1 is a non-routable address: the TCP connect just hangs.
    let mut p = profile(PLAIN_PORT, SslMode::Disable);
    if let ConnectionMode::Direct(d) = &mut p.mode {
        d.host = "10.255.255.1".into();
    }
    let d = build_dialer(p.clone()).await.unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let _ = tx.send(());
    });
    let start = Instant::now();
    let r = connect(d.clone(), p.clone(), None, Some("x".into()), async { let _ = rx.await; }).await;
    assert!(matches!(r, Err(ConnectError::Cancelled)));
    assert!(start.elapsed() < Duration::from_secs(1), "took {:?}", start.elapsed());
}

#[tokio::test]
async fn a_connection_can_open_a_second_database() {
    let p = profile(PLAIN_PORT, SslMode::Disable);
    let d = build_dialer(p.clone()).await.unwrap();
    let c = connect(d.clone(), p.clone(), Some("second".into()), Some("olifant".into()), std::future::pending()).await.unwrap();
    let row = c.client.query_one("select current_database()", &[]).await.unwrap();
    assert_eq!(row.get::<_, String>(0), "second");
}

#[tokio::test]
async fn work_does_not_block_the_calling_thread() {
    // A current-thread runtime stays responsive while connecting: a ticker keeps running.
    let ticks = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let t = ticks.clone();
    let ticker = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(5)).await;
            t.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    });
    let c = open(&profile(PLAIN_PORT, SslMode::Disable), Some("olifant")).await.unwrap();
    c.client.simple_query("select pg_sleep(0.2)").await.unwrap();
    ticker.abort();
    assert!(ticks.load(std::sync::atomic::Ordering::Relaxed) >= 20);
}

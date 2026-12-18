use crate::cloudsql::CloudSqlDialer;
use crate::dialer::{Dialed, DirectDialer, Dialer, PgTls};
use crate::error::ConnectError;
use crate::profile::{ConnectionMode, Profile, SslMode};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinHandle;
use tokio_postgres::tls::MakeTlsConnect;
use tokio_postgres::{Client, Config, NoTls};
use tokio_postgres_rustls::MakeRustlsConnect;

/// How long a connection attempt may take before it fails with `Timeout`.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

/// An open Postgres connection. Dropping it closes the connection.
pub struct Connection {
    pub client: Client,
    pub server_version: String,
    task: JoinHandle<()>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Build the dialer for a profile. Cloud SQL dialers cache their certificate,
/// so callers keep one per profile and reuse it for every connection.
pub async fn build_dialer(profile: Profile) -> Result<Arc<dyn Dialer>, ConnectError> {
    profile.validate()?;
    match &profile.mode {
        ConnectionMode::Direct(d) => Ok(Arc::new(DirectDialer::new(d.clone())?)),
        ConnectionMode::CloudSql(c) => Ok(Arc::new(CloudSqlDialer::new(c.clone()).await?)),
    }
}

/// Open a connection to `database` (the profile's own database when `None`).
///
/// `cancelled` completes when the user cancels; the attempt then ends with
/// [`ConnectError::Cancelled`]. Runs on whatever runtime the caller is on and
/// never blocks a thread.
pub async fn connect(
    dialer: Arc<dyn Dialer>,
    profile: Profile,
    database: Option<String>,
    password: Option<String>,
    cancelled: impl Future<Output = ()> + Send,
) -> Result<Connection, ConnectError> {
    let attempt = connect_inner(dialer, profile, database, password);
    tokio::select! {
        r = tokio::time::timeout(CONNECT_TIMEOUT, attempt) => match r {
            Ok(r) => r,
            Err(_) => Err(ConnectError::Timeout),
        },
        _ = cancelled => Err(ConnectError::Cancelled),
    }
}

async fn connect_inner(
    dialer: Arc<dyn Dialer>,
    profile: Profile,
    database: Option<String>,
    password: Option<String>,
) -> Result<Connection, ConnectError> {
    let password = match dialer.iam_password().await? {
        Some(token) => Some(token),
        None => password,
    };
    if profile.needs_password() && password.is_none() {
        return Err(ConnectError::PasswordRequired);
    }

    let Dialed { stream, tls } = dialer.dial().await?;

    let mut cfg = Config::new();
    cfg.host(&dialer.host())
        .user(&profile.db_user())
        .dbname(database.as_deref().unwrap_or(&profile.database))
        .application_name("olifant");
    if let Some(pw) = &password {
        cfg.password(pw);
    }

    let (client, task) = match tls {
        PgTls::None => {
            cfg.ssl_mode(tokio_postgres::config::SslMode::Disable);
            let (client, conn) = cfg.connect_raw(stream, NoTls).await.map_err(ConnectError::from_pg)?;
            (client, tokio::spawn(async move { let _ = conn.await; }))
        }
        PgTls::Negotiate { config, mode } => {
            cfg.ssl_mode(match mode {
                SslMode::Disable => tokio_postgres::config::SslMode::Disable,
                SslMode::Prefer => tokio_postgres::config::SslMode::Prefer,
                _ => tokio_postgres::config::SslMode::Require,
            });
            let mut maker = MakeRustlsConnect::new((*config).clone());
            let tls = MakeTlsConnect::<crate::dialer::Stream>::make_tls_connect(&mut maker, &dialer.host())
                .map_err(|_| ConnectError::Tls("invalid host name for TLS".into()))?;
            let (client, conn) = cfg.connect_raw(stream, tls).await.map_err(ConnectError::from_pg)?;
            (client, tokio::spawn(async move { let _ = conn.await; }))
        }
    };

    let server_version = client
        .simple_query("show server_version")
        .await
        .map_err(ConnectError::from_pg)?
        .into_iter()
        .find_map(|m| match m {
            tokio_postgres::SimpleQueryMessage::Row(r) => r.get(0).map(str::to_string),
            _ => None,
        })
        .unwrap_or_default();
    Ok(Connection { client, server_version, task })
}

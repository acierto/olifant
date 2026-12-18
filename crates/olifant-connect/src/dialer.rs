use crate::error::ConnectError;
use crate::profile::{DirectSettings, SslMode};
use crate::tls;
use async_trait::async_trait;
use std::sync::Arc;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;

/// The byte stream a connection runs over. A concrete type rather than a
/// boxed trait object, so futures built on it stay provably `Send`.
pub enum Stream {
    Tcp(TcpStream),
    /// Already encrypted by the Cloud SQL connector.
    Tls(Box<tokio_rustls::client::TlsStream<TcpStream>>),
}

impl AsyncRead for Stream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Stream::Tcp(s) => Pin::new(s).poll_read(cx, buf),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Stream {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Stream::Tcp(s) => Pin::new(s).poll_write(cx, buf),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_write(cx, buf),
        }
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Stream::Tcp(s) => Pin::new(s).poll_flush(cx),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_flush(cx),
        }
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Stream::Tcp(s) => Pin::new(s).poll_shutdown(cx),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
        }
    }
}

/// TLS that `tokio-postgres` itself negotiates inside the Postgres protocol.
/// Cloud SQL streams are already encrypted, so they use `None`.
#[derive(Clone)]
pub enum PgTls {
    None,
    Negotiate { config: Arc<rustls::ClientConfig>, mode: SslMode },
}

pub struct Dialed {
    pub stream: Stream,
    pub tls: PgTls,
}

/// Opens the byte stream the Postgres protocol runs over. Only
/// `olifant-connect` implements this; nothing else opens sockets.
#[async_trait]
pub trait Dialer: Send + Sync {
    async fn dial(&self) -> Result<Dialed, ConnectError>;

    /// Host name for TLS and logs.
    fn host(&self) -> String;

    /// A short-lived password for IAM login, when this dialer provides one.
    async fn iam_password(&self) -> Result<Option<String>, ConnectError> {
        Ok(None)
    }
}

pub struct DirectDialer {
    settings: DirectSettings,
    config: Option<Arc<rustls::ClientConfig>>,
}

impl DirectDialer {
    pub fn new(settings: DirectSettings) -> Result<Self, ConnectError> {
        let config = match settings.ssl_mode {
            SslMode::Disable => None,
            _ => Some(Arc::new(tls::direct_config(&settings)?)),
        };
        Ok(Self { settings, config })
    }
}

#[async_trait]
impl Dialer for DirectDialer {
    async fn dial(&self) -> Result<Dialed, ConnectError> {
        let addr = (self.settings.host.as_str(), self.settings.port);
        let tcp = TcpStream::connect(addr)
            .await
            .map_err(|e| ConnectError::Network(format!("{}:{}: {e}", addr.0, addr.1)))?;
        let _ = tcp.set_nodelay(true);
        let tls = match &self.config {
            Some(config) => PgTls::Negotiate { config: config.clone(), mode: self.settings.ssl_mode },
            None => PgTls::None,
        };
        Ok(Dialed { stream: Stream::Tcp(tcp), tls })
    }

    fn host(&self) -> String {
        self.settings.host.clone()
    }
}

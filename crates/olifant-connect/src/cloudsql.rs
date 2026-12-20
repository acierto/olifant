use crate::admin_dialer::{AdminDialer, GoogleAdmin};
use crate::dialer::{Dialed, Dialer, PgTls};
use std::sync::Arc;
use crate::error::ConnectError;
use crate::profile::{CloudSqlLogin, CloudSqlSettings, GoogleCredentials, IpType};
use async_trait::async_trait;
use google_cloud_auth::credentials::service_account::{self, AccessSpecifier};
use google_cloud_auth::credentials::{AccessTokenCredentials, Builder as CredentialsBuilder};

/// Mints Cloud SQL IAM login tokens: an OAuth access token with the login scope,
/// used as the database password. Own code, because the `cloud-sql-connector`
/// crate does not build on Windows.
struct LoginTokenSource {
    credentials: AccessTokenCredentials,
}

struct LoginToken(String);

impl LoginToken {
    fn expose(&self) -> &str {
        &self.0
    }
}

impl LoginTokenSource {
    fn new() -> Result<Self, google_cloud_auth::build_errors::Error> {
        let credentials = CredentialsBuilder::default().with_scopes([LOGIN_SCOPE]).build_access_token_credentials()?;
        Ok(Self { credentials })
    }

    fn with_credentials(credentials: AccessTokenCredentials) -> Self {
        Self { credentials }
    }

    async fn login_token(&self) -> Result<LoginToken, google_cloud_auth::errors::CredentialsError> {
        Ok(LoginToken(self.credentials.access_token().await?.token))
    }
}

const LOGIN_SCOPE: &str = "https://www.googleapis.com/auth/sqlservice.login";
/// How long to look for Google credentials before reporting them missing.
pub const CREDENTIAL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
const ADMIN_SCOPE: &str = "https://www.googleapis.com/auth/sqlservice.admin";

/// Built-in Cloud SQL connector: short-lived client certificate from the Admin
/// API, then mutual TLS straight to the instance. No proxy process.
pub struct CloudSqlDialer {
    settings: CloudSqlSettings,
    inner: Inner,
    login: Option<LoginTokenSource>,
}

/// Public addresses go through the `cloud-sql-connector` crate. Private and
/// Private Service Connect addresses need our own Admin API dialer, because
/// the crate only dials the primary public address.
enum Inner {
    #[cfg(not(windows))]
    Connector(cloud_sql_connector::Dialer),
    Admin(AdminDialer),
}

impl CloudSqlDialer {
    pub async fn new(settings: CloudSqlSettings) -> Result<Self, ConnectError> {
        // Finding credentials probes the GCE metadata server when no file exists,
        // which can take half a minute on a laptop. Give up after CREDENTIAL_TIMEOUT.
        let key = match &settings.credentials {
            GoogleCredentials::ApplicationDefault => None,
            GoogleCredentials::ServiceAccountKey { path } => Some(read_key(path)?),
        };
        let admin_creds = match &key {
            Some(k) => Some(
                service_account::Builder::new(k.clone())
                    .with_access_specifier(AccessSpecifier::from_scopes([ADMIN_SCOPE]))
                    .build()
                    .map_err(|e| ConnectError::CloudSql(format!("service-account key rejected: {e}")))?,
            ),
            None => None,
        };

        // On Windows the `cloud-sql-connector` crate is unavailable (it needs Unix sockets),
        // so every address type goes through our Admin API dialer there.
        #[cfg(not(windows))]
        let use_connector = settings.ip_type == IpType::Public;
        #[cfg(windows)]
        let use_connector = false;
        let inner = if use_connector {
            #[cfg(not(windows))]
            {
                let dialer = match admin_creds {
                    None => tokio::time::timeout(
                        CREDENTIAL_TIMEOUT,
                        cloud_sql_connector::Dialer::new(&settings.project, &settings.instance),
                    )
                    .await
                    .map_err(|_| ConnectError::MissingGoogleCredentials)?,
                    Some(c) => {
                        cloud_sql_connector::Dialer::new_with_credentials(&settings.project, &settings.instance, c).await
                    }
                }
                .map_err(|e| classify_connector_error(&settings, &e))?;
                Inner::Connector(dialer)
            }
            #[cfg(windows)]
            unreachable!("the connector is not used on Windows")
        } else {
            let builder = google_cloud_sql_v1::client::SqlConnectService::builder();
            let builder = match admin_creds {
                Some(c) => builder.with_credentials(c),
                None => builder,
            };
            let client = tokio::time::timeout(CREDENTIAL_TIMEOUT, builder.build())
                .await
                .map_err(|_| ConnectError::MissingGoogleCredentials)?
                .map_err(|e| {
                    let m = e.to_string();
                    if looks_like_missing_credentials(&m) {
                        ConnectError::MissingGoogleCredentials
                    } else {
                        ConnectError::CloudSql(m)
                    }
                })?;
            let api = Arc::new(GoogleAdmin::new(client, &settings.project, &settings.instance));
            Inner::Admin(AdminDialer::new(api, settings.ip_type)?)
        };

        let login = if settings.login == CloudSqlLogin::Iam {
            Some(match &key {
                None => LoginTokenSource::new().map_err(|_| ConnectError::MissingGoogleCredentials)?,
                Some(k) => {
                    let creds = service_account::Builder::new(k.clone())
                        .with_access_specifier(AccessSpecifier::from_scopes([LOGIN_SCOPE]))
                        .build_access_token_credentials()
                        .map_err(|e| ConnectError::CloudSql(format!("service-account key rejected: {e}")))?;
                    LoginTokenSource::with_credentials(creds)
                }
            })
        } else {
            None
        };
        Ok(Self { settings, inner, login })
    }
}

fn read_key(path: &std::path::Path) -> Result<serde_json::Value, ConnectError> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        ConnectError::InvalidProfile(format!("cannot read key file {}: {e}", path.display()))
    })?;
    serde_json::from_str(&text).map_err(|e| {
        ConnectError::InvalidProfile(format!("key file {} is not valid JSON: {e}", path.display()))
    })
}


#[async_trait]
impl Dialer for CloudSqlDialer {
    async fn dial(&self) -> Result<Dialed, ConnectError> {
        let stream = match &self.inner {
            #[cfg(not(windows))]
            Inner::Connector(d) => d.dial().await.map_err(|e| classify_connector_error(&self.settings, &e))?,
            Inner::Admin(d) => d.dial().await?,
        };
        Ok(Dialed { stream: crate::dialer::Stream::Tls(Box::new(stream)), tls: PgTls::None })
    }

    fn host(&self) -> String {
        self.settings.connection_name()
    }

    async fn iam_password(&self) -> Result<Option<String>, ConnectError> {
        match &self.login {
            Some(src) => {
                let t = src.login_token().await.map_err(|e| {
                    let m = e.to_string();
                    if looks_like_missing_credentials(&m) {
                        ConnectError::MissingGoogleCredentials
                    } else {
                        ConnectError::CloudSql(format!("could not get an IAM login token: {m}"))
                    }
                })?;
                Ok(Some(t.expose().to_string()))
            }
            None => Ok(None),
        }
    }
}

fn looks_like_missing_credentials(msg: &str) -> bool {
    let m = msg.to_lowercase();
    m.contains("could not find default credentials")
        || m.contains("default credentials")
        || m.contains("no credentials")
        || m.contains("application default credentials")
}

/// What the Admin API said, reduced to what decides the error shown.
pub fn classify_api_failure(
    project: &str,
    instance: &str,
    http_status: Option<u16>,
    message: &str,
) -> ConnectError {
    let m = message.to_lowercase();
    if m.contains("service_disabled")
        || m.contains("has not been used in project")
        || m.contains("is not enabled")
        || m.contains("api has not been")
    {
        return ConnectError::AdminApiDisabled(project.to_string());
    }
    match http_status {
        Some(404) => ConnectError::InstanceNotFound(format!("{project}:{instance}")),
        Some(401) => ConnectError::MissingGoogleCredentials,
        Some(403) => ConnectError::MissingRole(project.to_string()),
        _ if m.contains("permission_denied") || m.contains("permission denied") => {
            ConnectError::MissingRole(project.to_string())
        }
        _ if m.contains("not_found") || m.contains("does not exist") => {
            ConnectError::InstanceNotFound(format!("{project}:{instance}"))
        }
        _ => ConnectError::CloudSql(message.to_string()),
    }
}

#[cfg(not(windows))]
fn classify_connector_error(s: &CloudSqlSettings, e: &cloud_sql_connector::Error) -> ConnectError {
    use cloud_sql_connector::Error as E;
    match e {
        E::ClientBuilder(inner) => {
            let m = inner.to_string();
            if looks_like_missing_credentials(&m) {
                ConnectError::MissingGoogleCredentials
            } else {
                ConnectError::CloudSql(m)
            }
        }
        E::CloudSqlApi(inner) => {
            let status = inner.http_status_code();
            let full = format!("{inner}");
            classify_api_failure(&s.project, &s.instance, status, &full)
        }
        E::NoPrimaryIp => ConnectError::CloudSql(
            "this instance has no public address. A connector does not create a network path, so for a \
             private-only instance a VPN or bastion is needed; Olifant's connector dials public addresses only"
                .into(),
        ),
        E::Io(io) => ConnectError::Network(io.to_string()),
        other => ConnectError::CloudSql(other.to_string()),
    }
}

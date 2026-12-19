use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// How strictly TLS is applied for a direct connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum SslMode {
    Disable,
    /// Try TLS, fall back to plain text if the server does not offer it.
    Prefer,
    /// TLS required, certificate not verified (libpq `require` without a root cert).
    Require,
    /// TLS required, certificate chain verified, host name not checked.
    VerifyCa,
    /// TLS required, chain and host name verified.
    #[default]
    VerifyFull,
}

/// Which address of a Cloud SQL instance to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum IpType {
    #[default]
    Public,
    Private,
    PrivateServiceConnect,
}

impl IpType {
    pub fn label(self) -> &'static str {
        match self {
            IpType::Public => "public",
            IpType::Private => "private",
            IpType::PrivateServiceConnect => "Private Service Connect",
        }
    }
}

/// How the user logs in to a Cloud SQL instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum CloudSqlLogin {
    /// Automatic IAM database authentication: no stored password.
    #[default]
    Iam,
    /// A database password kept in the keychain.
    Password,
}

/// Where Google credentials come from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "source", rename_all = "kebab-case")]
pub enum GoogleCredentials {
    /// Application Default Credentials (`gcloud auth application-default login`).
    #[default]
    ApplicationDefault,
    /// A service-account key file.
    ServiceAccountKey { path: PathBuf },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectSettings {
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    pub ssl_mode: SslMode,
    /// Extra root certificate (PEM) to trust.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca_cert_path: Option<PathBuf>,
    /// Client certificate (PEM) and key (PEM) for certificate login.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_cert_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_key_path: Option<PathBuf>,
}

fn default_port() -> u16 {
    5432
}

impl Default for DirectSettings {
    fn default() -> Self {
        Self {
            host: "localhost".into(),
            port: 5432,
            ssl_mode: SslMode::default(),
            ca_cert_path: None,
            client_cert_path: None,
            client_key_path: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudSqlSettings {
    pub project: String,
    pub region: String,
    pub instance: String,
    #[serde(default)]
    pub login: CloudSqlLogin,
    #[serde(default)]
    pub credentials: GoogleCredentials,
    #[serde(default)]
    pub ip_type: IpType,
}

impl CloudSqlSettings {
    /// `project:region:instance`, the name Google shows for an instance.
    pub fn connection_name(&self) -> String {
        format!("{}:{}:{}", self.project, self.region, self.instance)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ConnectionMode {
    Direct(DirectSettings),
    CloudSql(CloudSqlSettings),
}

/// A saved connection. Never holds a secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub mode: ConnectionMode,
    pub user: String,
    #[serde(default = "default_db")]
    pub database: String,
    /// Keep the password in the OS keychain.
    #[serde(default)]
    pub remember_password: bool,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub production: bool,
    /// One of five colours (0 teal, 1 blue, 2 violet, 3 amber, 4 red) that tints the window.
    #[serde(default)]
    pub color: u8,
}

fn default_db() -> String {
    "postgres".into()
}

impl Profile {
    pub fn new_direct(name: impl Into<String>, user: impl Into<String>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.into(),
            mode: ConnectionMode::Direct(DirectSettings::default()),
            user: user.into(),
            database: default_db(),
            remember_password: false,
            read_only: false,
            production: false,
            color: 0,
        }
    }

    pub fn new_cloud_sql(name: impl Into<String>, settings: CloudSqlSettings) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.into(),
            mode: ConnectionMode::CloudSql(settings),
            user: String::new(),
            database: default_db(),
            remember_password: false,
            read_only: false,
            production: false,
            color: 0,
        }
    }

    /// True when connecting needs a password from the user or the keychain.
    pub fn needs_password(&self) -> bool {
        match &self.mode {
            ConnectionMode::Direct(_) => true,
            ConnectionMode::CloudSql(c) => c.login == CloudSqlLogin::Password,
        }
    }

    /// The database user to send. For Cloud SQL IAM login with a service
    /// account, Postgres wants the email without `.gserviceaccount.com`.
    pub fn db_user(&self) -> String {
        match &self.mode {
            ConnectionMode::CloudSql(c) if c.login == CloudSqlLogin::Iam => {
                iam_db_user(&self.user)
            }
            _ => self.user.clone(),
        }
    }

    pub fn validate(&self) -> Result<(), crate::ConnectError> {
        use crate::ConnectError::InvalidProfile as E;
        if self.name.trim().is_empty() {
            return Err(E("name is empty".into()));
        }
        if self.user.trim().is_empty() {
            return Err(E("user is empty".into()));
        }
        match &self.mode {
            ConnectionMode::Direct(d) => {
                if d.host.trim().is_empty() {
                    return Err(E("host is empty".into()));
                }
                if d.client_cert_path.is_some() != d.client_key_path.is_some() {
                    return Err(E(
                        "client certificate and client key must be set together".into()
                    ));
                }
            }
            ConnectionMode::CloudSql(c) => {
                if c.project.trim().is_empty() || c.instance.trim().is_empty() {
                    return Err(E("project and instance are required".into()));
                }
            }
        }
        Ok(())
    }
}

/// `name@project.iam.gserviceaccount.com` becomes `name@project.iam`;
/// any other name is used as is (a person logs in with the full email).
pub fn iam_db_user(user: &str) -> String {
    match user.strip_suffix(".gserviceaccount.com") {
        Some(rest) => rest.to_string(),
        None => user.to_string(),
    }
}

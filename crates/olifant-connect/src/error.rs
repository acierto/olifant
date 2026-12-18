use thiserror::Error;

/// Everything that can go wrong while opening a connection or handling profiles.
#[derive(Debug, Error)]
pub enum ConnectError {
    /// The server rejected the request. Carries the server's own message.
    #[error("server error: {0}")]
    Server(String),
    /// Network-level failure (refused, unreachable, reset, timed out).
    #[error("network error: {0}")]
    Network(String),
    /// TLS could not be set up or the certificate did not verify.
    #[error("TLS error: {0}")]
    Tls(String),
    /// No Google credentials could be found.
    #[error(
        "no Google credentials found: run `gcloud auth application-default login` or choose a service-account key file"
    )]
    MissingGoogleCredentials,
    /// The Cloud SQL Admin API is not enabled in the project.
    #[error("the Cloud SQL Admin API is not enabled in project `{0}`; enable `sqladmin.googleapis.com`")]
    AdminApiDisabled(String),
    /// The caller lacks a required IAM role.
    #[error(
        "permission denied by Google Cloud: the account needs the Cloud SQL Client role (plus Cloud SQL Instance User for IAM login) on project `{0}`"
    )]
    MissingRole(String),
    /// The instance was not found.
    #[error("Cloud SQL instance `{0}` was not found")]
    InstanceNotFound(String),
    /// Private or Private Service Connect address that this machine cannot reach.
    #[error(
        "the {0} address of the instance is not reachable from this machine; a connector does not create a network path, so a VPN or bastion is needed"
    )]
    PrivateAddressUnreachable(String),
    /// The chosen IP type is not offered by the instance.
    #[error("the instance has no {0} address")]
    IpTypeUnavailable(String),
    /// The profile is incomplete or invalid.
    #[error("invalid profile: {0}")]
    InvalidProfile(String),
    /// The user cancelled the attempt.
    #[error("connection attempt cancelled")]
    Cancelled,
    /// The connection attempt timed out.
    #[error("connection attempt timed out")]
    Timeout,
    /// Cloud SQL API or connector error not covered above.
    #[error("Cloud SQL error: {0}")]
    CloudSql(String),
    /// A password is needed and none could be obtained.
    #[error("a password is required for this profile")]
    PasswordRequired,
}

impl ConnectError {
    pub(crate) fn from_pg(e: tokio_postgres::Error) -> Self {
        if let Some(db) = e.as_db_error() {
            return ConnectError::Server(format!("{} ({})", db.message(), db.code().code()));
        }
        let mut msg = e.to_string();
        let mut src = std::error::Error::source(&e);
        while let Some(s) = src {
            msg.push_str(": ");
            msg.push_str(&s.to_string());
            src = s.source();
        }
        let lower = msg.to_lowercase();
        if lower.contains("certificate") || lower.contains("tls") || lower.contains("handshake") {
            ConnectError::Tls(msg)
        } else {
            ConnectError::Network(msg)
        }
    }
}

/// Errors from the profile file and the secret store.
#[derive(Debug, Error)]
pub enum StoreError {
    #[error("a profile named `{0}` already exists")]
    DuplicateName(String),
    #[error("no profile with id `{0}`")]
    NotFound(String),
    #[error("profile name must not be empty")]
    EmptyName,
    #[error("could not read or write the profile file: {0}")]
    Io(#[from] std::io::Error),
    #[error("the profile file is not valid: {0}")]
    Parse(String),
    #[error("the profile file was written by a newer version (schema {0})")]
    NewerSchema(u32),
    #[error("keychain error: {0}")]
    Keychain(String),
    #[error("no keychain is available on this system")]
    KeychainUnavailable,
}

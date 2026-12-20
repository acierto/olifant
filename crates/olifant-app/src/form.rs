//! The connection editor's data, converted to and from a [`Profile`], with
//! validation. Plain data: the view binds text inputs to these fields.

use olifant_connect::{
    CloudSqlLogin, CloudSqlSettings, ConnectionMode, DirectSettings, GoogleCredentials, IpType,
    Profile, SslMode,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Direct,
    CloudSql,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormData {
    pub id: Option<String>,
    pub mode: Mode,
    pub name: String,
    pub database: String,
    pub user: String,
    pub password: String,
    pub remember_password: bool,
    pub read_only: bool,
    pub production: bool,
    /// Connection colour index (0 teal, 1 blue, 2 violet, 3 amber, 4 red, 5 orange, 6 lime, 7 cyan, 8 indigo, 9 pink, 10 brown, 11 slate).
    pub color: u8,
    // Direct
    pub host: String,
    pub port: String,
    pub ssl_mode: SslMode,
    pub ca_cert_path: String,
    pub client_cert_path: String,
    pub client_key_path: String,
    // Cloud SQL
    pub project: String,
    pub region: String,
    pub instance: String,
    pub login: CloudSqlLogin,
    pub key_file: String,
    pub ip_type: IpType,
}

impl Default for FormData {
    fn default() -> Self {
        Self {
            id: None,
            mode: Mode::Direct,
            name: String::new(),
            database: "postgres".into(),
            user: String::new(),
            password: String::new(),
            remember_password: true,
            read_only: false,
            production: false,
            color: 0,
            host: "localhost".into(),
            port: "5432".into(),
            ssl_mode: SslMode::default(),
            ca_cert_path: String::new(),
            client_cert_path: String::new(),
            client_key_path: String::new(),
            project: String::new(),
            region: String::new(),
            instance: String::new(),
            login: CloudSqlLogin::Iam,
            key_file: String::new(),
            ip_type: IpType::Public,
        }
    }
}

fn opt(s: &str) -> Option<std::path::PathBuf> {
    let s = s.trim();
    (!s.is_empty()).then(|| s.into())
}

impl FormData {
    pub fn from_profile(p: &Profile) -> Self {
        let mut f = FormData {
            id: Some(p.id.clone()),
            name: p.name.clone(),
            database: p.database.clone(),
            user: p.user.clone(),
            remember_password: p.remember_password,
            read_only: p.read_only,
            production: p.production,
            color: p.color,
            ..Default::default()
        };
        match &p.mode {
            ConnectionMode::Direct(d) => {
                f.mode = Mode::Direct;
                f.host = d.host.clone();
                f.port = d.port.to_string();
                f.ssl_mode = d.ssl_mode;
                f.ca_cert_path = d.ca_cert_path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
                f.client_cert_path = d.client_cert_path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
                f.client_key_path = d.client_key_path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
            }
            ConnectionMode::CloudSql(c) => {
                f.mode = Mode::CloudSql;
                f.project = c.project.clone();
                f.region = c.region.clone();
                f.instance = c.instance.clone();
                f.login = c.login;
                f.ip_type = c.ip_type;
                if let GoogleCredentials::ServiceAccountKey { path } = &c.credentials {
                    f.key_file = path.display().to_string();
                }
            }
        }
        f
    }

    /// Build the profile, or the list of things wrong with the form.
    pub fn to_profile(&self) -> Result<Profile, Vec<String>> {
        let mut errors = Vec::new();
        if self.name.trim().is_empty() {
            errors.push("Profile name is required".to_string());
        }
        if self.user.trim().is_empty() {
            errors.push(match (self.mode, self.login) {
                (Mode::CloudSql, CloudSqlLogin::Iam) => "IAM user is required (your email, or the service account email)".into(),
                _ => "User is required".to_string(),
            });
        }
        let mode = match self.mode {
            Mode::Direct => {
                if self.host.trim().is_empty() {
                    errors.push("Host is required".into());
                }
                let port = match self.port.trim().parse::<u16>() {
                    Ok(p) if p > 0 => p,
                    _ => {
                        errors.push("Port must be a number from 1 to 65535".into());
                        5432
                    }
                };
                if opt(&self.client_cert_path).is_some() != opt(&self.client_key_path).is_some() {
                    errors.push("Client certificate and client key must be set together".into());
                }
                ConnectionMode::Direct(DirectSettings {
                    host: self.host.trim().to_string(),
                    port,
                    ssl_mode: self.ssl_mode,
                    ca_cert_path: opt(&self.ca_cert_path),
                    client_cert_path: opt(&self.client_cert_path),
                    client_key_path: opt(&self.client_key_path),
                })
            }
            Mode::CloudSql => {
                if self.project.trim().is_empty() {
                    errors.push("Google Cloud project is required".into());
                }
                if self.instance.trim().is_empty() {
                    errors.push("Instance is required".into());
                }
                ConnectionMode::CloudSql(CloudSqlSettings {
                    project: self.project.trim().to_string(),
                    region: self.region.trim().to_string(),
                    instance: self.instance.trim().to_string(),
                    login: self.login,
                    credentials: match opt(&self.key_file) {
                        Some(path) => GoogleCredentials::ServiceAccountKey { path },
                        None => GoogleCredentials::ApplicationDefault,
                    },
                    ip_type: self.ip_type,
                })
            }
        };
        if !errors.is_empty() {
            return Err(errors);
        }
        let needs_pw = match &mode {
            ConnectionMode::Direct(_) => true,
            ConnectionMode::CloudSql(c) => c.login == CloudSqlLogin::Password,
        };
        Ok(Profile {
            id: self.id.clone().unwrap_or_else(uuid_like),
            name: self.name.trim().to_string(),
            mode,
            user: self.user.trim().to_string(),
            database: if self.database.trim().is_empty() { "postgres".into() } else { self.database.trim().to_string() },
            remember_password: self.remember_password && needs_pw,
            read_only: self.read_only,
            production: self.production,
            color: self.color,
        })
    }
}

fn uuid_like() -> String {
    // Profile::new_direct makes a proper random id; reuse it rather than adding a dependency.
    Profile::new_direct("x", "x").id
}

/// The parts of a pasted `postgres://` URL.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UrlParts {
    pub user: Option<String>,
    pub password: Option<String>,
    pub host: String,
    pub port: Option<String>,
    pub database: Option<String>,
    pub ssl_mode: Option<SslMode>,
}

/// Reads a `postgres://user:password@host:port/database?sslmode=mode` URL; `None` when the text is
/// not one. The password never stays in the URL text the form keeps: see [`UrlParts::without_password`].
pub fn parse_pg_url(text: &str) -> Option<UrlParts> {
    let t = text.trim();
    let rest = t.strip_prefix("postgresql://").or_else(|| t.strip_prefix("postgres://"))?;
    if rest.is_empty() || rest.contains(char::is_whitespace) {
        return None;
    }
    let (rest, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (auth, hostpart) = match rest.rsplit_once('@') {
        Some((a, h)) => (Some(a), h),
        None => (None, rest),
    };
    let (hostport, database) = match hostpart.split_once('/') {
        Some((h, d)) => (h, (!d.is_empty()).then(|| d.to_string())),
        None => (hostpart, None),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty() => (h, Some(p.to_string())),
        _ => (hostport, None),
    };
    if host.is_empty() {
        return None;
    }
    let (user, password) = match auth {
        Some(a) => match a.split_once(':') {
            Some((u, p)) => ((!u.is_empty()).then(|| u.to_string()), Some(p.to_string())),
            None => ((!a.is_empty()).then(|| a.to_string()), None),
        },
        None => (None, None),
    };
    let ssl_mode = query.split('&').find_map(|kv| kv.strip_prefix("sslmode=")).and_then(|m| match m {
        "disable" => Some(SslMode::Disable),
        "prefer" => Some(SslMode::Prefer),
        "require" => Some(SslMode::Require),
        "verify-ca" => Some(SslMode::VerifyCa),
        "verify-full" => Some(SslMode::VerifyFull),
        _ => None,
    });
    Some(UrlParts { user, password, host: host.to_string(), port, database, ssl_mode })
}

/// `text` with the password between `user:` and `@` removed.
pub fn without_password(text: &str) -> String {
    let t = text.trim();
    let Some(i) = t.find("://") else { return t.to_string() };
    let (scheme, rest) = t.split_at(i + 3);
    let at = match rest.rfind('@') {
        Some(a) => a,
        None => return t.to_string(),
    };
    let (auth, tail) = rest.split_at(at);
    match auth.split_once(':') {
        Some((u, _)) => format!("{scheme}{u}{tail}"),
        None => t.to_string(),
    }
}

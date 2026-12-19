//! Connection profiles, secrets and the dialers that open Postgres streams.
//!
//! This is the only crate that opens sockets, reads credentials or talks to
//! Google. Nothing here knows about the UI.

pub mod admin_dialer;
pub mod cloudsql;
pub mod connect;
pub mod dialer;
pub mod error;
pub mod gcloud;
pub mod profile;
pub mod secrets;
pub mod store;
pub mod tls;

pub use connect::{Connection, Notice, build_dialer, cancel_query, connect, connect_with_notices};
pub use dialer::{Dialer, DirectDialer};
pub use error::{ConnectError, StoreError};
pub use profile::{
    CloudSqlLogin, CloudSqlSettings, ConnectionMode, DirectSettings, GoogleCredentials, IpType,
    Profile, SslMode, iam_db_user,
};
pub use secrets::{KeychainStore, MemoryStore, SecretStore, UnavailableStore, resolve_password};
pub use store::{ProfileStore, default_profiles_path};

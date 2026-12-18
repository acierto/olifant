use thiserror::Error;

#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum CatalogError {
    #[error("{0}")]
    Server(String),
    #[error("Postgres {found} is not supported; Olifant needs Postgres 14 or later")]
    UnsupportedVersion { found: String },
}

impl From<tokio_postgres::Error> for CatalogError {
    fn from(e: tokio_postgres::Error) -> Self {
        match e.as_db_error() {
            Some(db) => CatalogError::Server(format!("{} ({})", db.message(), db.code().code())),
            None => CatalogError::Server(e.to_string()),
        }
    }
}

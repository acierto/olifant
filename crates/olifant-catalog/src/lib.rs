//! Reads the Postgres system catalogs and caches what it finds, per
//! connection. Knows nothing about the UI.

pub mod admin;
mod cache;
pub mod ddl;
pub mod error;
pub mod fuzzy;
pub mod model;
pub mod queries;

pub use cache::{Catalog, QuickOpenHit};
pub use error::CatalogError;
pub use model::*;

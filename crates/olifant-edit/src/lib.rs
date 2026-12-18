//! Editing table data: which rows can be identified, the change set a grid
//! collects, the SQL that applies it, and the SQL that reads a table page.
//!
//! Pure: no database access. The engine runs the SQL and the guarded submit.
//! Values always travel as parameters (`($1::text)::type`); the preview text
//! shows the same statements with the values filled in, for people to read.

mod model;
mod select;
mod changes;

pub use changes::{ChangeSet, EditError, Kind, NewValue, RowRef, Statement};
pub use model::{
    COLUMNS_SQL, ColumnMeta, INDEXES_SQL, IndexInfo, KeyChoice, ResultColumn, TableModel, choose_key,
    result_editability,
};
pub use select::{Order, SelectError, select_sql, validate_filter};

/// A name as SQL: always double-quoted, embedded quotes doubled.
pub fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// A text value as an SQL literal, for previews only.
pub fn quote_literal(v: &str) -> String {
    if v.contains('\\') {
        format!("E'{}'", v.replace('\\', "\\\\").replace('\'', "''"))
    } else {
        format!("'{}'", v.replace('\'', "''"))
    }
}

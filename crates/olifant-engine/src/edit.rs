//! Loading what the grid needs to edit a table, and applying a change set.

use crate::console::{Console, ConsoleEvent, ConsoleId, TxnState};
use crate::{Event, Handle, RequestId};
use olifant_edit::{
    COLUMNS_SQL, ColumnMeta, INDEXES_SQL, IndexInfo, Kind, Statement, TableModel, choose_key,
};
use std::sync::Arc;
use tokio_postgres::types::ToSql;

/// A statement that was applied, with the row as the server now holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub kind: Kind,
    pub row: u64,
    /// All columns of the row, as text, in table order.
    pub values: Vec<Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmitFailure {
    /// Index of the statement that failed, when one did.
    pub index: Option<usize>,
    pub row: Option<u64>,
    pub message: String,
    /// Nothing was changed.
    pub rolled_back: bool,
}

/// How a statement fared, for the message text.
fn changed_by_someone_else(kind: Kind) -> &'static str {
    match kind {
        Kind::Update => "The row was changed or deleted by someone else since it was loaded, so it was not updated.",
        Kind::Delete => "The row was changed or deleted by someone else since it was loaded, so it was not deleted.",
        Kind::Insert => "The insert did not add exactly one row.",
    }
}

impl Handle {
    /// Describe a table for the grid: its columns and the key that identifies a row.
    /// `table` is `schema.table` as the user sees it; answers with `TableModel`.
    pub fn load_table_model(&self, console: ConsoleId, schema: &str, table: &str) -> RequestId {
        let request = RequestId(self.next());
        let Some(c) = self.console_of(console) else {
            self.send(Event::Console(ConsoleEvent::TableModel { console, request, result: Err("the console is closed".into()) }));
            return request;
        };
        let (this, schema, table) = (self.clone(), schema.to_string(), table.to_string());
        self.rt.spawn(async move {
            let result = describe_by_name(&c, &schema, &table).await;
            this.send(Event::Console(ConsoleEvent::TableModel { console, request, result }));
        });
        request
    }

    /// Like [`Handle::load_table_model`] for a table found by oid, as a query result reports it.
    pub fn load_table_model_by_oid(&self, console: ConsoleId, oid: u32) -> RequestId {
        let request = RequestId(self.next());
        let Some(c) = self.console_of(console) else {
            self.send(Event::Console(ConsoleEvent::TableModel { console, request, result: Err("the console is closed".into()) }));
            return request;
        };
        let this = self.clone();
        self.rt.spawn(async move {
            let result = describe_by_oid(&c, oid).await;
            this.send(Event::Console(ConsoleEvent::TableModel { console, request, result }));
        });
        request
    }

    /// Apply statements built by `olifant_edit::ChangeSet::statements` in one
    /// transaction. Every statement must change exactly one row; otherwise the
    /// whole submit is rolled back. Inside a transaction the user opened, a
    /// savepoint is used and the user's transaction stays open.
    pub fn submit_changes(&self, console: ConsoleId, statements: Vec<Statement>) -> RequestId {
        let request = RequestId(self.next());
        let Some(c) = self.console_of(console) else {
            let failure = SubmitFailure { index: None, row: None, message: "the console is closed".into(), rolled_back: true };
            self.send(Event::Console(ConsoleEvent::SubmitDone { console, request, result: Err(failure) }));
            return request;
        };
        if c.read_only() {
            let failure = SubmitFailure {
                index: None,
                row: None,
                message: "this connection is read-only, so nothing was changed".into(),
                rolled_back: true,
            };
            self.send(Event::Console(ConsoleEvent::SubmitDone { console, request, result: Err(failure) }));
            return request;
        }
        let this = self.clone();
        self.rt.spawn(async move {
            let result = c.submit(statements).await;
            if result.is_ok() {
                this.send(Event::Console(ConsoleEvent::StructureChanged { console }));
            }
            this.send(Event::Console(ConsoleEvent::SubmitDone { console, request, result }));
        });
        request
    }
}

async fn describe_by_name(c: &Arc<Console>, schema: &str, table: &str) -> Result<TableModel, String> {
    let st = c.lock_state().await;
    let qualified = format!("{}.{}", olifant_edit::quote_ident(schema), olifant_edit::quote_ident(table));
    let row = st
        .client()
        .query_opt("select to_regclass($1)::oid", &[&qualified])
        .await
        .map_err(|e| e.to_string())?;
    let oid: Option<u32> = row.and_then(|r| r.get(0));
    drop(st);
    match oid {
        Some(oid) => describe_by_oid(c, oid).await,
        None => Err(format!("{qualified} was not found")),
    }
}

async fn describe_by_oid(c: &Arc<Console>, oid: u32) -> Result<TableModel, String> {
    let st = c.lock_state().await;
    let client = st.client();
    let names = client
        .query_opt(
            "select n.nspname::text, c.relname::text, c.relkind::text from pg_class c join pg_namespace n on n.oid = c.relnamespace where c.oid = $1::oid",
            &[&oid],
        )
        .await
        .map_err(|e| e.to_string())?
        .ok_or("the table no longer exists")?;
    let (schema, table, relkind): (String, String, String) = (names.get(0), names.get(1), names.get(2));
    let cols = client.query(COLUMNS_SQL, &[&oid]).await.map_err(|e| e.to_string())?;
    let columns: Vec<ColumnMeta> = cols
        .iter()
        .map(|r| ColumnMeta {
            attnum: r.get(0),
            name: r.get(1),
            type_name: r.get(2),
            not_null: r.get(3),
            has_default: r.get(4),
            identity: r.get::<_, Option<String>>(5).and_then(|s| s.chars().next()).filter(|c| *c != '\0' && *c != ' '),
            generated: r.get::<_, Option<String>>(6).and_then(|s| s.chars().next()).filter(|c| *c != '\0' && *c != ' '),
            has_equality: r.get(7),
        })
        .collect();
    let idx = client.query(INDEXES_SQL, &[&oid]).await.map_err(|e| e.to_string())?;
    let indexes: Vec<IndexInfo> = idx
        .iter()
        .map(|r| {
            let nums: Vec<i16> = r.get(4);
            let names: Vec<Option<String>> = r.get(5);
            let nn: Vec<Option<bool>> = r.get(6);
            IndexInfo {
                name: r.get(0),
                primary: r.get(1),
                partial: r.get(2),
                has_expressions: r.get(3),
                columns: nums
                    .into_iter()
                    .zip(names)
                    .zip(nn)
                    .map(|((n, name), nn)| (n, name.unwrap_or_default(), nn.unwrap_or(false)))
                    .collect(),
            }
        })
        .collect();
    let key = choose_key(&indexes);
    let mut model = TableModel::new(&schema, &table, oid, columns, &key);
    if !matches!(relkind.as_str(), "r" | "p") {
        model.read_only = Some("only tables can be edited".into());
    }
    Ok(model)
}

impl Console {
    pub(crate) async fn submit(&self, statements: Vec<Statement>) -> Result<Vec<Applied>, SubmitFailure> {
        let fail = |index: Option<usize>, row: Option<u64>, message: String, rolled_back: bool| SubmitFailure { index, row, message, rolled_back };
        let st = self.lock_state().await;
        if st.txn() == TxnState::Failed {
            return Err(fail(None, None, "The open transaction has failed. Roll it back first.".into(), true));
        }
        // Page cursors of the console's own transaction stay valid; a user transaction keeps its state.
        let own_txn = st.txn() == TxnState::None;
        let guard = if own_txn { "BEGIN" } else { "SAVEPOINT olifant_submit" };
        let undo = if own_txn { "ROLLBACK" } else { "ROLLBACK TO SAVEPOINT olifant_submit" };
        let client = st.client();
        client.simple_query(guard).await.map_err(|e| fail(None, None, e.to_string(), true))?;

        let mut applied = Vec::with_capacity(statements.len());
        for (i, s) in statements.iter().enumerate() {
            let params: Vec<&(dyn ToSql + Sync)> = s.params.iter().map(|p| p as &(dyn ToSql + Sync)).collect();
            let rows = match client.query(&s.sql, &params).await {
                Ok(r) => r,
                Err(e) => {
                    let message = e.as_db_error().map(|d| d.message().to_string()).unwrap_or_else(|| e.to_string());
                    let _ = client.simple_query(undo).await;
                    return Err(fail(Some(i), Some(s.row), message, true));
                }
            };
            if rows.len() != 1 {
                let _ = client.simple_query(undo).await;
                let why = if rows.is_empty() {
                    changed_by_someone_else(s.kind).to_string()
                } else {
                    format!("The statement would have changed {} rows, not one, so nothing was changed.", rows.len())
                };
                return Err(fail(Some(i), Some(s.row), why, true));
            }
            let values: Vec<Option<String>> = (0..rows[0].len()).map(|k| rows[0].get::<_, Option<String>>(k)).collect();
            applied.push(Applied { kind: s.kind, row: s.row, values });
        }
        let finish = if own_txn { "COMMIT" } else { "RELEASE SAVEPOINT olifant_submit" };
        if let Err(e) = client.simple_query(finish).await {
            let _ = client.simple_query(undo).await;
            return Err(fail(None, None, format!("The commit failed and nothing was changed: {e}"), true));
        }
        Ok(applied)
    }
}

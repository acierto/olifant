//! Console sessions: one database connection per console tab, running
//! scripts statement by statement, paging results with server cursors,
//! cancelling, and tracking transactions.
//!
//! Everything here runs on the engine's runtime. The UI sends commands through
//! [`Handle`] and reads [`ConsoleEvent`]s; it never touches the connection.

use crate::classify::{self, Kind, TxnControl};
use crate::history::{self, Entry};
use crate::value::Value;
use crate::{Event, Handle, RequestId, Session, SessionId};
use olifant_connect::{Connection, Notice, cancel_query, connect_with_notices};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::Mutex as AsyncMutex;
use tokio::sync::mpsc::unbounded_channel;
use tokio_postgres::types::Type;
use tokio_postgres::{SimpleQueryMessage, error::ErrorPosition};

/// Rows in the first page and in each further page.
pub const PAGE_ROWS: usize = 500;
/// A result held open by an implicit transaction is closed after this long without use.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(300);
/// Size of the pages `fetch all` streams.
const FETCH_ALL_CHUNK: usize = 5000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ConsoleId(pub u64);
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RunId(pub u64);
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ResultId(pub u64);

#[derive(Debug, Clone)]
pub struct ColumnInfo {
    pub name: String,
    pub ty: Type,
    pub type_name: String,
    /// The table this column comes from and its number in that table, when it is a plain column.
    pub table_oid: Option<u32>,
    pub column_id: Option<i16>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorInfo {
    pub message: String,
    pub detail: Option<String>,
    pub hint: Option<String>,
    pub code: Option<String>,
    /// Character offset in the statement, when the server gave one.
    pub position: Option<usize>,
    /// The statement was cancelled by the user or by the statement timeout.
    pub cancelled: bool,
}

impl ErrorInfo {
    fn plain(msg: impl Into<String>) -> Self {
        ErrorInfo { message: msg.into(), detail: None, hint: None, code: None, position: None, cancelled: false }
    }

    fn from_pg(e: &tokio_postgres::Error, prefix_chars: usize) -> Self {
        match e.as_db_error() {
            Some(db) => ErrorInfo {
                message: db.message().to_string(),
                detail: db.detail().map(str::to_string),
                hint: db.hint().map(str::to_string),
                code: Some(db.code().code().to_string()),
                position: match db.position() {
                    Some(ErrorPosition::Original(n)) => (*n as usize).checked_sub(prefix_chars).filter(|p| *p > 0),
                    _ => None,
                },
                cancelled: db.code().code() == "57014",
            },
            None => ErrorInfo::plain(e.to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// A statement that returns rows. `count` is the rows loaded so far.
    Rows { count: u64, complete: bool },
    /// A statement without rows. `affected` is the row count when Postgres reports one.
    Command { verb: String, affected: Option<u64> },
    Error(ErrorInfo),
    /// Not run, because an earlier statement failed or the run was cancelled.
    Skipped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxnState {
    /// No transaction is open.
    None,
    Open,
    /// An error aborted the transaction; only Rollback helps.
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    Closed,
    /// A new run replaced the results of the previous one.
    NewRun,
    /// A commit, rollback or error ended the transaction holding the cursor.
    TransactionEnded,
    IdleTimeout,
    Completed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fetch {
    Page,
    All,
}

/// What the core tells the UI about consoles.
#[derive(Debug)]
pub enum ConsoleEvent {
    Opened { request: RequestId, console: ConsoleId, session: SessionId },
    OpenFailed { request: RequestId, error: String },
    Closed { console: ConsoleId },
    /// The profile is marked production and the script changes data or structure. Nothing ran.
    /// Call `run` again with `confirmed = true` to go ahead.
    ConfirmRequired { console: ConsoleId, run: RunId, statements: Vec<String> },
    /// Nothing ran, with the reason.
    Refused { console: ConsoleId, run: RunId, reason: String },
    RunStarted { console: ConsoleId, run: RunId, count: usize },
    StatementStarted { console: ConsoleId, run: RunId, index: usize, sql: String },
    Columns { console: ConsoleId, run: RunId, index: usize, result: ResultId, columns: Arc<Vec<ColumnInfo>> },
    Rows { console: ConsoleId, result: ResultId, rows: Vec<Vec<Value>>, complete: bool },
    StatementFinished { console: ConsoleId, run: RunId, index: usize, result: Option<ResultId>, outcome: Outcome, elapsed: Duration },
    RunFinished { console: ConsoleId, run: RunId, cancelled: bool },
    ResultClosed { console: ConsoleId, result: ResultId, reason: CloseReason },
    Notice { console: ConsoleId, severity: String, message: String },
    Txn { console: ConsoleId, state: TxnState, manual: bool },
    /// A statement changed structure; cached schema data is out of date.
    StructureChanged { console: ConsoleId },
    /// Something other than a statement went wrong (for example a failed commit).
    Failed { console: ConsoleId, message: String },
    History { query: String, entries: Vec<Entry> },
    TableModel { console: ConsoleId, request: RequestId, result: Result<olifant_edit::TableModel, String> },
    SubmitDone { console: ConsoleId, request: RequestId, result: Result<Vec<crate::edit::Applied>, crate::edit::SubmitFailure> },
}

struct Cursor {
    name: String,
    columns: Arc<Vec<ColumnInfo>>,
    /// Survives the end of the transaction that declared it.
    hold: bool,
    loaded: u64,
}

pub(crate) struct State {
    conn: Connection,
    manual: bool,
    txn: TxnState,
    /// The open transaction was started by the console to page a result, not by the user.
    implicit: bool,
    cursors: HashMap<ResultId, Cursor>,
    last_used: Instant,
}

pub(crate) struct Console {
    id: ConsoleId,
    session: Arc<Session>,
    database: String,
    cancel_token: tokio_postgres::CancelToken,
    cancel_flag: AtomicBool,
    state: AsyncMutex<State>,
}

impl State {
    pub(crate) fn client(&self) -> &tokio_postgres::Client {
        &self.conn.client
    }

    pub(crate) fn txn(&self) -> TxnState {
        self.txn
    }
}

impl Handle {
    pub(crate) fn console_of(&self, id: ConsoleId) -> Option<Arc<Console>> {
        self.console(id)
    }

    fn console(&self, id: ConsoleId) -> Option<Arc<Console>> {
        self.inner.consoles.lock().unwrap().get(&id).cloned()
    }

    fn emit(&self, e: ConsoleEvent) {
        self.send(Event::Console(e));
    }

    /// Open a console on `database` (the profile's own when `None`). Answers
    /// with `Opened` or `OpenFailed` carrying the returned request id.
    pub fn open_console(&self, session: SessionId, database: Option<&str>) -> RequestId {
        let request = RequestId(self.next());
        let Some(s) = self.session(session) else {
            self.emit(ConsoleEvent::OpenFailed { request, error: "the connection is closed".into() });
            return request;
        };
        let database = database.map(str::to_string).unwrap_or_else(|| s.profile.database.clone());
        let this = self.clone();
        self.rt.spawn(async move {
            let (ntx, mut nrx) = unbounded_channel::<Notice>();
            let conn = connect_with_notices(
                s.dialer.clone(),
                s.profile.clone(),
                Some(database.clone()),
                s.password.clone(),
                Some(ntx),
                std::future::pending(),
            )
            .await;
            let conn = match conn {
                Ok(c) => c,
                Err(e) => return this.emit(ConsoleEvent::OpenFailed { request, error: e.to_string() }),
            };
            if s.profile.read_only
                && let Err(e) = conn.client.simple_query("SET default_transaction_read_only = on").await
            {
                return this.emit(ConsoleEvent::OpenFailed { request, error: e.to_string() });
            }
            let id = ConsoleId(this.next());
            let console = Arc::new(Console {
                id,
                session: s,
                database,
                cancel_token: conn.cancel_token(),
                cancel_flag: AtomicBool::new(false),
                state: AsyncMutex::new(State {
                    conn,
                    manual: false,
                    txn: TxnState::None,
                    implicit: false,
                    cursors: HashMap::new(),
                    last_used: Instant::now(),
                }),
            });
            this.inner.consoles.lock().unwrap().insert(id, console.clone());
            let fwd = this.clone();
            tokio::spawn(async move {
                while let Some(n) = nrx.recv().await {
                    fwd.emit(ConsoleEvent::Notice { console: id, severity: n.severity, message: n.message });
                }
            });
            this.spawn_idle_watch(console);
            this.emit(ConsoleEvent::Opened { request, console: id, session });
        });
        request
    }

    /// Close a console and its connection.
    pub fn close_console(&self, console: ConsoleId) {
        if self.inner.consoles.lock().unwrap().remove(&console).is_some() {
            self.emit(ConsoleEvent::Closed { console });
        }
    }

    /// Close every console of a session; used when the session disconnects.
    pub(crate) fn close_consoles_of(&self, session: &Arc<Session>) {
        let ids: Vec<ConsoleId> = self
            .inner
            .consoles
            .lock()
            .unwrap()
            .values()
            .filter(|c| Arc::ptr_eq(&c.session, session))
            .map(|c| c.id)
            .collect();
        for id in ids {
            self.close_console(id);
        }
    }

    /// Run statements one after another and stop at the first error. Each
    /// statement that returns rows gets its own result. Returns the run id;
    /// progress arrives as events.
    ///
    /// On a production profile, a script that changes data or structure is
    /// held back with `ConfirmRequired` unless `confirmed` is set. On a
    /// read-only profile such a script is refused.
    pub fn run(&self, console: ConsoleId, statements: Vec<String>, confirmed: bool) -> RunId {
        let run = RunId(self.next());
        let Some(c) = self.console(console) else {
            self.emit(ConsoleEvent::Refused { console, run, reason: "the console is closed".into() });
            return run;
        };
        let infos: Vec<_> = statements.iter().map(|s| classify::classify(s)).collect();
        let changing: Vec<String> = infos.iter().filter(|i| i.changes_database()).map(|i| i.verb.clone()).collect();
        if c.session.profile.read_only && !changing.is_empty() {
            self.emit(ConsoleEvent::Refused {
                console,
                run,
                reason: format!(
                    "this connection is read-only, so {} is not sent. Turn read-only off in the connection settings to change data.",
                    changing[0]
                ),
            });
            return run;
        }
        if c.session.profile.production && !changing.is_empty() && !confirmed {
            self.emit(ConsoleEvent::ConfirmRequired { console, run, statements: changing });
            return run;
        }
        let this = self.clone();
        self.rt.spawn(async move { this.run_task(c, run, statements, infos).await });
        run
    }

    /// Cancel the running statement and skip the rest of the run. The console stays usable.
    pub fn cancel(&self, console: ConsoleId) {
        let Some(c) = self.console(console) else { return };
        c.cancel_flag.store(true, Ordering::SeqCst);
        let dialer = c.session.dialer.clone();
        let token = c.cancel_token.clone();
        self.rt.spawn(async move {
            let _ = cancel_query(&dialer, &token).await;
        });
    }

    /// Load more rows of a result (`Page`) or all remaining rows (`All`).
    pub fn fetch(&self, console: ConsoleId, result: ResultId, mode: Fetch) {
        let Some(c) = self.console(console) else { return };
        let this = self.clone();
        self.rt.spawn(async move {
            c.cancel_flag.store(false, Ordering::SeqCst);
            let mut st = c.state.lock().await;
            this.fetch_task(&c, &mut st, result, mode).await;
        });
    }

    /// Close a result and free its cursor.
    pub fn close_result(&self, console: ConsoleId, result: ResultId) {
        let Some(c) = self.console(console) else { return };
        let this = self.clone();
        self.rt.spawn(async move {
            let mut st = c.state.lock().await;
            this.close_cursor(&c, &mut st, result, CloseReason::Closed).await;
            this.end_implicit_if_idle(&c, &mut st).await;
        });
    }

    /// Choose auto-commit (`false`) or manual transaction mode (`true`).
    pub fn set_manual(&self, console: ConsoleId, manual: bool) {
        let Some(c) = self.console(console) else { return };
        let this = self.clone();
        self.rt.spawn(async move {
            let mut st = c.state.lock().await;
            if !manual && st.txn != TxnState::None && !st.implicit {
                return this.emit(ConsoleEvent::Failed {
                    console,
                    message: "A transaction is open. Commit or roll back before switching to auto-commit.".into(),
                });
            }
            st.manual = manual;
            this.emit(ConsoleEvent::Txn { console, state: st.txn, manual });
        });
    }

    pub fn commit(&self, console: ConsoleId) {
        self.finish_txn(console, "COMMIT");
    }

    pub fn rollback(&self, console: ConsoleId) {
        self.finish_txn(console, "ROLLBACK");
    }

    fn finish_txn(&self, console: ConsoleId, verb: &'static str) {
        let Some(c) = self.console(console) else { return };
        let this = self.clone();
        self.rt.spawn(async move {
            let mut st = c.state.lock().await;
            if st.txn == TxnState::None {
                return;
            }
            if let Err(e) = st.conn.client.simple_query(verb).await {
                return this.emit(ConsoleEvent::Failed { console, message: format!("{verb} failed: {e}") });
            }
            this.after_txn_end(&c, &mut st).await;
        });
    }

    /// Set the statement timeout for the console; `None` turns it off.
    pub fn set_statement_timeout(&self, console: ConsoleId, timeout: Option<Duration>) {
        let Some(c) = self.console(console) else { return };
        let this = self.clone();
        self.rt.spawn(async move {
            let st = c.state.lock().await;
            let ms = timeout.map(|t| t.as_millis()).unwrap_or(0);
            if let Err(e) = st.conn.client.simple_query(&format!("SET statement_timeout = {ms}")).await {
                this.emit(ConsoleEvent::Failed { console, message: e.to_string() });
            }
        });
    }

    /// Search the statement history; answers with `ConsoleEvent::History`.
    pub fn search_history(&self, query: &str, limit: usize) {
        let (this, query) = (self.clone(), query.to_string());
        let path = self.inner.history_path.clone();
        self.rt.spawn_blocking(move || {
            let entries = path.map(|p| history::search(&p, &query, limit)).unwrap_or_default();
            this.emit(ConsoleEvent::History { query, entries });
        });
    }

    // ---- internals --------------------------------------------------------

    fn spawn_idle_watch(&self, c: Arc<Console>) {
        let this = self.clone();
        let weak = Arc::downgrade(&c);
        drop(c);
        self.rt.spawn(async move {
            loop {
                let limit = Duration::from_millis(this.inner.idle_timeout_ms.load(Ordering::Relaxed));
                tokio::time::sleep((limit / 2).clamp(Duration::from_millis(100), Duration::from_secs(15))).await;
                let Some(c) = weak.upgrade() else { return };
                if this.console(c.id).is_none() {
                    return;
                }
                // Busy consoles hold the lock; they are not idle.
                let Ok(mut st) = c.state.try_lock() else { continue };
                if st.implicit && st.last_used.elapsed() >= limit {
                    let ids: Vec<ResultId> = st.cursors.keys().copied().collect();
                    for id in ids {
                        this.close_cursor(&c, &mut st, id, CloseReason::IdleTimeout).await;
                    }
                    this.end_implicit_if_idle(&c, &mut st).await;
                }
            }
        });
    }

    fn txn_event(&self, c: &Console, st: &State) {
        self.emit(ConsoleEvent::Txn { console: c.id, state: st.txn, manual: st.manual });
    }

    async fn after_txn_end(&self, c: &Console, st: &mut State) {
        st.txn = TxnState::None;
        st.implicit = false;
        // Plain cursors die with their transaction; held ones survive.
        let dead: Vec<ResultId> = st.cursors.iter().filter(|(_, cur)| !cur.hold).map(|(id, _)| *id).collect();
        for id in dead {
            st.cursors.remove(&id);
            self.emit(ConsoleEvent::ResultClosed { console: c.id, result: id, reason: CloseReason::TransactionEnded });
        }
        self.txn_event(c, st);
    }

    async fn close_cursor(&self, c: &Console, st: &mut State, id: ResultId, reason: CloseReason) {
        if let Some(cur) = st.cursors.remove(&id) {
            if st.txn != TxnState::Failed {
                let _ = st.conn.client.simple_query(&format!("CLOSE {}", cur.name)).await;
            }
            self.emit(ConsoleEvent::ResultClosed { console: c.id, result: id, reason });
        }
    }

    /// Commit the implicit transaction once no plain cursor needs it.
    async fn end_implicit_if_idle(&self, c: &Console, st: &mut State) {
        if st.implicit && st.txn != TxnState::None && !st.cursors.values().any(|cur| !cur.hold) {
            let _ = st.conn.client.simple_query(if st.txn == TxnState::Failed { "ROLLBACK" } else { "COMMIT" }).await;
            self.after_txn_end(c, st).await;
        }
    }

    async fn run_task(&self, c: Arc<Console>, run: RunId, stmts: Vec<String>, infos: Vec<classify::Info>) {
        let mut st = c.state.lock().await;
        c.cancel_flag.store(false, Ordering::SeqCst);
        // Results of the previous run give up their cursors.
        let old: Vec<ResultId> = st.cursors.keys().copied().collect();
        for id in old {
            self.close_cursor(&c, &mut st, id, CloseReason::NewRun).await;
        }
        self.end_implicit_if_idle(&c, &mut st).await;
        self.emit(ConsoleEvent::RunStarted { console: c.id, run, count: stmts.len() });

        let mut stop = false;
        let mut cancelled = false;
        let mut structure = false;
        for (index, sql) in stmts.iter().enumerate() {
            if stop || c.cancel_flag.load(Ordering::SeqCst) {
                cancelled |= c.cancel_flag.load(Ordering::SeqCst);
                self.emit(ConsoleEvent::StatementFinished {
                    console: c.id,
                    run,
                    index,
                    result: None,
                    outcome: Outcome::Skipped,
                    elapsed: Duration::ZERO,
                });
                continue;
            }
            self.emit(ConsoleEvent::StatementStarted { console: c.id, run, index, sql: sql.clone() });
            let started = Instant::now();
            let last = index + 1 == stmts.len();
            let (result, outcome) = self.exec_one(&c, &mut st, run, index, sql, &infos[index], last).await;
            let elapsed = started.elapsed();
            st.last_used = Instant::now();
            if infos[index].kind == Kind::Ddl && matches!(outcome, Outcome::Command { .. }) {
                structure = true;
            }
            let (rows, ok, err) = match &outcome {
                Outcome::Rows { count, .. } => (Some(*count), true, None),
                Outcome::Command { affected, .. } => (*affected, true, None),
                Outcome::Error(e) => {
                    if e.cancelled {
                        cancelled = true;
                    }
                    (None, false, Some(e.message.clone()))
                }
                Outcome::Skipped => (None, true, None),
            };
            if matches!(outcome, Outcome::Error(_)) {
                stop = true;
            }
            self.record_history(&c, sql, elapsed, rows, ok, err);
            self.emit(ConsoleEvent::StatementFinished { console: c.id, run, index, result, outcome, elapsed });
        }
        if structure {
            self.invalidate(c.session_id());
            self.emit(ConsoleEvent::StructureChanged { console: c.id });
        }
        self.end_implicit_if_idle(&c, &mut st).await;
        self.emit(ConsoleEvent::RunFinished { console: c.id, run, cancelled });
    }

    fn record_history(&self, c: &Console, sql: &str, elapsed: Duration, rows: Option<u64>, ok: bool, error: Option<String>) {
        let Some(path) = self.inner.history_path.clone() else { return };
        let entry = Entry {
            at: history::now(),
            profile_id: c.session.profile.id.clone(),
            profile_name: c.session.profile.name.clone(),
            database: c.database.clone(),
            sql: sql.to_string(),
            duration_ms: elapsed.as_millis() as u64,
            rows,
            ok,
            error,
        };
        let _ = history::append(&path, &entry);
    }

    /// Run one statement. Returns the result id when rows came back, and the outcome.
    async fn exec_one(
        &self,
        c: &Console,
        st: &mut State,
        run: RunId,
        index: usize,
        sql: &str,
        info: &classify::Info,
        last: bool,
    ) -> (Option<ResultId>, Outcome) {
        // Transaction control passes straight through and updates what we track.
        if let Kind::Transaction(ctl) = info.kind {
            return (None, self.exec_txn_control(c, st, sql, ctl).await);
        }
        // Manual mode opens the transaction on the first statement.
        if st.manual && st.txn == TxnState::None {
            if let Err(e) = st.conn.client.simple_query("BEGIN").await {
                return (None, Outcome::Error(ErrorInfo::from_pg(&e, 0)));
            }
            st.txn = TxnState::Open;
            st.implicit = false;
            self.txn_event(c, st);
        }

        // Describe the statement: the column list and, for plain columns, their table.
        let prepared = match st.conn.client.prepare(sql).await {
            Ok(p) => p,
            Err(e) => return (None, self.statement_failed(c, st, &e, 0).await),
        };
        let columns: Arc<Vec<ColumnInfo>> = Arc::new(
            prepared
                .columns()
                .iter()
                .map(|col| ColumnInfo {
                    name: col.name().to_string(),
                    ty: col.type_().clone(),
                    type_name: col.type_().name().to_string(),
                    table_oid: col.table_oid(),
                    column_id: col.column_id(),
                })
                .collect(),
        );
        drop(prepared);

        if columns.is_empty() {
            return match st.conn.client.simple_query(sql).await {
                Ok(msgs) => {
                    let affected = msgs.iter().find_map(|m| match m {
                        SimpleQueryMessage::CommandComplete(n) => Some(*n),
                        _ => None,
                    });
                    (None, Outcome::Command { verb: info.verb.clone(), affected })
                }
                Err(e) => (None, self.statement_failed(c, st, &e, 0).await),
            };
        }

        let result = ResultId(self.next());
        if info.cursorable {
            return self.exec_paged(c, st, run, index, sql, last, result, columns).await;
        }
        // Rows from a statement that cannot be paged (`INSERT .. RETURNING`, `SHOW`, `EXPLAIN`).
        match st.conn.client.simple_query(sql).await {
            Ok(msgs) => {
                self.emit(ConsoleEvent::Columns { console: c.id, run, index, result, columns: columns.clone() });
                let rows = decode_rows(&msgs, &columns);
                let count = rows.len() as u64;
                self.emit(ConsoleEvent::Rows { console: c.id, result, rows, complete: true });
                (Some(result), Outcome::Rows { count, complete: true })
            }
            Err(e) => (None, self.statement_failed(c, st, &e, 0).await),
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn exec_paged(
        &self,
        c: &Console,
        st: &mut State,
        run: RunId,
        index: usize,
        sql: &str,
        last: bool,
        result: ResultId,
        columns: Arc<Vec<ColumnInfo>>,
    ) -> (Option<ResultId>, Outcome) {
        // Paging needs a transaction. In auto-commit mode the console opens one,
        // and a statement that is not the last of the run uses a cursor that
        // outlives the transaction, so the next statement is not caught in it.
        let mut began = false;
        if st.txn == TxnState::None {
            if let Err(e) = st.conn.client.simple_query("BEGIN").await {
                return (None, Outcome::Error(ErrorInfo::from_pg(&e, 0)));
            }
            st.txn = TxnState::Open;
            st.implicit = true;
            began = true;
            self.txn_event(c, st);
        }
        let hold = began && !last;
        let name = format!("olifant_c{}", result.0);
        let prefix = format!("DECLARE {name} NO SCROLL CURSOR {}FOR ", if hold { "WITH HOLD " } else { "" });
        let declare = format!("{prefix}{sql}");
        if let Err(e) = st.conn.client.simple_query(&declare).await {
            return (None, self.statement_failed(c, st, &e, prefix.chars().count()).await);
        }
        if hold && let Err(e) = st.conn.client.simple_query("COMMIT").await {
            return (None, self.statement_failed(c, st, &e, 0).await);
        }
        if hold {
            self.after_txn_end(c, st).await;
        }
        self.emit(ConsoleEvent::Columns { console: c.id, run, index, result, columns: columns.clone() });
        st.cursors.insert(result, Cursor { name, columns, hold, loaded: 0 });
        let (count, complete) = match self.fetch_page(c, st, result, PAGE_ROWS).await {
            Ok(v) => v,
            Err(info) => {
                let _ = self.cursor_error(c, st, result).await;
                return (None, Outcome::Error(info));
            }
        };
        (Some(result), Outcome::Rows { count, complete })
    }

    async fn cursor_error(&self, c: &Console, st: &mut State, result: ResultId) {
        st.cursors.remove(&result);
        self.emit(ConsoleEvent::ResultClosed { console: c.id, result, reason: CloseReason::TransactionEnded });
        if st.txn == TxnState::Open {
            st.txn = TxnState::Failed;
            self.txn_event(c, st);
        }
        self.end_implicit_if_idle(c, st).await;
    }

    /// Fetch up to `n` rows, emit them, and close the cursor when it is exhausted.
    /// Returns the total rows loaded so far and whether the result is complete.
    async fn fetch_page(&self, c: &Console, st: &mut State, result: ResultId, n: usize) -> Result<(u64, bool), ErrorInfo> {
        let (name, columns) = match st.cursors.get(&result) {
            Some(cur) => (cur.name.clone(), cur.columns.clone()),
            None => return Err(ErrorInfo::plain("this result is closed")),
        };
        let msgs = st
            .conn
            .client
            .simple_query(&format!("FETCH {n} FROM {name}"))
            .await
            .map_err(|e| ErrorInfo::from_pg(&e, 0))?;
        let rows = decode_rows(&msgs, &columns);
        let got = rows.len();
        let loaded = {
            let cur = st.cursors.get_mut(&result).expect("cursor present");
            cur.loaded += got as u64;
            cur.loaded
        };
        let complete = got < n;
        self.emit(ConsoleEvent::Rows { console: c.id, result, rows, complete });
        if complete {
            self.close_cursor(c, st, result, CloseReason::Completed).await;
            self.end_implicit_if_idle(c, st).await;
        }
        Ok((loaded, complete))
    }

    async fn fetch_task(&self, c: &Console, st: &mut State, result: ResultId, mode: Fetch) {
        if !st.cursors.contains_key(&result) {
            return self.emit(ConsoleEvent::ResultClosed { console: c.id, result, reason: CloseReason::TransactionEnded });
        }
        st.last_used = Instant::now();
        loop {
            let n = if mode == Fetch::All { FETCH_ALL_CHUNK } else { PAGE_ROWS };
            match self.fetch_page(c, st, result, n).await {
                Ok((_, true)) => break,
                Ok((_, false)) if mode == Fetch::Page => break,
                Ok(_) => {
                    if c.cancel_flag.load(Ordering::SeqCst) {
                        break;
                    }
                }
                Err(e) => {
                    self.emit(ConsoleEvent::Failed { console: c.id, message: e.message });
                    self.cursor_error(c, st, result).await;
                    break;
                }
            }
        }
        st.last_used = Instant::now();
    }

    async fn exec_txn_control(&self, c: &Console, st: &mut State, sql: &str, ctl: TxnControl) -> Outcome {
        if st.implicit && ctl == TxnControl::Begin {
            // The user starts their own transaction while the console holds one for paging.
            // Keep the cursors alive by adopting the transaction.
            st.implicit = false;
            self.txn_event(c, st);
            return Outcome::Command { verb: "BEGIN".into(), affected: None };
        }
        match st.conn.client.simple_query(sql).await {
            Ok(_) => {
                match ctl {
                    TxnControl::Begin => {
                        st.txn = TxnState::Open;
                        st.implicit = false;
                        self.txn_event(c, st);
                    }
                    TxnControl::Commit | TxnControl::Rollback => self.after_txn_end(c, st).await,
                    TxnControl::Savepoint if st.txn == TxnState::Failed && sql.to_ascii_lowercase().contains("rollback") => {
                        st.txn = TxnState::Open;
                        self.txn_event(c, st);
                    }
                    _ => {}
                }
                Outcome::Command { verb: format!("{ctl:?}").to_uppercase(), affected: None }
            }
            Err(e) => self.statement_failed(c, st, &e, 0).await,
        }
    }

    /// A statement failed. Inside a transaction Postgres now refuses everything but rollback.
    async fn statement_failed(&self, c: &Console, st: &mut State, e: &tokio_postgres::Error, prefix: usize) -> Outcome {
        let info = ErrorInfo::from_pg(e, prefix);
        if st.txn == TxnState::Open {
            if st.implicit {
                let _ = st.conn.client.simple_query("ROLLBACK").await;
                self.after_txn_end(c, st).await;
            } else {
                st.txn = TxnState::Failed;
                self.txn_event(c, st);
            }
        }
        Outcome::Error(info)
    }
}

impl Console {
    pub(crate) fn read_only(&self) -> bool {
        self.session.profile.read_only
    }

    pub(crate) async fn lock_state(&self) -> tokio::sync::MutexGuard<'_, State> {
        self.state.lock().await
    }

    fn session_id(&self) -> SessionId {
        self.session.id
    }
}

fn decode_rows(msgs: &[SimpleQueryMessage], columns: &[ColumnInfo]) -> Vec<Vec<Value>> {
    msgs.iter()
        .filter_map(|m| match m {
            SimpleQueryMessage::Row(r) => Some(
                columns
                    .iter()
                    .enumerate()
                    .map(|(i, col)| Value::from_text(&col.ty, r.get(i)))
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .collect()
}

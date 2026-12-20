//! The core's front door. The UI sends commands through a [`Handle`] and
//! reads [`Event`]s from a channel. It never holds a database connection, only
//! ids for requests and sessions.
//!
//! All database and network work runs on the engine's own Tokio runtime, so
//! no call here blocks the caller.

pub mod classify;
pub mod console;
pub mod edit;
pub mod history;
pub mod split;
pub mod value;

use olifant_catalog::{
    Activity, Catalog, DatabaseInfo, DbExtras, Object, QuickOpenHit, SchemaInfo, ServerObjects, TableDetails,
};
use olifant_connect::{ConnectError, Dialer, Profile, build_dialer, connect};
pub use console::{
    CloseReason, ColumnInfo, ConsoleEvent, ConsoleId, ErrorInfo, Fetch, Outcome, ResultId, RunId, TxnState,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::{Mutex as AsyncMutex, Notify};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RequestId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SessionId(pub u64);

/// Result of a node read: the data, or the error text to show on that node.
pub type NodeResult<T> = Result<T, String>;

/// What the core tells the UI.
#[derive(Debug)]
pub enum Event {
    Connected {
        request: RequestId,
        session: SessionId,
        profile_id: String,
        server_version: String,
        database: String,
    },
    ConnectFailed {
        request: RequestId,
        error: ConnectError,
    },
    Disconnected {
        session: SessionId,
    },
    Databases {
        session: SessionId,
        result: NodeResult<Arc<Vec<DatabaseInfo>>>,
    },
    ServerObjects {
        session: SessionId,
        result: NodeResult<Arc<ServerObjects>>,
    },
    /// Connections, uptime and sessions of the server.
    Activity {
        session: SessionId,
        result: NodeResult<Activity>,
    },
    /// Extensions, largest tables and counts of one database.
    DbExtras {
        session: SessionId,
        database: String,
        result: NodeResult<Arc<DbExtras>>,
    },
    /// A Rename or Drop statement finished. `request` is the id returned when it was started.
    AdminDone {
        request: RequestId,
        sql: String,
        /// Milliseconds on success, the server's message on failure.
        result: Result<u64, String>,
    },
    Schemas {
        session: SessionId,
        database: String,
        result: NodeResult<Vec<SchemaInfo>>,
    },
    SchemaObjects {
        session: SessionId,
        database: String,
        schema: String,
        result: NodeResult<Arc<Vec<Object>>>,
    },
    /// DDL text for an object of the tree.
    Ddl {
        session: SessionId,
        request: RequestId,
        result: Result<String, String>,
    },
    TableDetails {
        session: SessionId,
        database: String,
        oid: u32,
        result: NodeResult<Arc<TableDetails>>,
    },
    QuickOpen {
        session: SessionId,
        query: String,
        hits: Vec<QuickOpenHit>,
    },
    Console(ConsoleEvent),
}

pub(crate) struct Session {
    id: SessionId,
    pub(crate) profile: Profile,
    pub(crate) dialer: Arc<dyn Dialer>,
    pub(crate) password: Option<String>,
    /// One catalog connection per database; opened on first use.
    catalogs: AsyncMutex<HashMap<String, Arc<Catalog>>>,
}

impl Session {
    async fn catalog(&self, database: &str) -> Result<Arc<Catalog>, String> {
        let mut map = self.catalogs.lock().await;
        if let Some(c) = map.get(database) {
            return Ok(c.clone());
        }
        let conn = connect(
            self.dialer.clone(),
            self.profile.clone(),
            Some(database.to_string()),
            self.password.clone(),
            std::future::pending(),
        )
        .await
        .map_err(|e| e.to_string())?;
        let cat = Arc::new(Catalog::new(Arc::new(conn)).await.map_err(|e| e.to_string())?);
        map.insert(database.to_string(), cat.clone());
        Ok(cat)
    }

    /// Catalogs opened so far, for quick open.
    async fn open_catalogs(&self) -> Vec<Arc<Catalog>> {
        self.catalogs.lock().await.values().cloned().collect()
    }
}

pub(crate) struct Inner {
    next_id: AtomicU64,
    sessions: Mutex<HashMap<SessionId, Arc<Session>>>,
    pending: Mutex<HashMap<RequestId, Arc<Notify>>>,
    shut_down: AtomicBool,
    consoles: Mutex<HashMap<ConsoleId, Arc<console::Console>>>,
    history_path: Option<PathBuf>,
    idle_timeout_ms: AtomicU64,
}

/// Cloneable handle the UI keeps. Every method returns at once.
#[derive(Clone)]
pub struct Handle {
    pub(crate) rt: tokio::runtime::Handle,
    tx: UnboundedSender<Event>,
    pub(crate) inner: Arc<Inner>,
}

/// Owns the core's runtime. Keep it alive for as long as the app runs.
pub struct Engine {
    runtime: Option<Runtime>,
    handle: Handle,
}

impl Engine {
    /// Start the core on its own runtime. Events arrive on the returned receiver.
    pub fn start() -> std::io::Result<(Engine, UnboundedReceiver<Event>)> {
        Self::start_with_history(history::default_path())
    }

    /// Like [`Engine::start`], keeping statement history at `history` (none when `None`).
    pub fn start_with_history(history: Option<PathBuf>) -> std::io::Result<(Engine, UnboundedReceiver<Event>)> {
        if let Some(p) = &history {
            let _ = history::trim(p);
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("olifant-core")
            .enable_all()
            .build()?;
        let (tx, rx) = unbounded_channel();
        let handle = Handle {
            rt: runtime.handle().clone(),
            tx,
            inner: Arc::new(Inner {
                next_id: AtomicU64::new(1),
                sessions: Mutex::default(),
                pending: Mutex::default(),
                shut_down: AtomicBool::new(false),
                consoles: Mutex::default(),
                history_path: history,
                idle_timeout_ms: AtomicU64::new(console::IDLE_TIMEOUT.as_millis() as u64),
            }),
        };
        Ok((Engine { runtime: Some(runtime), handle }, rx))
    }

    /// How long a result may sit unused inside the console's own transaction before it is closed.
    pub fn set_idle_timeout(&self, d: std::time::Duration) {
        self.handle.inner.idle_timeout_ms.store(d.as_millis() as u64, Ordering::Relaxed);
    }

    pub fn handle(&self) -> Handle {
        self.handle.clone()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.handle.inner.shut_down.store(true, Ordering::SeqCst);
        if let Some(rt) = self.runtime.take() {
            // Never block, even if dropped from inside another runtime.
            rt.shutdown_background();
        }
    }
}

impl Handle {
    pub(crate) fn next(&self) -> u64 {
        self.inner.next_id.fetch_add(1, Ordering::Relaxed)
    }

    pub(crate) fn send(&self, e: Event) {
        let _ = self.tx.send(e);
    }

    pub(crate) fn session(&self, id: SessionId) -> Option<Arc<Session>> {
        self.inner.sessions.lock().unwrap().get(&id).cloned()
    }

    /// Start connecting. `password` is what the user typed or the keychain
    /// held; Cloud SQL IAM profiles need none. Answers with `Connected` or
    /// `ConnectFailed` carrying the returned request id.
    pub fn connect(&self, profile: Profile, password: Option<String>) -> RequestId {
        let request = RequestId(self.next());
        let cancel = Arc::new(Notify::new());
        self.inner.pending.lock().unwrap().insert(request, cancel.clone());
        let this = self.clone();
        self.rt.spawn(async move {
            let result = this.do_connect(profile.clone(), password, cancel).await;
            this.inner.pending.lock().unwrap().remove(&request);
            match result {
                Ok((session, version)) => this.send(Event::Connected {
                    request,
                    session,
                    profile_id: profile.id.clone(),
                    server_version: version,
                    database: profile.database.clone(),
                }),
                Err(error) => this.send(Event::ConnectFailed { request, error }),
            }
        });
        request
    }

    async fn do_connect(
        &self,
        profile: Profile,
        password: Option<String>,
        cancel: Arc<Notify>,
    ) -> Result<(SessionId, String), ConnectError> {
        // Building a Cloud SQL dialer also talks to Google, so it can be cancelled too.
        let dialer = tokio::select! {
            d = build_dialer(profile.clone()) => d?,
            () = async { cancel.notified().await } => return Err(ConnectError::Cancelled),
        };
        let waiter = cancel.clone();
        let conn = connect(dialer.clone(), profile.clone(), None, password.clone(), async move { waiter.notified().await }).await?;
        let catalog = Catalog::new(Arc::new(conn))
            .await
            .map_err(|e| ConnectError::Server(e.to_string()))?;
        let version = catalog.server_version().to_string();
        let id = SessionId(self.next());
        let session = Arc::new(Session {
            id,
            profile: profile.clone(),
            dialer,
            password,
            catalogs: AsyncMutex::new(HashMap::from([(profile.database.clone(), Arc::new(catalog))])),
        });
        self.inner.sessions.lock().unwrap().insert(id, session);
        Ok((id, version))
    }

    /// Cancel a connection attempt that has not finished. No effect afterwards.
    pub fn cancel_connect(&self, request: RequestId) {
        if let Some(n) = self.inner.pending.lock().unwrap().get(&request) {
            n.notify_one();
        }
    }

    /// Close a session and all its connections.
    pub fn disconnect(&self, session: SessionId) {
        let removed = self.inner.sessions.lock().unwrap().remove(&session);
        if let Some(s) = removed {
            self.close_consoles_of(&s);
            self.send(Event::Disconnected { session });
        }
    }

    /// Drop the session's own connection to one database (the user chose Disconnect or
    /// Reconnect on it). The next request for that database opens a fresh connection.
    pub fn close_database(&self, session: SessionId, database: &str) {
        let Some(s) = self.session(session) else { return };
        let db = database.to_string();
        self.rt.spawn(async move {
            s.catalogs.lock().await.remove(&db);
        });
    }

    /// Databases of the server.
    pub fn load_databases(&self, session: SessionId, refresh: bool) {
        self.with_catalog(session, None, move |this, cat| async move {
            let result = cat.databases(refresh).await.map_err(|e| e.to_string());
            this.send(Event::Databases { session, result });
        });
    }

    /// Roles and extensions of the server.
    pub fn load_server_objects(&self, session: SessionId, refresh: bool) {
        self.with_catalog(session, None, move |this, cat| async move {
            let result = cat.server_objects(refresh).await.map_err(|e| e.to_string());
            this.send(Event::ServerObjects { session, result });
        });
    }

    /// Live server facts (connections, uptime, sessions).
    pub fn load_activity(&self, session: SessionId) {
        self.with_catalog(session, None, move |this, cat| async move {
            let result = cat.activity().await.map_err(|e| e.to_string());
            this.send(Event::Activity { session, result });
        });
    }

    /// Extensions, largest tables and counts of `database`; opens a connection to it when needed.
    pub fn load_db_extras(&self, session: SessionId, database: &str, refresh: bool) {
        let db = database.to_string();
        self.with_catalog(session, Some(database), move |this, cat| async move {
            let result = cat.db_extras(refresh).await.map_err(|e| e.to_string());
            this.send(Event::DbExtras { session, database: db, result });
        });
    }

    /// Run a Rename or Drop statement on `database` through the session's own connection to it.
    /// `close_first` names a database whose connection the session holds and must release first
    /// (dropping or renaming it would otherwise be refused). Answers with `AdminDone`.
    pub fn run_admin(&self, session: SessionId, database: &str, sql: &str, close_first: Option<&str>) -> RequestId {
        let request = RequestId(self.next());
        let (db, sql, close) = (database.to_string(), sql.to_string(), close_first.map(str::to_string));
        let Some(s) = self.session(session) else {
            self.send(Event::AdminDone { request, sql, result: Err("the connection is closed".into()) });
            return request;
        };
        let this = self.clone();
        self.rt.spawn(async move {
            if let Some(c) = &close {
                s.catalogs.lock().await.remove(c);
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            let t = Instant::now();
            let result = match s.catalog(&db).await {
                Ok(cat) => cat.execute(&sql).await.map(|_| t.elapsed().as_millis() as u64).map_err(|e| e.to_string()),
                Err(m) => Err(m),
            };
            this.send(Event::AdminDone { request, sql, result });
        });
        request
    }

    /// Run a statement on a fresh connection to another database of the same server, for the
    /// database the window is using (Postgres refuses to drop or rename it from inside). The
    /// caller disconnects its session first. Answers with `AdminDone`.
    pub fn run_admin_oneoff(&self, profile: Profile, password: Option<String>, via_database: &str, sql: &str) -> RequestId {
        let request = RequestId(self.next());
        let (via, sql) = (via_database.to_string(), sql.to_string());
        let this = self.clone();
        self.rt.spawn(async move {
            let t = Instant::now();
            let result = async {
                let dialer = build_dialer(profile.clone()).await.map_err(|e| e.to_string())?;
                // Give Postgres a moment to notice the closed sessions.
                tokio::time::sleep(Duration::from_millis(300)).await;
                let conn = connect(dialer, profile, Some(via), password, std::future::pending()).await.map_err(|e| e.to_string())?;
                conn.client.batch_execute(&sql).await.map_err(|e| e.to_string())?;
                Ok(t.elapsed().as_millis() as u64)
            }
            .await;
            this.send(Event::AdminDone { request, sql, result });
        });
        request
    }

    /// Add an entry to the statement history for something Olifant ran for the user
    /// (a submitted edit, a rename or a drop).
    pub fn log_statement(&self, profile: &Profile, database: &str, sql: &str, duration_ms: u64, rows: Option<u64>, error: Option<String>) {
        let Some(path) = self.inner.history_path.clone() else { return };
        let _ = history::append(
            &path,
            &history::Entry {
                at: history::now(),
                profile_id: profile.id.clone(),
                profile_name: profile.name.clone(),
                database: database.to_string(),
                sql: sql.to_string(),
                duration_ms,
                rows,
                ok: error.is_none(),
                error,
            },
        );
    }

    /// Schema names of a database; opens a second connection when it is not
    /// the profile's own database.
    pub fn load_schemas(&self, session: SessionId, database: &str, show_system: bool, refresh: bool) {
        let db = database.to_string();
        self.with_catalog(session, Some(database), move |this, cat| async move {
            let result = cat.schemas(show_system, refresh).await.map_err(|e| e.to_string());
            this.send(Event::Schemas { session, database: db, result });
        });
    }

    /// Objects inside one schema.
    pub fn load_schema(&self, session: SessionId, database: &str, schema: &str, refresh: bool) {
        let (db, schema) = (database.to_string(), schema.to_string());
        self.with_catalog(session, Some(database), move |this, cat| async move {
            let result = cat.schema_objects(&schema, refresh).await.map_err(|e| e.to_string());
            this.send(Event::SchemaObjects { session, database: db, schema, result });
        });
    }

    /// Columns, keys, indexes and so on of one table.
    pub fn load_table(&self, session: SessionId, database: &str, oid: u32, refresh: bool) {
        let db = database.to_string();
        self.with_catalog(session, Some(database), move |this, cat| async move {
            let result = cat.table_details(oid, refresh).await.map_err(|e| e.to_string());
            this.send(Event::TableDetails { session, database: db, oid, result });
        });
    }

    /// DDL text for an object or one of its parts. Answers with `Ddl`.
    pub fn load_ddl(&self, session: SessionId, database: &str, target: olifant_catalog::ddl::DdlTarget) -> RequestId {
        let request = RequestId(self.next());
        self.with_catalog(session, Some(database), move |this, cat| async move {
            let result = cat.ddl(&target).await.map_err(|e| e.to_string());
            this.send(Event::Ddl { session, request, result });
        });
        request
    }

    /// Fuzzy search over everything loaded so far in the session.
    pub fn quick_open(&self, session: SessionId, query: &str, limit: usize) {
        let Some(s) = self.session(session) else { return };
        let (this, query) = (self.clone(), query.to_string());
        self.rt.spawn(async move {
            let mut hits: Vec<QuickOpenHit> =
                s.open_catalogs().await.iter().flat_map(|c| c.quick_open(&query, limit)).collect();
            hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.object.name.cmp(&b.object.name)));
            hits.truncate(limit);
            this.send(Event::QuickOpen { session, query, hits });
        });
    }

    /// Drop everything cached for the session, e.g. after structure changed.
    pub fn invalidate(&self, session: SessionId) {
        if let Some(s) = self.session(session) {
            self.rt.spawn(async move {
                for c in s.open_catalogs().await {
                    c.invalidate_all();
                }
            });
        }
    }

    /// Run `work` with the catalog of `database` (the profile's own when
    /// `None`). A failure to open that database is reported on the node that
    /// asked, as an error event of the matching kind, and nothing else is touched.
    fn with_catalog<F, Fut>(&self, session: SessionId, database: Option<&str>, work: F)
    where
        F: FnOnce(Handle, Arc<Catalog>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        let Some(s) = self.session(session) else { return };
        let this = self.clone();
        let db = database.map(str::to_string).unwrap_or_else(|| s.profile.database.clone());
        self.rt.spawn(async move {
            match s.catalog(&db).await {
                Ok(cat) => work(this, cat).await,
                Err(msg) => this.report_open_failure(session, &db, msg),
            }
        });
    }

    fn report_open_failure(&self, session: SessionId, database: &str, msg: String) {
        // The database node is the one that failed to open; its schema list carries the error.
        self.send(Event::Schemas { session, database: database.to_string(), result: Err(msg) });
    }
}

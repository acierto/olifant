use crate::error::CatalogError;
use crate::fuzzy;
use crate::model::*;
use crate::queries;
use olifant_connect::Connection;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Cache {
    databases: Option<Arc<Vec<DatabaseInfo>>>,
    server: Option<Arc<ServerObjects>>,
    extras: Option<Arc<DbExtras>>,
    schemas: Option<Arc<Vec<SchemaInfo>>>,
    objects: HashMap<String, Arc<Vec<Object>>>,
    details: HashMap<u32, Arc<TableDetails>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickOpenHit {
    pub object: Object,
    pub score: i32,
}

/// The catalog of one database, read over its own background connection and
/// cached. Reads never share a connection with a user's query session.
///
/// Every `load_*` call returns the cached value unless `refresh` is true; a
/// failed read is not cached, so the next call retries.
pub struct Catalog {
    conn: Arc<Connection>,
    cache: Mutex<Cache>,
    /// Count of queries sent to the server, for tests of caching.
    server_reads: std::sync::atomic::AtomicUsize,
}

impl Catalog {
    /// Wrap a connection, checking that the server version is supported.
    pub async fn new(conn: Arc<Connection>) -> Result<Self, CatalogError> {
        queries::check_version(&conn.client).await?;
        Ok(Self { conn, cache: Mutex::default(), server_reads: Default::default() })
    }

    /// DDL text for an object, read fresh each time (never cached).
    pub async fn ddl(&self, target: &crate::ddl::DdlTarget) -> Result<String, CatalogError> {
        crate::ddl::ddl(self.read(), target).await
    }

    pub fn server_version(&self) -> &str {
        &self.conn.server_version
    }

    /// How many times this catalog went to the server. Cache hits do not count.
    pub fn server_reads(&self) -> usize {
        self.server_reads.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn read(&self) -> &tokio_postgres::Client {
        self.server_reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        &self.conn.client
    }

    pub async fn databases(&self, refresh: bool) -> Result<Arc<Vec<DatabaseInfo>>, CatalogError> {
        if !refresh && let Some(v) = self.cache.lock().unwrap().databases.clone() {
            return Ok(v);
        }
        let v = Arc::new(queries::databases(self.read()).await?);
        self.cache.lock().unwrap().databases = Some(v.clone());
        Ok(v)
    }

    pub async fn server_objects(&self, refresh: bool) -> Result<Arc<ServerObjects>, CatalogError> {
        if !refresh && let Some(v) = self.cache.lock().unwrap().server.clone() {
            return Ok(v);
        }
        let v = Arc::new(queries::server_objects(self.read()).await?);
        self.cache.lock().unwrap().server = Some(v.clone());
        Ok(v)
    }

    /// Live server facts; never cached, they change every second.
    pub async fn activity(&self) -> Result<Activity, CatalogError> {
        queries::activity(self.read()).await
    }

    pub async fn db_extras(&self, refresh: bool) -> Result<Arc<DbExtras>, CatalogError> {
        if !refresh && let Some(v) = self.cache.lock().unwrap().extras.clone() {
            return Ok(v);
        }
        let v = Arc::new(queries::db_extras(self.read()).await?);
        self.cache.lock().unwrap().extras = Some(v.clone());
        Ok(v)
    }

    /// Run one statement (Rename and Drop). Nothing is cached about it; callers refresh afterwards.
    pub async fn execute(&self, sql: &str) -> Result<(), CatalogError> {
        self.conn.client.batch_execute(sql).await?;
        Ok(())
    }

    /// Schema names. System schemas are included only with `show_system`.
    pub async fn schemas(&self, show_system: bool, refresh: bool) -> Result<Vec<SchemaInfo>, CatalogError> {
        let cached = self.cache.lock().unwrap().schemas.clone();
        let all = match cached {
            Some(v) if !refresh => v,
            _ => {
                let v = Arc::new(queries::schemas(self.read()).await?);
                self.cache.lock().unwrap().schemas = Some(v.clone());
                v
            }
        };
        Ok(all.iter().filter(|s| show_system || !s.system).cloned().collect())
    }

    /// Objects of one schema. Refreshing drops the cached details of its tables too.
    pub async fn schema_objects(&self, schema: &str, refresh: bool) -> Result<Arc<Vec<Object>>, CatalogError> {
        if !refresh && let Some(v) = self.cache.lock().unwrap().objects.get(schema).cloned() {
            return Ok(v);
        }
        let v = Arc::new(queries::schema_objects(self.read(), schema).await?);
        let mut c = self.cache.lock().unwrap();
        if let Some(old) = c.objects.get(schema).cloned() {
            for o in old.iter() {
                c.details.remove(&o.oid);
            }
        }
        c.objects.insert(schema.to_string(), v.clone());
        Ok(v)
    }

    pub async fn table_details(&self, oid: u32, refresh: bool) -> Result<Arc<TableDetails>, CatalogError> {
        if !refresh && let Some(v) = self.cache.lock().unwrap().details.get(&oid).cloned() {
            return Ok(v);
        }
        let v = Arc::new(queries::table_details(self.read(), oid).await?);
        self.cache.lock().unwrap().details.insert(oid, v.clone());
        Ok(v)
    }

    /// Forget everything cached, e.g. after a statement that changed structure.
    pub fn invalidate_all(&self) {
        *self.cache.lock().unwrap() = Cache::default();
    }

    /// Fuzzy search over every object loaded so far. Does not touch the server.
    pub fn quick_open(&self, query: &str, limit: usize) -> Vec<QuickOpenHit> {
        let cache = self.cache.lock().unwrap();
        let mut hits: Vec<QuickOpenHit> = cache
            .objects
            .values()
            .flat_map(|v| v.iter())
            .filter_map(|o| {
                let by_name = fuzzy::score(query, &o.name)?;
                Some(QuickOpenHit { object: o.clone(), score: by_name })
            })
            .collect();
        hits.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.object.name.cmp(&b.object.name))
                .then_with(|| a.object.schema.cmp(&b.object.schema))
        });
        hits.truncate(limit);
        hits
    }
}

//! Plain data describing what the catalog holds. No behaviour, no UI.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseInfo {
    pub name: String,
    pub owner: String,
    pub size_bytes: i64,
    pub encoding: String,
    /// Sessions connected to this database right now.
    pub connections: i64,
    /// Seconds since the epoch. Postgres does not record when a database was made, so this is the
    /// time of its oldest data file, readable only with the `pg_read_server_files` or `pg_monitor`
    /// role (not on most managed services).
    pub created_at: Option<i64>,
    /// Seconds since the epoch of the latest activity among the sessions the role can see. `None`
    /// when nobody is connected: Postgres keeps no history of past use.
    pub last_active: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleInfo {
    pub name: String,
    pub can_login: bool,
    pub superuser: bool,
    pub create_db: bool,
    /// Roles this role is a member of.
    pub member_of: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionInfo {
    pub name: String,
    pub version: String,
    pub schema: String,
    /// What the extension adds (`pg_available_extensions.comment`).
    pub description: String,
}

/// Server-wide lists (roles). Extensions are per database: see [`DbExtras`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerObjects {
    pub roles: Vec<RoleInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    pub pid: i32,
    pub user: String,
    pub database: String,
    pub state: String,
    pub query: String,
}

/// Live server facts for the server overview.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Activity {
    pub max_connections: i64,
    /// `pg_postmaster_start_time()` as Unix seconds.
    pub started_at: i64,
    pub signed_in_as: String,
    pub sessions: Vec<SessionInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LargeTable {
    pub schema: String,
    pub name: String,
    pub rows: i64,
    pub size_bytes: i64,
}

/// Per-database facts for the Explorer's Extensions group and the database overview.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DbExtras {
    pub extensions: Vec<ExtensionInfo>,
    /// The five largest tables.
    pub largest: Vec<LargeTable>,
    pub table_count: i64,
    pub total_rows: i64,
    pub connections: i64,
    /// Counts and size of every schema, so the overview fills in without opening each one.
    pub schemas: Vec<SchemaStat>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaStat {
    pub name: String,
    pub tables: i64,
    pub views: i64,
    pub routines: i64,
    /// Tables, partitions and materialized views with their indexes and toast.
    pub size_bytes: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaInfo {
    pub name: String,
    pub owner: String,
    /// `pg_catalog` and `information_schema`.
    pub system: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ObjectKind {
    Table,
    PartitionedTable,
    View,
    MaterializedView,
    ForeignTable,
    Sequence,
    Function,
    Procedure,
    EnumType,
    CompositeType,
    DomainType,
    RangeType,
}

impl ObjectKind {
    pub fn label(self) -> &'static str {
        match self {
            ObjectKind::Table => "table",
            ObjectKind::PartitionedTable => "partitioned table",
            ObjectKind::View => "view",
            ObjectKind::MaterializedView => "materialized view",
            ObjectKind::ForeignTable => "foreign table",
            ObjectKind::Sequence => "sequence",
            ObjectKind::Function => "function",
            ObjectKind::Procedure => "procedure",
            ObjectKind::EnumType => "enum type",
            ObjectKind::CompositeType => "composite type",
            ObjectKind::DomainType => "domain",
            ObjectKind::RangeType => "range type",
        }
    }

    /// Kinds that open into columns, keys, indexes and so on.
    pub fn has_details(self) -> bool {
        matches!(
            self,
            ObjectKind::Table
                | ObjectKind::PartitionedTable
                | ObjectKind::View
                | ObjectKind::MaterializedView
                | ObjectKind::ForeignTable
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Object {
    pub oid: u32,
    pub schema: String,
    pub name: String,
    pub kind: ObjectKind,
    /// Function and procedure argument list, e.g. `numeric, text`.
    pub args: Option<String>,
    /// For a partition: the oid and name of its parent table.
    pub partition_of: Option<(u32, String)>,
    pub comment: Option<String>,
    /// Table, materialized view and partition size with indexes and toast, when it applies.
    pub size_bytes: Option<i64>,
    /// The planner's row estimate (`reltuples`); `None` for never-analysed tables.
    pub rows_estimate: Option<i64>,
}

impl Object {
    /// Name as shown in the tree and in quick open.
    pub fn display_name(&self) -> String {
        match &self.args {
            Some(a) => format!("{}({a})", self.name),
            None => self.name.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub position: i16,
    pub name: String,
    pub data_type: String,
    pub not_null: bool,
    pub default: Option<String>,
    /// `a` always, `d` by default, empty for none.
    pub identity: Option<char>,
    /// `s` stored generated column.
    pub generated: Option<char>,
    pub comment: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyKind {
    Primary,
    Unique,
    Foreign,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub name: String,
    pub kind: KeyKind,
    pub definition: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Constraint {
    pub name: String,
    /// `c` check, `x` exclusion, `t` constraint trigger.
    pub kind: char,
    pub definition: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Index {
    pub name: String,
    pub definition: String,
    pub unique: bool,
    pub primary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trigger {
    pub name: String,
    pub definition: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    pub name: String,
    /// `*`, `r`, `a`, `w`, `d`.
    pub command: char,
    pub using: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TableDetails {
    pub columns: Vec<Column>,
    pub keys: Vec<Key>,
    pub constraints: Vec<Constraint>,
    pub indexes: Vec<Index>,
    pub triggers: Vec<Trigger>,
    pub policies: Vec<Policy>,
}

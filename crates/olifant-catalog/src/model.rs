//! Plain data describing what the catalog holds. No behaviour, no UI.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseInfo {
    pub name: String,
    pub owner: String,
    pub size_bytes: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleInfo {
    pub name: String,
    pub can_login: bool,
    pub superuser: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionInfo {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerObjects {
    pub roles: Vec<RoleInfo>,
    pub extensions: Vec<ExtensionInfo>,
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

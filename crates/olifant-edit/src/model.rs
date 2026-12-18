use crate::quote_ident;

/// Columns of a table, in table order. Parameter: the table's oid.
pub const COLUMNS_SQL: &str = "\
select a.attnum, a.attname::text, format_type(a.atttypid, a.atttypmod), a.attnotnull, a.atthasdef, \
       a.attidentity::text, a.attgenerated::text, \
       exists (select 1 from pg_operator o where o.oprname = '=' and o.oprleft = a.atttypid and o.oprright = a.atttypid) \
from pg_attribute a \
where a.attrelid = $1::oid and a.attnum > 0 and not a.attisdropped \
order by a.attnum";

/// Indexes of a table that could identify a row. Parameter: the table's oid.
/// Returns name, primary, partial, has expressions, then the key columns'
/// numbers, names and NOT NULL flags (index key columns only, no INCLUDE columns).
pub const INDEXES_SQL: &str = "\
select ic.relname::text, i.indisprimary, (i.indpred is not null), (i.indexprs is not null), \
       array_agg(k.attnum order by k.ord), array_agg(a.attname::text order by k.ord), array_agg(a.attnotnull order by k.ord) \
from pg_index i \
join pg_class ic on ic.oid = i.indexrelid \
cross join lateral unnest((i.indkey::int2[])[0:i.indnkeyatts - 1]) with ordinality as k(attnum, ord) \
left join pg_attribute a on a.attrelid = i.indrelid and a.attnum = k.attnum and k.attnum > 0 \
where i.indrelid = $1::oid and i.indisunique and i.indisvalid \
group by ic.relname, i.indisprimary, i.indpred, i.indexprs \
order by i.indisprimary desc, ic.relname";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnMeta {
    pub attnum: i16,
    pub name: String,
    /// As `format_type` prints it; valid in a cast.
    pub type_name: String,
    pub not_null: bool,
    pub has_default: bool,
    /// `a` always, `d` by default.
    pub identity: Option<char>,
    /// `s` stored.
    pub generated: Option<char>,
    /// The type has an `=` operator, so original values can be compared as that type.
    pub has_equality: bool,
}

impl ColumnMeta {
    /// Why a value cannot be written to this column, if it cannot.
    pub fn read_only_reason(&self) -> Option<&'static str> {
        if self.generated.is_some() {
            Some("a generated column")
        } else if self.identity == Some('a') {
            Some("an identity column that is always generated")
        } else {
            None
        }
    }
}

/// An index that can identify a row, as read from the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexInfo {
    pub name: String,
    pub primary: bool,
    pub partial: bool,
    pub has_expressions: bool,
    pub columns: Vec<(i16, String, bool)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyChoice {
    /// Attribute numbers and names of the key columns.
    Key { index: String, columns: Vec<(i16, String)> },
    None,
}

/// The primary key, or failing that the smallest unique index that has no
/// expressions, no predicate and only NOT NULL columns.
pub fn choose_key(indexes: &[IndexInfo]) -> KeyChoice {
    let usable = |i: &&IndexInfo| {
        !i.partial && !i.has_expressions && !i.columns.is_empty() && (i.primary || i.columns.iter().all(|c| c.2))
    };
    let best = indexes
        .iter()
        .filter(usable)
        .min_by(|a, b| (!a.primary, a.columns.len(), &a.name).cmp(&(!b.primary, b.columns.len(), &b.name)));
    match best {
        Some(i) => KeyChoice::Key {
            index: i.name.clone(),
            columns: i.columns.iter().map(|(n, name, _)| (*n, name.clone())).collect(),
        },
        None => KeyChoice::None,
    }
}

/// What the grid edits: a table, or the part of it a query result shows.
/// `columns` are the grid's columns in grid order.
#[derive(Debug, Clone)]
pub struct TableModel {
    pub schema: String,
    pub table: String,
    pub oid: u32,
    pub columns: Vec<ColumnMeta>,
    /// Positions in `columns` that identify a row.
    pub key: Vec<usize>,
    /// Set when the grid cannot be edited, and why.
    pub read_only: Option<String>,
    /// Rows are matched on all column values (the user opted in; the table has no key).
    pub match_all: bool,
}

impl TableModel {
    /// A whole table. `columns` in table order.
    pub fn new(schema: &str, table: &str, oid: u32, columns: Vec<ColumnMeta>, key: &KeyChoice) -> Self {
        let (key_pos, read_only) = match key {
            KeyChoice::Key { columns: kc, .. } => {
                let pos: Vec<usize> = kc.iter().filter_map(|(n, _)| columns.iter().position(|c| c.attnum == *n)).collect();
                if pos.len() == kc.len() {
                    (pos, None)
                } else {
                    (vec![], Some("the key columns are not all shown".to_string()))
                }
            }
            KeyChoice::None => (
                vec![],
                Some("this table has no primary key and no unique index on NOT NULL columns, so rows cannot be told apart".to_string()),
            ),
        };
        TableModel { schema: schema.into(), table: table.into(), oid, columns, key: key_pos, read_only, match_all: false }
    }

    /// Opt in to matching rows on all their column values, for a table with no key.
    /// The submit still requires every change to hit exactly one row.
    pub fn with_match_all(mut self) -> Self {
        if self.key.is_empty() && !self.columns.is_empty() {
            self.match_all = true;
            self.key = (0..self.columns.len()).collect();
            self.read_only = None;
        }
        self
    }

    pub fn is_editable(&self) -> bool {
        self.read_only.is_none()
    }

    pub fn qualified(&self) -> String {
        format!("{}.{}", quote_ident(&self.schema), quote_ident(&self.table))
    }
}

/// One column of a query result, as the server reports it.
#[derive(Debug, Clone)]
pub struct ResultColumn {
    pub name: String,
    pub table_oid: Option<u32>,
    pub column_id: Option<i16>,
}

/// Decide whether a query result can be edited. It can when every column is a
/// plain column of one table and all key columns of that table are among them.
/// Returns the table's oid and, per result column, the table column number;
/// or the reason it is read-only.
pub fn result_editability(
    columns: &[ResultColumn],
    key: &KeyChoice,
) -> Result<(u32, Vec<i16>), String> {
    if columns.is_empty() {
        return Err("the statement returns no columns".into());
    }
    let mut oid = None;
    let mut nums = Vec::with_capacity(columns.len());
    for c in columns {
        let (Some(t), Some(n)) = (c.table_oid, c.column_id) else {
            return Err(format!("column \"{}\" is a computed value, not a column of a table", c.name));
        };
        match oid {
            None => oid = Some(t),
            Some(o) if o != t => return Err("the result mixes columns of more than one table".into()),
            _ => {}
        }
        nums.push(n);
    }
    let KeyChoice::Key { columns: kc, .. } = key else {
        return Err("the table has no key to identify rows".into());
    };
    for (n, name) in kc {
        if !nums.contains(n) {
            return Err(format!("the key column \"{name}\" is not in the result"));
        }
    }
    Ok((oid.expect("non-empty"), nums))
}

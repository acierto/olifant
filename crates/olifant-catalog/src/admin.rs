//! The statements behind the Rename and Drop dialogs (`docs/design/ui-implementation-spec.md`,
//! "Right-click menus, Rename and Drop" -> "Statements"). Pure text building, no connection.
//! Identifiers are quoted whenever they are not plain lowercase names.

/// What a menu item acts on, for the purpose of building a statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Database { name: String },
    Schema { name: String },
    /// `kind` is the keyword after `alter`/`drop`: table, view, materialized view, foreign table,
    /// sequence, type or domain.
    Relation { kind: RelationKind, schema: String, name: String },
    /// Function or procedure; `args` is the argument type list, e.g. `numeric, text`.
    Routine { procedure: bool, schema: String, name: String, args: String },
    Column { schema: String, table: String, name: String },
    Role { name: String },
    Extension { name: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelationKind {
    Table,
    View,
    MaterializedView,
    ForeignTable,
    Sequence,
    Type,
    Domain,
}

impl RelationKind {
    pub fn keyword(self) -> &'static str {
        match self {
            RelationKind::Table => "table",
            RelationKind::View => "view",
            RelationKind::MaterializedView => "materialized view",
            RelationKind::ForeignTable => "foreign table",
            RelationKind::Sequence => "sequence",
            RelationKind::Type => "type",
            RelationKind::Domain => "domain",
        }
    }
}

impl Target {
    /// The kind word shown in dialogs ("Rename table", "Drop database x?").
    pub fn kind_word(&self) -> &'static str {
        match self {
            Target::Database { .. } => "database",
            Target::Schema { .. } => "schema",
            Target::Relation { kind, .. } => kind.keyword(),
            Target::Routine { procedure: false, .. } => "function",
            Target::Routine { procedure: true, .. } => "procedure",
            Target::Column { .. } => "column",
            Target::Role { .. } => "role",
            Target::Extension { .. } => "extension",
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Target::Database { name }
            | Target::Schema { name }
            | Target::Relation { name, .. }
            | Target::Routine { name, .. }
            | Target::Column { name, .. }
            | Target::Role { name }
            | Target::Extension { name } => name,
        }
    }

    pub fn can_rename(&self) -> bool {
        !matches!(self, Target::Extension { .. })
    }
}

const RESERVED: &[&str] = &[
    "all", "analyse", "analyze", "and", "any", "array", "as", "asc", "both", "case", "cast", "check", "collate", "column",
    "constraint", "create", "current_user", "default", "desc", "distinct", "do", "else", "end", "except", "false", "for",
    "foreign", "from", "grant", "group", "having", "in", "into", "leading", "limit", "not", "null", "offset", "on", "only",
    "or", "order", "primary", "references", "select", "some", "table", "then", "to", "trailing", "true", "union", "unique",
    "user", "using", "when", "where", "with",
];

/// Whether `name` has to be written in double quotes.
pub fn needs_quoting(name: &str) -> bool {
    let mut chars = name.chars();
    let plain_start = chars.next().is_some_and(|c| c.is_ascii_lowercase() || c == '_');
    let plain = plain_start && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '$');
    !plain || RESERVED.contains(&name)
}

/// `name`, quoted when needed.
pub fn ident(name: &str) -> String {
    if needs_quoting(name) {
        format!("\"{}\"", name.replace('"', "\"\""))
    } else {
        name.to_string()
    }
}

fn qualified(schema: &str, name: &str) -> String {
    format!("{}.{}", ident(schema), ident(name))
}

/// Postgres identifiers are at most 63 bytes.
pub fn too_long(name: &str) -> bool {
    name.len() > 63
}

/// `alter ... rename to ...;` Returns `None` for an extension, which cannot be renamed.
pub fn rename_sql(t: &Target, new_name: &str) -> Option<String> {
    let new = ident(new_name);
    Some(match t {
        Target::Database { name } => format!("alter database {} rename to {new};", ident(name)),
        Target::Schema { name } => format!("alter schema {} rename to {new};", ident(name)),
        Target::Relation { kind, schema, name } => {
            format!("alter {} {} rename to {new};", kind.keyword(), qualified(schema, name))
        }
        Target::Routine { procedure, schema, name, args } => format!(
            "alter {} {}({args}) rename to {new};",
            if *procedure { "procedure" } else { "function" },
            qualified(schema, name)
        ),
        Target::Column { schema, table, name } => {
            format!("alter table {} rename column {} to {new};", qualified(schema, table), ident(name))
        }
        Target::Role { name } => format!("alter role {} rename to {new};", ident(name)),
        Target::Extension { .. } => return None,
    })
}

/// `drop ...;` `cascade` adds `cascade` (or, for a database, `with (force)`).
pub fn drop_sql(t: &Target, cascade: bool) -> String {
    let tail = if cascade { " cascade" } else { "" };
    match t {
        Target::Database { name } => {
            format!("drop database {}{};", ident(name), if cascade { " with (force)" } else { "" })
        }
        Target::Schema { name } => format!("drop schema {}{tail};", ident(name)),
        Target::Relation { kind, schema, name } => format!("drop {} {}{tail};", kind.keyword(), qualified(schema, name)),
        Target::Routine { procedure, schema, name, args } => format!(
            "drop {} {}({args}){tail};",
            if *procedure { "procedure" } else { "function" },
            qualified(schema, name)
        ),
        Target::Column { schema, table, name } => {
            format!("alter table {} drop column {}{tail};", qualified(schema, table), ident(name))
        }
        Target::Role { name } => format!("drop role {};", ident(name)),
        Target::Extension { name } => format!("drop extension {}{tail};", ident(name)),
    }
}

/// What the Drop dialog asks for, per the spec's table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DropRules {
    /// Checkbox text, when there is one.
    pub checkbox: Option<String>,
    /// The box must be ticked before the button is enabled.
    pub checkbox_required: bool,
    /// The user must type the name.
    pub type_name: bool,
}

/// `open_connections`: connections to a database; `objects`: objects inside a schema.
pub fn drop_rules(t: &Target, open_connections: usize, objects: usize) -> DropRules {
    match t {
        Target::Database { .. } if open_connections > 0 => DropRules {
            checkbox: Some(format!("Close its {open_connections} open connection{} first", if open_connections == 1 { "" } else { "s" })),
            checkbox_required: true,
            type_name: true,
        },
        Target::Database { .. } => DropRules { checkbox: None, checkbox_required: false, type_name: true },
        Target::Schema { .. } if objects > 0 => DropRules {
            checkbox: Some(format!("Also drop the {objects} objects inside it")),
            checkbox_required: true,
            type_name: true,
        },
        Target::Schema { .. } | Target::Role { .. } => DropRules { checkbox: None, checkbox_required: false, type_name: false },
        _ => DropRules {
            checkbox: Some("Also drop anything that depends on it".into()),
            checkbox_required: false,
            type_name: false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rel(kind: RelationKind) -> Target {
        Target::Relation { kind, schema: "s".into(), name: "a".into() }
    }

    #[test]
    fn quoting() {
        assert_eq!(ident("plain_1"), "plain_1");
        assert_eq!(ident("Clients"), "\"Clients\"");
        assert_eq!(ident("my table"), "\"my table\"");
        assert_eq!(ident("a\"b"), "\"a\"\"b\"");
        assert_eq!(ident("order"), "\"order\"");
        assert_eq!(ident("1abc"), "\"1abc\"");
        assert!(too_long(&"x".repeat(64)) && !too_long(&"x".repeat(63)));
    }

    #[test]
    fn rename_statements_match_the_spec_table() {
        let db = Target::Database { name: "a".into() };
        assert_eq!(rename_sql(&db, "b").unwrap(), "alter database a rename to b;");
        assert_eq!(rename_sql(&Target::Schema { name: "a".into() }, "b").unwrap(), "alter schema a rename to b;");
        assert_eq!(rename_sql(&rel(RelationKind::Table), "b").unwrap(), "alter table s.a rename to b;");
        assert_eq!(rename_sql(&rel(RelationKind::View), "b").unwrap(), "alter view s.a rename to b;");
        assert_eq!(rename_sql(&rel(RelationKind::MaterializedView), "b").unwrap(), "alter materialized view s.a rename to b;");
        assert_eq!(rename_sql(&rel(RelationKind::ForeignTable), "b").unwrap(), "alter foreign table s.a rename to b;");
        assert_eq!(rename_sql(&rel(RelationKind::Sequence), "b").unwrap(), "alter sequence s.a rename to b;");
        assert_eq!(rename_sql(&rel(RelationKind::Type), "b").unwrap(), "alter type s.a rename to b;");
        assert_eq!(rename_sql(&rel(RelationKind::Domain), "b").unwrap(), "alter domain s.a rename to b;");
        let f = Target::Routine { procedure: false, schema: "s".into(), name: "a".into(), args: "numeric, text".into() };
        assert_eq!(rename_sql(&f, "b").unwrap(), "alter function s.a(numeric, text) rename to b;");
        let p = Target::Routine { procedure: true, schema: "s".into(), name: "a".into(), args: "".into() };
        assert_eq!(rename_sql(&p, "b").unwrap(), "alter procedure s.a() rename to b;");
        let c = Target::Column { schema: "s".into(), table: "t".into(), name: "a".into() };
        assert_eq!(rename_sql(&c, "b").unwrap(), "alter table s.t rename column a to b;");
        assert_eq!(rename_sql(&Target::Role { name: "a".into() }, "b").unwrap(), "alter role a rename to b;");
        assert_eq!(rename_sql(&Target::Extension { name: "a".into() }, "b"), None);
        assert_eq!(rename_sql(&rel(RelationKind::Table), "New Name").unwrap(), "alter table s.a rename to \"New Name\";");
    }

    #[test]
    fn drop_statements_match_the_spec_table() {
        let db = Target::Database { name: "a".into() };
        assert_eq!(drop_sql(&db, false), "drop database a;");
        assert_eq!(drop_sql(&db, true), "drop database a with (force);");
        let sch = Target::Schema { name: "a".into() };
        assert_eq!(drop_sql(&sch, false), "drop schema a;");
        assert_eq!(drop_sql(&sch, true), "drop schema a cascade;");
        assert_eq!(drop_sql(&rel(RelationKind::Table), false), "drop table s.a;");
        assert_eq!(drop_sql(&rel(RelationKind::Table), true), "drop table s.a cascade;");
        assert_eq!(drop_sql(&rel(RelationKind::MaterializedView), false), "drop materialized view s.a;");
        let f = Target::Routine { procedure: false, schema: "s".into(), name: "a".into(), args: "int".into() };
        assert_eq!(drop_sql(&f, false), "drop function s.a(int);");
        let c = Target::Column { schema: "s".into(), table: "t".into(), name: "a".into() };
        assert_eq!(drop_sql(&c, false), "alter table s.t drop column a;");
        assert_eq!(drop_sql(&Target::Role { name: "a".into() }, false), "drop role a;");
        assert_eq!(drop_sql(&Target::Extension { name: "a".into() }, false), "drop extension a;");
    }

    #[test]
    fn drop_rules_follow_the_spec() {
        let db = Target::Database { name: "a".into() };
        let r = drop_rules(&db, 2, 0);
        assert!(r.checkbox_required && r.type_name);
        assert_eq!(r.checkbox.as_deref(), Some("Close its 2 open connections first"));
        let r = drop_rules(&db, 0, 0);
        assert!(r.checkbox.is_none() && r.type_name);
        let sch = Target::Schema { name: "a".into() };
        let r = drop_rules(&sch, 0, 15);
        assert!(r.checkbox_required && r.type_name);
        assert_eq!(r.checkbox.as_deref(), Some("Also drop the 15 objects inside it"));
        let r = drop_rules(&sch, 0, 0);
        assert!(r.checkbox.is_none() && !r.type_name);
        let r = drop_rules(&rel(RelationKind::Table), 0, 0);
        assert!(!r.checkbox_required && r.checkbox.is_some() && !r.type_name);
        assert!(drop_rules(&Target::Role { name: "r".into() }, 0, 0).checkbox.is_none());
    }
}

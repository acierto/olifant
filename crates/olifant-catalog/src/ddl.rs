//! DDL text for catalog objects.
//!
//! Postgres has definition functions for views, functions, indexes,
//! constraints and triggers; those are used as they are. Tables, sequences,
//! types, foreign tables and policies are assembled from catalog rows. Names
//! are quoted by the server (`quote_ident`), so the quoting matches what
//! `pg_dump` would write.
//!
//! What is left out, on purpose: ownership, privileges, storage parameters
//! other than `WITH (...)` table options, statistics targets, and the
//! `canonical` / `subtype_diff` functions of range types.

use crate::{CatalogError, ObjectKind};
use tokio_postgres::Client;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DdlTarget {
    Object { oid: u32, kind: ObjectKind },
    Index { table_oid: u32, name: String },
    Constraint { table_oid: u32, name: String },
    Trigger { table_oid: u32, name: String },
    Policy { table_oid: u32, name: String },
}

/// The DDL of one object, ready to run. Several statements are separated by a blank line.
pub async fn ddl(c: &Client, target: &DdlTarget) -> Result<String, CatalogError> {
    match target {
        DdlTarget::Object { oid, kind } => match kind {
            ObjectKind::Table | ObjectKind::PartitionedTable => table_ddl(c, *oid).await,
            ObjectKind::View => view_ddl(c, *oid).await,
            ObjectKind::MaterializedView => matview_ddl(c, *oid).await,
            ObjectKind::ForeignTable => foreign_table_ddl(c, *oid).await,
            ObjectKind::Sequence => sequence_ddl(c, *oid, true).await,
            ObjectKind::Function | ObjectKind::Procedure => function_ddl(c, *oid).await,
            ObjectKind::EnumType | ObjectKind::CompositeType | ObjectKind::DomainType | ObjectKind::RangeType => {
                type_ddl(c, *oid).await
            }
        },
        DdlTarget::Index { table_oid, name } => index_ddl(c, *table_oid, name).await,
        DdlTarget::Constraint { table_oid, name } => constraint_ddl(c, *table_oid, name).await,
        DdlTarget::Trigger { table_oid, name } => trigger_ddl(c, *table_oid, name).await,
        DdlTarget::Policy { table_oid, name } => policy_ddl(c, *table_oid, name).await,
    }
}

fn missing(what: &str) -> CatalogError {
    CatalogError::Server(format!("{what} no longer exists"))
}

fn statement(mut s: String) -> String {
    let t = s.trim_end().trim_end_matches(';').to_string();
    s = t;
    s.push(';');
    s
}

/// `schema.name`, quoted as needed.
async fn qualified(c: &Client, oid: u32) -> Result<String, CatalogError> {
    let r = c
        .query_opt(
            "select quote_ident(n.nspname) || '.' || quote_ident(k.relname) from pg_class k join pg_namespace n on n.oid = k.relnamespace where k.oid = $1",
            &[&oid],
        )
        .await?
        .ok_or_else(|| missing("the object"))?;
    Ok(r.get(0))
}

async fn comment_on(c: &Client, what: &str, oid: u32, catalog: &str, subid: Option<i32>) -> Result<Option<String>, CatalogError> {
    let sql = match subid {
        Some(_) => "select col_description($1::oid, $2::int)".to_string(),
        None => format!("select obj_description($1::oid, '{catalog}')"),
    };
    let r = match subid {
        Some(n) => c.query_one(&sql, &[&oid, &n]).await?,
        None => c.query_one(&sql, &[&oid]).await?,
    };
    let text: Option<String> = r.get(0);
    Ok(text.map(|t| format!("COMMENT ON {what} IS {};", literal(&t))))
}

fn literal(s: &str) -> String {
    if s.contains('\\') {
        format!("E'{}'", s.replace('\\', "\\\\").replace('\'', "''"))
    } else {
        format!("'{}'", s.replace('\'', "''"))
    }
}

// ---- views, functions, indexes, constraints, triggers -----------------------

async fn view_ddl(c: &Client, oid: u32) -> Result<String, CatalogError> {
    let name = qualified(c, oid).await?;
    let r = c
        .query_one("select pg_get_viewdef($1::oid, true), reloptions::text[] from pg_class where oid = $1", &[&oid])
        .await?;
    let def: String = r.get(0);
    let opts: Option<Vec<String>> = r.get(1);
    let with = opts.filter(|o| !o.is_empty()).map(|o| format!("\nWITH ({})", o.join(", "))).unwrap_or_default();
    let mut out = format!("CREATE OR REPLACE VIEW {name}{with} AS\n{}", statement(def));
    if let Some(cm) = comment_on(c, &format!("VIEW {name}"), oid, "pg_class", None).await? {
        out.push_str(&format!("\n\n{cm}"));
    }
    Ok(out)
}

async fn matview_ddl(c: &Client, oid: u32) -> Result<String, CatalogError> {
    let name = qualified(c, oid).await?;
    let r = c
        .query_one("select pg_get_viewdef($1::oid, true), relispopulated from pg_class where oid = $1", &[&oid])
        .await?;
    let def: String = r.get(0);
    let populated: bool = r.get(1);
    let body = def.trim_end().trim_end_matches(';').to_string();
    let mut out = format!("CREATE MATERIALIZED VIEW {name} AS\n{body}\nWITH {}DATA;", if populated { "" } else { "NO " });
    for i in index_defs(c, oid).await? {
        out.push_str(&format!("\n\n{i}"));
    }
    if let Some(cm) = comment_on(c, &format!("MATERIALIZED VIEW {name}"), oid, "pg_class", None).await? {
        out.push_str(&format!("\n\n{cm}"));
    }
    Ok(out)
}

async fn function_ddl(c: &Client, oid: u32) -> Result<String, CatalogError> {
    let r = c
        .query_opt("select pg_get_functiondef($1::oid)", &[&oid])
        .await?
        .ok_or_else(|| missing("the function"))?;
    let def: String = r.get(0);
    Ok(statement(def))
}

async fn index_ddl(c: &Client, table_oid: u32, name: &str) -> Result<String, CatalogError> {
    let r = c
        .query_opt(
            "select pg_get_indexdef(i.indexrelid) from pg_index i join pg_class ic on ic.oid = i.indexrelid where i.indrelid = $1 and ic.relname = $2",
            &[&table_oid, &name],
        )
        .await?
        .ok_or_else(|| missing("the index"))?;
    Ok(statement(r.get(0)))
}

async fn constraint_ddl(c: &Client, table_oid: u32, name: &str) -> Result<String, CatalogError> {
    let table = qualified(c, table_oid).await?;
    let r = c
        .query_opt(
            "select quote_ident(conname), pg_get_constraintdef(oid) from pg_constraint where conrelid = $1 and conname = $2",
            &[&table_oid, &name],
        )
        .await?
        .ok_or_else(|| missing("the constraint"))?;
    let (n, def): (String, String) = (r.get(0), r.get(1));
    Ok(format!("ALTER TABLE ONLY {table}\n    ADD CONSTRAINT {n} {def};"))
}

async fn trigger_ddl(c: &Client, table_oid: u32, name: &str) -> Result<String, CatalogError> {
    let r = c
        .query_opt("select pg_get_triggerdef(oid, true) from pg_trigger where tgrelid = $1 and tgname = $2", &[&table_oid, &name])
        .await?
        .ok_or_else(|| missing("the trigger"))?;
    Ok(statement(r.get(0)))
}

async fn policy_ddl(c: &Client, table_oid: u32, name: &str) -> Result<String, CatalogError> {
    let table = qualified(c, table_oid).await?;
    let r = c
        .query_opt(
            "select quote_ident(polname), polpermissive, polcmd::text,
                    (select coalesce(array_agg(quote_ident(r.rolname) order by r.rolname), '{}') from pg_roles r where r.oid = any(polroles)),
                    polroles @> array[0::oid],
                    pg_get_expr(polqual, polrelid), pg_get_expr(polwithcheck, polrelid)
             from pg_policy where polrelid = $1 and polname = $2",
            &[&table_oid, &name],
        )
        .await?
        .ok_or_else(|| missing("the policy"))?;
    Ok(policy_text(&table, &r))
}

fn policy_text(table: &str, r: &tokio_postgres::Row) -> String {
    let (name, permissive, cmd): (String, bool, String) = (r.get(0), r.get(1), r.get(2));
    let roles: Vec<String> = r.get(3);
    let public: bool = r.get(4);
    let (using, check): (Option<String>, Option<String>) = (r.get(5), r.get(6));
    let mut out = format!("CREATE POLICY {name} ON {table}");
    if !permissive {
        out.push_str("\n    AS RESTRICTIVE");
    }
    out.push_str(match cmd.as_str() {
        "r" => "\n    FOR SELECT",
        "a" => "\n    FOR INSERT",
        "w" => "\n    FOR UPDATE",
        "d" => "\n    FOR DELETE",
        _ => "",
    });
    if !public && !roles.is_empty() {
        out.push_str(&format!("\n    TO {}", roles.join(", ")));
    }
    if let Some(u) = using {
        out.push_str(&format!("\n    USING ({u})"));
    }
    if let Some(w) = check {
        out.push_str(&format!("\n    WITH CHECK ({w})"));
    }
    out.push(';');
    out
}

// ---- sequences and types ------------------------------------------------------

const TYPE_MAX: [(&str, i64); 3] = [("smallint", 32767), ("integer", 2147483647), ("bigint", i64::MAX)];

async fn sequence_ddl(c: &Client, oid: u32, with_owner: bool) -> Result<String, CatalogError> {
    let name = qualified(c, oid).await?;
    let r = c
        .query_opt(
            "select format_type(seqtypid, null), seqstart, seqincrement, seqmax, seqmin, seqcache, seqcycle from pg_sequence where seqrelid = $1",
            &[&oid],
        )
        .await?
        .ok_or_else(|| missing("the sequence"))?;
    let (ty, start, inc, max, min, cache, cycle): (String, i64, i64, i64, i64, i64, bool) =
        (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4), r.get(5), r.get(6));
    let mut out = format!(
        "CREATE SEQUENCE {name}\n    AS {ty}\n    START WITH {start}\n    INCREMENT BY {inc}\n    MINVALUE {min}\n    MAXVALUE {max}\n    CACHE {cache}"
    );
    if cycle {
        out.push_str("\n    CYCLE");
    }
    out.push(';');
    if with_owner && let Some(owned) = sequence_owner(c, oid).await? {
        out.push_str(&format!("\n\nALTER SEQUENCE {name} OWNED BY {owned};"));
    }
    if let Some(cm) = comment_on(c, &format!("SEQUENCE {name}"), oid, "pg_class", None).await? {
        out.push_str(&format!("\n\n{cm}"));
    }
    Ok(out)
}

/// `schema.table.column` when a column owns the sequence (a serial column), not an identity column.
async fn sequence_owner(c: &Client, seq: u32) -> Result<Option<String>, CatalogError> {
    let r = c
        .query_opt(
            "select quote_ident(n.nspname) || '.' || quote_ident(t.relname) || '.' || quote_ident(a.attname)
             from pg_depend d
             join pg_class t on t.oid = d.refobjid
             join pg_namespace n on n.oid = t.relnamespace
             join pg_attribute a on a.attrelid = t.oid and a.attnum = d.refobjsubid
             where d.classid = 'pg_class'::regclass and d.objid = $1 and d.refclassid = 'pg_class'::regclass
               and d.deptype = 'a' and d.refobjsubid > 0",
            &[&seq],
        )
        .await?;
    Ok(r.map(|r| r.get(0)))
}

async fn type_ddl(c: &Client, oid: u32) -> Result<String, CatalogError> {
    let r = c
        .query_opt(
            "select quote_ident(n.nspname) || '.' || quote_ident(t.typname), t.typtype::text, t.typrelid, t.typnotnull,
                    pg_get_expr(t.typdefaultbin, 0), format_type(t.typbasetype, t.typtypmod)
             from pg_type t join pg_namespace n on n.oid = t.typnamespace where t.oid = $1",
            &[&oid],
        )
        .await?
        .ok_or_else(|| missing("the type"))?;
    let (name, kind, relid, notnull, default, base): (String, String, u32, bool, Option<String>, String) =
        (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4), r.get(5));
    let mut out = match kind.as_str() {
        "e" => {
            let labels = c
                .query("select enumlabel from pg_enum where enumtypid = $1 order by enumsortorder", &[&oid])
                .await?;
            let list: Vec<String> = labels.iter().map(|l| literal(&l.get::<_, String>(0))).collect();
            format!("CREATE TYPE {name} AS ENUM (\n    {}\n);", list.join(",\n    "))
        }
        "c" => {
            let attrs = c
                .query(
                    "select quote_ident(attname), format_type(atttypid, atttypmod) from pg_attribute where attrelid = $1 and attnum > 0 and not attisdropped order by attnum",
                    &[&relid],
                )
                .await?;
            let list: Vec<String> = attrs.iter().map(|a| format!("{} {}", a.get::<_, String>(0), a.get::<_, String>(1))).collect();
            format!("CREATE TYPE {name} AS (\n    {}\n);", list.join(",\n    "))
        }
        "d" => {
            let mut s = format!("CREATE DOMAIN {name} AS {base}");
            if let Some(d) = default {
                s.push_str(&format!("\n    DEFAULT {d}"));
            }
            if notnull {
                s.push_str("\n    NOT NULL");
            }
            for k in c
                .query(
                    "select quote_ident(conname), pg_get_constraintdef(oid) from pg_constraint where contypid = $1 and contype = 'c' order by conname",
                    &[&oid],
                )
                .await?
            {
                s.push_str(&format!("\n    CONSTRAINT {} {}", k.get::<_, String>(0), k.get::<_, String>(1)));
            }
            s.push(';');
            s
        }
        "r" => {
            let r = c
                .query_one(
                    "select format_type(rngsubtype, null), rngcanonical::oid <> 0 or rngsubdiff::oid <> 0 from pg_range where rngtypid = $1",
                    &[&oid],
                )
                .await?;
            let (sub, extra): (String, bool) = (r.get(0), r.get(1));
            let note = if extra { "\n-- The canonical and subtype_diff functions of this range type are not shown." } else { "" };
            format!("CREATE TYPE {name} AS RANGE (\n    SUBTYPE = {sub}\n);{note}")
        }
        other => return Err(CatalogError::Server(format!("no DDL for type kind '{other}'"))),
    };
    let what = if kind == "d" { "DOMAIN" } else { "TYPE" };
    if let Some(cm) = comment_on(c, &format!("{what} {name}"), oid, "pg_type", None).await? {
        out.push_str(&format!("\n\n{cm}"));
    }
    Ok(out)
}

// ---- tables ---------------------------------------------------------------------

struct Col {
    name: String,
    ty: String,
    collate: Option<String>,
    not_null: bool,
    default: Option<String>,
    identity: Option<char>,
    generated: Option<String>,
    attnum: i16,
    identity_options: Option<String>,
}

async fn columns(c: &Client, oid: u32) -> Result<Vec<Col>, CatalogError> {
    let rows = c
        .query(
            "select quote_ident(a.attname), format_type(a.atttypid, a.atttypmod),
                    case when a.attcollation <> 0 and a.attcollation <> t.typcollation
                         then quote_ident(cn.nspname) || '.' || quote_ident(co.collname) end,
                    a.attnotnull, pg_get_expr(d.adbin, d.adrelid), nullif(a.attidentity::text, ''),
                    nullif(a.attgenerated::text, ''), a.attnum
             from pg_attribute a
             join pg_type t on t.oid = a.atttypid
             left join pg_attrdef d on d.adrelid = a.attrelid and d.adnum = a.attnum
             left join pg_collation co on co.oid = a.attcollation
             left join pg_namespace cn on cn.oid = co.collnamespace
             where a.attrelid = $1 and a.attnum > 0 and not a.attisdropped
             order by a.attnum",
            &[&oid],
        )
        .await?;
    let mut out = vec![];
    for r in rows {
        let identity: Option<char> = r.get::<_, Option<String>>(5).and_then(|s| s.chars().next());
        let generated: Option<String> = if r.get::<_, Option<String>>(6).is_some() { r.get(4) } else { None };
        let default: Option<String> = if generated.is_some() { None } else { r.get(4) };
        let attnum: i16 = r.get(7);
        let identity_options = if identity.is_some() { identity_options(c, oid, attnum, &r.get::<_, String>(1)).await? } else { None };
        out.push(Col {
            name: r.get(0),
            ty: r.get(1),
            collate: r.get(2),
            not_null: r.get(3),
            default,
            identity,
            generated,
            attnum,
            identity_options,
        });
    }
    Ok(out)
}

/// `(START WITH ...)` listing only what differs from the defaults of the column type.
async fn identity_options(c: &Client, table: u32, attnum: i16, ty: &str) -> Result<Option<String>, CatalogError> {
    let r = c
        .query_opt(
            "select s.seqstart, s.seqincrement, s.seqmax, s.seqmin, s.seqcache, s.seqcycle
             from pg_depend d join pg_sequence s on s.seqrelid = d.objid
             where d.classid = 'pg_class'::regclass and d.refclassid = 'pg_class'::regclass
               and d.refobjid = $1 and d.refobjsubid = $2::int and d.deptype = 'i'",
            &[&table, &(attnum as i32)],
        )
        .await?;
    let Some(r) = r else { return Ok(None) };
    let (start, inc, max, min, cache, cycle): (i64, i64, i64, i64, i64, bool) =
        (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4), r.get(5));
    let type_max = TYPE_MAX.iter().find(|(n, _)| *n == ty).map(|(_, m)| *m).unwrap_or(i64::MAX);
    let mut o = vec![];
    if start != 1 && !(inc < 0 && start == -1) {
        o.push(format!("START WITH {start}"));
    }
    if inc != 1 {
        o.push(format!("INCREMENT BY {inc}"));
    }
    let default_min = if inc < 0 { -type_max - 1 } else { 1 };
    let default_max = if inc < 0 { -1 } else { type_max };
    if min != default_min {
        o.push(format!("MINVALUE {min}"));
    }
    if max != default_max {
        o.push(format!("MAXVALUE {max}"));
    }
    if cache != 1 {
        o.push(format!("CACHE {cache}"));
    }
    if cycle {
        o.push("CYCLE".into());
    }
    Ok(if o.is_empty() { None } else { Some(format!(" ({})", o.join(" "))) })
}

async fn index_defs(c: &Client, oid: u32) -> Result<Vec<String>, CatalogError> {
    Ok(c.query(
        "select pg_get_indexdef(i.indexrelid) from pg_index i join pg_class ic on ic.oid = i.indexrelid
         where i.indrelid = $1
           and not exists (select 1 from pg_constraint k where k.conindid = i.indexrelid and k.conrelid = i.indrelid and k.contype in ('p','u','x'))
           and not exists (select 1 from pg_inherits h where h.inhrelid = i.indexrelid)
         order by ic.relname",
        &[&oid],
    )
    .await?
    .iter()
    .map(|r| format!("{};", r.get::<_, String>(0)))
    .collect())
}

async fn table_ddl(c: &Client, oid: u32) -> Result<String, CatalogError> {
    let head = c
        .query_opt(
            "select quote_ident(n.nspname) || '.' || quote_ident(k.relname), k.relkind::text, k.relpersistence::text,
                    k.relispartition, k.reloptions::text[],
                    case when k.relkind = 'p' then pg_get_partkeydef(k.oid) end,
                    case when k.relispartition then pg_get_expr(k.relpartbound, k.oid) end,
                    k.relrowsecurity, k.relforcerowsecurity
             from pg_class k join pg_namespace n on n.oid = k.relnamespace where k.oid = $1",
            &[&oid],
        )
        .await?
        .ok_or_else(|| missing("the table"))?;
    let name: String = head.get(0);
    let persistence: String = head.get(2);
    let is_partition: bool = head.get(3);
    let options: Option<Vec<String>> = head.get(4);
    let partkey: Option<String> = head.get(5);
    let bound: Option<String> = head.get(6);
    let (rls, force_rls): (bool, bool) = (head.get(7), head.get(8));

    let parents: Vec<(String, u32)> = c
        .query(
            "select quote_ident(n.nspname) || '.' || quote_ident(p.relname), p.oid from pg_inherits h
             join pg_class p on p.oid = h.inhparent join pg_namespace n on n.oid = p.relnamespace
             where h.inhrelid = $1 order by h.inhseqno",
            &[&oid],
        )
        .await?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();

    let mut out: Vec<String> = vec![];

    // Sequences that belong to serial columns come first; the table's defaults use them.
    let owned: Vec<u32> = c
        .query(
            "select s.oid from pg_depend d join pg_class s on s.oid = d.objid and s.relkind = 'S'
             where d.classid = 'pg_class'::regclass and d.refclassid = 'pg_class'::regclass and d.refobjid = $1
               and d.deptype = 'a' and d.refobjsubid > 0 order by s.relname",
            &[&oid],
        )
        .await?
        .iter()
        .map(|r| r.get(0))
        .collect();
    for s in &owned {
        out.push(sequence_ddl(c, *s, false).await?);
    }

    let cols = columns(c, oid).await?;
    let mut create = format!("CREATE {}TABLE {name}", if persistence == "u" { "UNLOGGED " } else { "" });
    if is_partition {
        let parent = &parents.first().ok_or_else(|| missing("the parent table"))?.0;
        create.push_str(&format!(" PARTITION OF {parent}\n    {}", bound.unwrap_or_default()));
    } else {
        let mut lines: Vec<String> = cols.iter().map(column_line).collect();
        let (inline, _) = constraint_lines(c, oid).await?;
        lines.extend(inline);
        create.push_str(&format!(" (\n    {}\n)", lines.join(",\n    ")));
        if !parents.is_empty() {
            create.push_str(&format!("\nINHERITS ({})", parents.iter().map(|p| p.0.as_str()).collect::<Vec<_>>().join(", ")));
        }
    }
    if let Some(k) = partkey {
        create.push_str(&format!("\nPARTITION BY {k}"));
    }
    if let Some(o) = options.filter(|o| !o.is_empty()) {
        create.push_str(&format!("\nWITH ({})", o.join(", ")));
    }
    create.push(';');
    out.push(create);

    for s in &owned {
        if let Some(owner) = sequence_owner(c, *s).await? {
            out.push(format!("ALTER SEQUENCE {} OWNED BY {owner};", qualified(c, *s).await?));
        }
    }

    // Foreign keys follow, so tables can be created in any order. A partition has the parent's.
    let (_, fks) = constraint_lines(c, oid).await?;
    if !is_partition {
        for f in fks {
            out.push(format!("ALTER TABLE ONLY {name}\n    ADD CONSTRAINT {f};"));
        }
    }
    out.extend(index_defs(c, oid).await?);
    for r in c
        .query("select pg_get_triggerdef(oid, true) from pg_trigger where tgrelid = $1 and not tgisinternal and tgparentid = 0 order by tgname", &[&oid])
        .await?
    {
        out.push(statement(r.get(0)));
    }
    if rls {
        out.push(format!("ALTER TABLE {name} ENABLE ROW LEVEL SECURITY;"));
    }
    if force_rls {
        out.push(format!("ALTER TABLE {name} FORCE ROW LEVEL SECURITY;"));
    }
    for r in c
        .query(
            "select quote_ident(polname), polpermissive, polcmd::text,
                    (select coalesce(array_agg(quote_ident(r.rolname) order by r.rolname), '{}') from pg_roles r where r.oid = any(polroles)),
                    polroles @> array[0::oid], pg_get_expr(polqual, polrelid), pg_get_expr(polwithcheck, polrelid)
             from pg_policy where polrelid = $1 order by polname",
            &[&oid],
        )
        .await?
    {
        out.push(policy_text(&name, &r));
    }
    if let Some(cm) = comment_on(c, &format!("TABLE {name}"), oid, "pg_class", None).await? {
        out.push(cm);
    }
    for col in &cols {
        if let Some(cm) = comment_on(c, &format!("COLUMN {name}.{}", col.name), oid, "pg_class", Some(col.attnum as i32)).await? {
            out.push(cm);
        }
    }
    Ok(out.join("\n\n"))
}

fn column_line(c: &Col) -> String {
    let mut s = format!("{} {}", c.name, c.ty);
    if let Some(co) = &c.collate {
        s.push_str(&format!(" COLLATE {co}"));
    }
    match (c.identity, &c.generated) {
        (Some(kind), _) => {
            let how = if kind == 'a' { "ALWAYS" } else { "BY DEFAULT" };
            s.push_str(&format!(" GENERATED {how} AS IDENTITY{}", c.identity_options.clone().unwrap_or_default()));
        }
        (None, Some(expr)) => s.push_str(&format!(" GENERATED ALWAYS AS ({expr}) STORED")),
        _ => {
            if let Some(d) = &c.default {
                s.push_str(&format!(" DEFAULT {d}"));
            }
        }
    }
    if c.not_null {
        s.push_str(" NOT NULL");
    }
    s
}

/// Constraints written inside `CREATE TABLE`, and foreign keys written after it.
async fn constraint_lines(c: &Client, oid: u32) -> Result<(Vec<String>, Vec<String>), CatalogError> {
    let mut inline = vec![];
    let mut fks = vec![];
    for r in c
        .query(
            "select quote_ident(conname), contype::text, pg_get_constraintdef(oid) from pg_constraint
             where conrelid = $1 and conislocal and contype in ('p','u','c','x','f')
             order by case contype when 'p' then 0 when 'u' then 1 when 'c' then 2 when 'x' then 3 else 4 end, conname",
            &[&oid],
        )
        .await?
    {
        let (name, kind, def): (String, String, String) = (r.get(0), r.get(1), r.get(2));
        if kind == "f" {
            fks.push(format!("{name} {def}"));
        } else {
            inline.push(format!("CONSTRAINT {name} {def}"));
        }
    }
    Ok((inline, fks))
}

async fn foreign_table_ddl(c: &Client, oid: u32) -> Result<String, CatalogError> {
    let name = qualified(c, oid).await?;
    let r = c
        .query_opt(
            "select quote_ident(s.srvname),
                    (select string_agg(quote_ident(split_part(o, '=', 1)) || ' ' || quote_literal(substr(o, strpos(o, '=') + 1)), ', ')
                       from unnest(ft.ftoptions) o)
             from pg_foreign_table ft join pg_foreign_server s on s.oid = ft.ftserver where ft.ftrelid = $1",
            &[&oid],
        )
        .await?
        .ok_or_else(|| missing("the foreign table"))?;
    let (server, options): (String, Option<String>) = (r.get(0), r.get(1));
    let cols = columns(c, oid).await?;
    let lines: Vec<String> = cols.iter().map(column_line).collect();
    let mut out = format!("CREATE FOREIGN TABLE {name} (\n    {}\n)\nSERVER {server}", lines.join(",\n    "));
    if let Some(o) = options {
        out.push_str(&format!("\nOPTIONS ({o})"));
    }
    out.push(';');
    if let Some(cm) = comment_on(c, &format!("FOREIGN TABLE {name}"), oid, "pg_class", None).await? {
        out.push_str(&format!("\n\n{cm}"));
    }
    Ok(out)
}

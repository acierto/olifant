//! SQL against the Postgres system catalogs. Everything here works on
//! Postgres 14 and later.

use crate::error::CatalogError;
use crate::model::*;
use tokio_postgres::Client;

pub const MIN_VERSION_NUM: i32 = 140_000;

/// Fail early on a server older than the supported minimum.
pub async fn check_version(c: &Client) -> Result<i32, CatalogError> {
    let row = c.query_one("select current_setting('server_version_num')::int, current_setting('server_version')", &[]).await?;
    let num: i32 = row.get(0);
    if num < MIN_VERSION_NUM {
        return Err(CatalogError::UnsupportedVersion { found: row.get(1) });
    }
    Ok(num)
}

pub async fn databases(c: &Client) -> Result<Vec<DatabaseInfo>, CatalogError> {
    let base = "select d.datname, pg_get_userbyid(d.datdba), pg_database_size(d.datname), pg_encoding_to_char(d.encoding),
                    (select count(*) from pg_stat_activity a where a.datname = d.datname),
                    {created},
                    (select extract(epoch from max(greatest(a.state_change, a.backend_start)))::bigint from pg_stat_activity a where a.datname = d.datname)
             from pg_database d where not d.datistemplate and d.datallowconn order by d.datname";
    // The creation time comes from the database's data directory, which needs extra privileges.
    // Ask for it, and fall back to leaving it out when the server refuses.
    let with_created = base.replace("{created}", "extract(epoch from (pg_stat_file('base/' || d.oid || '/PG_VERSION', true)).modification)::bigint");
    let rows = match c.query(&with_created, &[]).await {
        Ok(r) => r,
        Err(_) => c.query(&base.replace("{created}", "null::bigint"), &[]).await?,
    };
    Ok(rows
        .iter()
        .map(|r| DatabaseInfo { name: r.get(0), owner: r.get(1), size_bytes: r.get(2), encoding: r.get(3), connections: r.get(4), created_at: r.get(5), last_active: r.get(6) })
        .collect())
}

pub async fn server_objects(c: &Client) -> Result<ServerObjects, CatalogError> {
    let roles = c
        .query(
            "select r.rolname, r.rolcanlogin, r.rolsuper, r.rolcreatedb,
                    coalesce((select array_agg(g.rolname order by g.rolname) from pg_auth_members m
                              join pg_roles g on g.oid = m.roleid where m.member = r.oid), '{}')
             from pg_roles r where r.rolname !~ '^pg_' order by r.rolname",
            &[],
        )
        .await?
        .iter()
        .map(|r| RoleInfo { name: r.get(0), can_login: r.get(1), superuser: r.get(2), create_db: r.get(3), member_of: r.get(4) })
        .collect();
    Ok(ServerObjects { roles })
}

/// Connections, uptime and sessions of the server.
pub async fn activity(c: &Client) -> Result<Activity, CatalogError> {
    let head = c
        .query_one(
            "select current_setting('max_connections')::bigint, extract(epoch from pg_postmaster_start_time())::bigint, current_user::text",
            &[],
        )
        .await?;
    let sessions = c
        .query(
            "select pid, coalesce(usename, ''), coalesce(datname, ''), coalesce(state, ''), coalesce(query, '')
             from pg_stat_activity where backend_type = 'client backend'
             order by (state = 'active') desc, pid limit 100",
            &[],
        )
        .await?
        .iter()
        .map(|r| SessionInfo { pid: r.get(0), user: r.get(1), database: r.get(2), state: r.get(3), query: r.get(4) })
        .collect();
    Ok(Activity { max_connections: head.get(0), started_at: head.get(1), signed_in_as: head.get(2), sessions })
}

/// Extensions, largest tables and counts of the database this connection is on.
pub async fn db_extras(c: &Client) -> Result<DbExtras, CatalogError> {
    let extensions = c
        .query(
            "select e.extname, e.extversion, n.nspname, coalesce(a.comment, '')
             from pg_extension e join pg_namespace n on n.oid = e.extnamespace
             left join pg_available_extensions a on a.name = e.extname order by e.extname",
            &[],
        )
        .await?
        .iter()
        .map(|r| ExtensionInfo { name: r.get(0), version: r.get(1), schema: r.get(2), description: r.get(3) })
        .collect();
    let tables = "from pg_class c join pg_namespace n on n.oid = c.relnamespace
                  where c.relkind in ('r', 'p') and n.nspname !~ '^pg_' and n.nspname <> 'information_schema'";
    let largest = c
        .query(
            &format!("select n.nspname, c.relname, greatest(c.reltuples, 0)::bigint, pg_total_relation_size(c.oid) {tables} order by 4 desc limit 5"),
            &[],
        )
        .await?
        .iter()
        .map(|r| LargeTable { schema: r.get(0), name: r.get(1), rows: r.get(2), size_bytes: r.get(3) })
        .collect();
    let totals = c.query_one(&format!("select count(*), coalesce(sum(greatest(c.reltuples, 0)), 0)::bigint {tables}"), &[]).await?;
    let connections: i64 = c.query_one("select count(*) from pg_stat_activity where datname = current_database()", &[]).await?.get(0);
    let mut schemas: Vec<SchemaStat> = c
        .query(
            "select n.nspname,
                    count(*) filter (where c.relkind in ('r', 'p') and not c.relispartition),
                    count(*) filter (where c.relkind in ('v', 'm')),
                    coalesce(sum(pg_total_relation_size(c.oid)) filter (where c.relkind in ('r', 'm')), 0)::bigint
             from pg_class c join pg_namespace n on n.oid = c.relnamespace
             where c.relkind in ('r', 'p', 'v', 'm') group by 1",
            &[],
        )
        .await?
        .iter()
        .map(|r| SchemaStat { name: r.get(0), tables: r.get(1), views: r.get(2), routines: 0, size_bytes: r.get(3) })
        .collect();
    for r in c
        .query("select n.nspname, count(*) from pg_proc p join pg_namespace n on n.oid = p.pronamespace where p.prokind in ('f', 'p') group by 1", &[])
        .await?
        .iter()
    {
        let name: String = r.get(0);
        let count: i64 = r.get(1);
        match schemas.iter_mut().find(|s| s.name == name) {
            Some(s) => s.routines = count,
            None => schemas.push(SchemaStat { name, tables: 0, views: 0, routines: count, size_bytes: 0 }),
        }
    }
    Ok(DbExtras { extensions, largest, table_count: totals.get(0), total_rows: totals.get(1), connections, schemas })
}

pub async fn schemas(c: &Client) -> Result<Vec<SchemaInfo>, CatalogError> {
    let rows = c
        .query(
            "select nspname, pg_get_userbyid(nspowner) from pg_namespace
             where nspname !~ '^pg_toast' and nspname !~ '^pg_temp_' and nspname !~ '^pg_toast_temp_'
             order by nspname",
            &[],
        )
        .await?;
    Ok(rows
        .iter()
        .map(|r| {
            let name: String = r.get(0);
            let system = name == "pg_catalog" || name == "information_schema";
            SchemaInfo { name, owner: r.get(1), system }
        })
        .collect())
}

fn relation_kind(relkind: &str) -> Option<ObjectKind> {
    Some(match relkind {
        "r" => ObjectKind::Table,
        "p" => ObjectKind::PartitionedTable,
        "v" => ObjectKind::View,
        "m" => ObjectKind::MaterializedView,
        "f" => ObjectKind::ForeignTable,
        "S" => ObjectKind::Sequence,
        _ => return None,
    })
}

/// Everything inside one schema: relations (with partition parents),
/// functions, procedures and types. Objects that belong to an extension are
/// left out, as they are not the user's own.
pub async fn schema_objects(c: &Client, schema: &str) -> Result<Vec<Object>, CatalogError> {
    let mut out = Vec::new();

    let rels = c
        .query(
            "select c.oid, c.relname, c.relkind::text, parent.oid, parent.relname, obj_description(c.oid, 'pg_class'),
                    case when c.relkind in ('r','m') then pg_total_relation_size(c.oid) end,
                    case when c.relkind in ('r','m','p') and c.reltuples >= 0 then c.reltuples::bigint end
             from pg_class c
             join pg_namespace n on n.oid = c.relnamespace
             left join pg_inherits i on i.inhrelid = c.oid and c.relispartition
             left join pg_class parent on parent.oid = i.inhparent
             where n.nspname = $1
               and c.relkind in ('r','p','v','m','f','S')
               and not exists (select 1 from pg_depend d
                               where d.classid = 'pg_class'::regclass and d.objid = c.oid and d.deptype = 'e')
             order by c.relname",
            &[&schema],
        )
        .await?;
    for r in &rels {
        let kind: String = r.get(2);
        let Some(kind) = relation_kind(&kind) else { continue };
        let parent_oid: Option<u32> = r.get(3);
        let parent_name: Option<String> = r.get(4);
        out.push(Object {
            oid: r.get(0),
            schema: schema.to_string(),
            name: r.get(1),
            kind,
            args: None,
            partition_of: parent_oid.zip(parent_name),
            comment: r.get(5),
            size_bytes: r.get(6),
            rows_estimate: r.get(7),
        });
    }

    let procs = c
        .query(
            "select p.oid, p.proname, p.prokind::text, pg_get_function_identity_arguments(p.oid), obj_description(p.oid, 'pg_proc')
             from pg_proc p
             join pg_namespace n on n.oid = p.pronamespace
             where n.nspname = $1 and p.prokind in ('f','p')
               and not exists (select 1 from pg_depend d
                               where d.classid = 'pg_proc'::regclass and d.objid = p.oid and d.deptype = 'e')
             order by p.proname, p.oid",
            &[&schema],
        )
        .await?;
    for r in &procs {
        let prokind: String = r.get(2);
        out.push(Object {
            oid: r.get(0),
            schema: schema.to_string(),
            name: r.get(1),
            kind: if prokind == "p" { ObjectKind::Procedure } else { ObjectKind::Function },
            args: Some(r.get(3)),
            partition_of: None,
            comment: r.get(4),
            size_bytes: None,
            rows_estimate: None,
        });
    }

    let types = c
        .query(
            "select t.oid, t.typname, t.typtype::text, obj_description(t.oid, 'pg_type')
             from pg_type t
             join pg_namespace n on n.oid = t.typnamespace
             where n.nspname = $1
               and t.typtype in ('e','c','d','r')
               and (t.typtype <> 'c' or exists (select 1 from pg_class k where k.oid = t.typrelid and k.relkind = 'c'))
               and not exists (select 1 from pg_depend d
                               where d.classid = 'pg_type'::regclass and d.objid = t.oid and d.deptype = 'e')
             order by t.typname",
            &[&schema],
        )
        .await?;
    for r in &types {
        let t: String = r.get(2);
        out.push(Object {
            oid: r.get(0),
            schema: schema.to_string(),
            name: r.get(1),
            kind: match t.as_str() {
                "e" => ObjectKind::EnumType,
                "c" => ObjectKind::CompositeType,
                "d" => ObjectKind::DomainType,
                _ => ObjectKind::RangeType,
            },
            args: None,
            partition_of: None,
            comment: r.get(3),
            size_bytes: None,
            rows_estimate: None,
        });
    }
    Ok(out)
}

fn opt_char(s: Option<String>) -> Option<char> {
    s.and_then(|s| s.chars().next()).filter(|c| *c != ' ' && *c != '\0')
}

/// Columns, keys, constraints, indexes, triggers and policies of one relation.
pub async fn table_details(c: &Client, oid: u32) -> Result<TableDetails, CatalogError> {
    let mut d = TableDetails::default();

    for r in c
        .query(
            "select a.attnum, a.attname, format_type(a.atttypid, a.atttypmod), a.attnotnull,
                    pg_get_expr(ad.adbin, ad.adrelid), nullif(a.attidentity::text, ''), nullif(a.attgenerated::text, ''),
                    col_description(a.attrelid, a.attnum)
             from pg_attribute a
             left join pg_attrdef ad on ad.adrelid = a.attrelid and ad.adnum = a.attnum
             where a.attrelid = $1 and a.attnum > 0 and not a.attisdropped
             order by a.attnum",
            &[&oid],
        )
        .await?
    {
        d.columns.push(Column {
            position: r.get(0),
            name: r.get(1),
            data_type: r.get(2),
            not_null: r.get(3),
            default: r.get(4),
            identity: opt_char(r.get(5)),
            generated: opt_char(r.get(6)),
            comment: r.get(7),
        });
    }

    for r in c
        .query(
            "select conname, contype::text, pg_get_constraintdef(oid) from pg_constraint
             where conrelid = $1 and contype <> 'n' order by contype, conname",
            &[&oid],
        )
        .await?
    {
        let kind: String = r.get(1);
        let name: String = r.get(0);
        let definition: String = r.get(2);
        match kind.as_str() {
            "p" => d.keys.push(Key { name, kind: KeyKind::Primary, definition }),
            "u" => d.keys.push(Key { name, kind: KeyKind::Unique, definition }),
            "f" => d.keys.push(Key { name, kind: KeyKind::Foreign, definition }),
            other => d.constraints.push(Constraint { name, kind: other.chars().next().unwrap_or('c'), definition }),
        }
    }

    for r in c
        .query(
            "select ic.relname, pg_get_indexdef(i.indexrelid), i.indisunique, i.indisprimary
             from pg_index i join pg_class ic on ic.oid = i.indexrelid
             where i.indrelid = $1 order by ic.relname",
            &[&oid],
        )
        .await?
    {
        d.indexes.push(Index { name: r.get(0), definition: r.get(1), unique: r.get(2), primary: r.get(3) });
    }

    for r in c
        .query(
            "select tgname, pg_get_triggerdef(oid) from pg_trigger where tgrelid = $1 and not tgisinternal order by tgname",
            &[&oid],
        )
        .await?
    {
        d.triggers.push(Trigger { name: r.get(0), definition: r.get(1) });
    }

    for r in c
        .query(
            "select polname, polcmd::text, pg_get_expr(polqual, polrelid) from pg_policy where polrelid = $1 order by polname",
            &[&oid],
        )
        .await?
    {
        let cmd: String = r.get(1);
        d.policies.push(Policy { name: r.get(0), command: cmd.chars().next().unwrap_or('*'), using: r.get(2) });
    }
    Ok(d)
}

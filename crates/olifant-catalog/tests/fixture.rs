//! Catalog reads against the Docker fixtures, on Postgres 14 and the latest.
#![cfg(feature = "docker-tests")]

use olifant_catalog::*;
use olifant_connect::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

const PORTS: [(u16, &str); 2] = [(55432, "latest"), (55414, "14")];

fn profile(port: u16, user: &str) -> Profile {
    let mut p = Profile::new_direct("fixture", user);
    p.database = "olifant".into();
    p.mode = ConnectionMode::Direct(DirectSettings {
        host: "127.0.0.1".into(),
        port,
        ssl_mode: SslMode::Disable,
        ..Default::default()
    });
    p
}

async fn conn(port: u16, user: &str, db: Option<&str>) -> Result<Connection, ConnectError> {
    let p = profile(port, user);
    let d = build_dialer(p.clone()).await?;
    connect(d.clone(), p.clone(), db.map(String::from), Some(user.to_string()), std::future::pending()).await
}

async fn catalog(port: u16) -> Catalog {
    Catalog::new(Arc::new(conn(port, "olifant", None).await.unwrap())).await.unwrap()
}

fn find<'a>(objs: &'a [Object], name: &str) -> &'a Object {
    objs.iter().find(|o| o.name == name).unwrap_or_else(|| panic!("no object {name} in {:?}", objs.iter().map(|o| &o.name).collect::<Vec<_>>()))
}

#[tokio::test]
async fn server_level_lists() {
    for (port, v) in PORTS {
        let c = catalog(port).await;
        let all = c.databases(false).await.unwrap();
        // A superuser can read the data directory, so the creation time is known and recent;
        // our own session is the latest activity.
        let mine = all.iter().find(|d| d.name == "olifant").unwrap();
        assert!(mine.created_at.is_some_and(|t| t > 1_700_000_000), "{v}: created_at {:?}", mine.created_at);
        assert!(mine.last_active.is_some(), "{v}: last_active");
        let dbs: Vec<_> = all.iter().map(|d| d.name.clone()).collect();
        assert!(dbs.contains(&"olifant".to_string()) && dbs.contains(&"second".to_string()), "{v}: {dbs:?}");
        assert!(!dbs.contains(&"template0".to_string()), "templates are hidden");
        let s = c.server_objects(false).await.unwrap();
        assert!(s.roles.iter().any(|r| r.name == "limited" && r.can_login), "{v}");
        assert!(s.roles.iter().any(|r| r.name == "olifant" && r.superuser), "{v}");
        assert!(s.roles.iter().all(|r| !r.name.starts_with("pg_")), "built-in roles hidden");
        let x = c.db_extras(false).await.unwrap();
        assert!(x.extensions.iter().any(|e| e.name == "postgres_fdw"), "{v}");
        // Every schema's counts and size come with the database, without opening each schema.
        let sales = x.schemas.iter().find(|s| s.name == "sales").unwrap_or_else(|| panic!("{v}: no stats for sales in {:?}", x.schemas));
        assert!(sales.tables > 0 && sales.size_bytes > 0, "{v}: {sales:?}");
    }
}

#[tokio::test]
async fn schema_names_hide_system_schemas_until_asked() {
    for (port, v) in PORTS {
        let c = catalog(port).await;
        let names: Vec<_> = c.schemas(false, false).await.unwrap().into_iter().map(|s| s.name).collect();
        for n in ["sales", "hr", "secret", "empty_schema", "public"] {
            assert!(names.contains(&n.to_string()), "{v}: missing {n} in {names:?}");
        }
        assert!(!names.contains(&"pg_catalog".to_string()) && !names.contains(&"information_schema".to_string()));
        assert!(names.iter().all(|n| !n.starts_with("pg_toast")));
        let with: Vec<_> = c.schemas(true, false).await.unwrap().into_iter().map(|s| s.name).collect();
        assert!(with.contains(&"pg_catalog".to_string()) && with.contains(&"information_schema".to_string()));
    }
}

#[tokio::test]
async fn connecting_reads_no_schema_objects() {
    let c = catalog(55432).await;
    let before = c.server_reads();
    c.schemas(false, false).await.unwrap();
    assert_eq!(c.server_reads() - before, 1, "only schema names are read");
    assert!(c.quick_open("customers", 10).is_empty(), "nothing loaded yet");
}

#[tokio::test]
async fn schema_contains_every_object_kind() {
    for (port, v) in PORTS {
        let c = catalog(port).await;
        let objs = c.schema_objects("sales", false).await.unwrap();
        let kind = |n: &str| find(&objs, n).kind;
        assert_eq!(kind("customers"), ObjectKind::Table, "{v}");
        assert_eq!(kind("events"), ObjectKind::PartitionedTable);
        assert_eq!(kind("paid_orders"), ObjectKind::View);
        assert_eq!(kind("order_totals"), ObjectKind::MaterializedView);
        assert_eq!(kind("remote_customers"), ObjectKind::ForeignTable);
        assert_eq!(kind("invoice_seq"), ObjectKind::Sequence);
        assert_eq!(kind("add_tax"), ObjectKind::Function);
        assert_eq!(find(&objs, "add_tax").args.as_deref(), Some("amount numeric"));
        assert_eq!(kind("archive_orders"), ObjectKind::Procedure);
        assert_eq!(kind("order_status"), ObjectKind::EnumType);
        assert_eq!(kind("money_pair"), ObjectKind::CompositeType);
        assert_eq!(kind("positive_int"), ObjectKind::DomainType);
        // A table's own row type is not listed as a separate composite type.
        assert!(!objs.iter().any(|o| o.name == "customers" && o.kind == ObjectKind::CompositeType));
        assert_eq!(find(&objs, "customers").comment.as_deref(), Some("People who buy things"));
    }
}

#[tokio::test]
async fn partitions_point_at_their_parent() {
    let c = catalog(55432).await;
    let objs = c.schema_objects("sales", false).await.unwrap();
    let parent = find(&objs, "events");
    for n in ["events_2025", "events_2026"] {
        let p = find(&objs, n);
        assert_eq!(p.partition_of, Some((parent.oid, "events".to_string())), "{n}");
    }
    assert_eq!(find(&objs, "customers").partition_of, None);
}

#[tokio::test]
async fn extension_objects_are_not_listed_as_user_objects() {
    let c = catalog(55432).await;
    let objs = c.schema_objects("public", false).await.unwrap();
    assert!(!objs.iter().any(|o| o.name.starts_with("postgres_fdw")), "{:?}", objs.iter().map(|o| &o.name).collect::<Vec<_>>());
}

#[tokio::test]
async fn table_details_are_complete() {
    for (port, v) in PORTS {
        let c = catalog(port).await;
        let objs = c.schema_objects("sales", false).await.unwrap();
        let orders = c.table_details(find(&objs, "user_orders").oid, false).await.unwrap();
        let cols: Vec<_> = orders.columns.iter().map(|c| (c.name.as_str(), c.data_type.as_str())).collect();
        assert_eq!(
            cols,
            [("id", "bigint"), ("customer_id", "bigint"), ("status", "sales.order_status"), ("total", "numeric(12,2)"), ("note", "text")],
            "{v}"
        );
        assert!(orders.columns[0].default.as_deref().unwrap().contains("nextval"));
        assert!(orders.columns[1].not_null);
        assert!(orders.keys.iter().any(|k| k.kind == KeyKind::Primary));
        let fk = orders.keys.iter().find(|k| k.kind == KeyKind::Foreign).unwrap();
        assert!(fk.definition.contains("REFERENCES sales.customers(id)"), "{}", fk.definition);
        let idx: Vec<_> = orders.indexes.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(idx, ["user_orders_customer_idx", "user_orders_open_idx", "user_orders_pkey"]);
        assert!(orders.indexes.iter().any(|i| i.primary));
        assert_eq!(orders.triggers.len(), 1, "internal FK triggers are hidden");
        assert_eq!(orders.triggers[0].name, "user_orders_touch");
        assert_eq!(orders.policies.len(), 1);
        assert_eq!(orders.policies[0].name, "orders_all");

        let cust = c.table_details(find(&objs, "customers").oid, false).await.unwrap();
        assert_eq!(cust.columns[0].identity, Some('a'));
        assert_eq!(cust.keys.iter().filter(|k| k.kind == KeyKind::Unique).count(), 1);
        assert_eq!(cust.constraints.len(), 1);
        assert_eq!(cust.constraints[0].name, "email_has_at");
    }
}

#[tokio::test]
async fn cache_serves_repeat_reads_and_refresh_sees_changes() {
    let c = catalog(55432).await;
    c.schema_objects("hr", false).await.unwrap();
    let reads = c.server_reads();
    let again = c.schema_objects("hr", false).await.unwrap();
    assert_eq!(c.server_reads(), reads, "re-expanding uses the cache");
    assert!(!again.iter().any(|o| o.name == "contractors"));

    // Another session creates a table.
    let other = conn(55432, "olifant", None).await.unwrap();
    other.client.batch_execute("create table hr.contractors (id int primary key)").await.unwrap();
    let stale = c.schema_objects("hr", false).await.unwrap();
    assert!(!stale.iter().any(|o| o.name == "contractors"), "cache is not refreshed on its own");

    let fresh = c.schema_objects("hr", true).await.unwrap();
    assert!(fresh.iter().any(|o| o.name == "contractors"));
    other.client.batch_execute("drop table hr.contractors").await.unwrap();
}

#[tokio::test]
async fn refresh_drops_stale_table_details() {
    let c = catalog(55432).await;
    let objs = c.schema_objects("hr", false).await.unwrap();
    let oid = find(&objs, "employees").oid;
    let before = c.table_details(oid, false).await.unwrap();
    assert_eq!(before.columns.len(), 2);
    let other = conn(55432, "olifant", None).await.unwrap();
    other.client.batch_execute("alter table hr.employees add column email text").await.unwrap();
    assert_eq!(c.table_details(oid, false).await.unwrap().columns.len(), 2, "cached");
    c.schema_objects("hr", true).await.unwrap();
    assert_eq!(c.table_details(oid, false).await.unwrap().columns.len(), 3, "schema refresh clears table details");
    other.client.batch_execute("alter table hr.employees drop column email").await.unwrap();
}

#[tokio::test]
async fn quick_open_finds_by_fuzzy_name() {
    let c = catalog(55432).await;
    c.schema_objects("sales", false).await.unwrap();
    c.schema_objects("hr", false).await.unwrap();
    let hits = c.quick_open("usrord", 10);
    assert_eq!(hits.first().map(|h| h.object.name.as_str()), Some("user_orders"), "{hits:?}");
    let hits = c.quick_open("emp", 10);
    assert_eq!(hits.first().map(|h| (h.object.schema.as_str(), h.object.name.as_str())), Some(("hr", "employees")));
    assert!(c.quick_open("zzzz", 10).is_empty());
    assert!(c.quick_open("o", 3).len() <= 3);
}

#[tokio::test]
async fn catalog_reads_do_not_wait_behind_a_slow_query() {
    let user_session = Arc::new(conn(55432, "olifant", None).await.unwrap());
    let slow = {
        let s = user_session.clone();
        tokio::spawn(async move { s.client.simple_query("select pg_sleep(3)").await })
    };
    tokio::time::sleep(Duration::from_millis(200)).await; // let the sleep start
    let c = catalog(55432).await;
    let t = Instant::now();
    c.schemas(false, false).await.unwrap();
    c.schema_objects("sales", false).await.unwrap();
    assert!(t.elapsed() < Duration::from_secs(1), "catalog took {:?}", t.elapsed());
    slow.abort();
}

#[tokio::test]
async fn unsupported_old_servers_are_refused_with_a_clear_message() {
    // `check_version` compares against 14; exercise the message with the real constant.
    assert_eq!(olifant_catalog::queries::MIN_VERSION_NUM, 140_000);
    let e = CatalogError::UnsupportedVersion { found: "13.9".into() };
    assert!(e.to_string().contains("Postgres 14 or later"));
}

#[tokio::test]
async fn another_database_needs_its_own_connection() {
    let first = catalog(55432).await;
    let second = Catalog::new(Arc::new(conn(55432, "olifant", Some("second")).await.unwrap())).await.unwrap();
    let a: Vec<_> = first.schemas(false, false).await.unwrap().into_iter().map(|s| s.name).collect();
    let b: Vec<_> = second.schemas(false, false).await.unwrap().into_iter().map(|s| s.name).collect();
    assert!(a.contains(&"sales".to_string()) && !a.contains(&"other".to_string()));
    assert!(b.contains(&"other".to_string()) && !b.contains(&"sales".to_string()));
}

#[tokio::test]
async fn a_database_the_role_cannot_open_fails_alone() {
    // `limited` may open `olifant` but not `second`.
    let ok = Catalog::new(Arc::new(conn(55432, "limited", None).await.unwrap())).await.unwrap();
    assert!(ok.schemas(false, false).await.unwrap().iter().any(|s| s.name == "sales"));
    let err = conn(55432, "limited", Some("second")).await.err().unwrap();
    assert!(matches!(&err, ConnectError::Server(m) if m.contains("permission denied")), "{err:?}");
    // The first database is still fully usable afterwards.
    assert!(ok.schema_objects("sales", false).await.is_ok());
}

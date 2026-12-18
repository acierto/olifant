//! DDL generation against the Docker fixtures, on Postgres 14 and the latest.
//!
//! The round trip: generate DDL for an object in the fixture database, run it in an
//! empty scratch database, read the object's catalog details from both and compare.
//! The details are read by `table_details`, which does not use the generator, so a
//! mistake made twice by the generator cannot cancel itself out.
#![cfg(feature = "docker-tests")]

use olifant_catalog::ddl::{DdlTarget, ddl};
use olifant_catalog::{ObjectKind, queries};
use olifant_connect::*;
use std::sync::atomic::{AtomicU32, Ordering};

const PORTS: [(u16, &str); 2] = [(55432, "latest"), (55414, "14")];
static N: AtomicU32 = AtomicU32::new(0);

async fn conn(port: u16, db: &str) -> Connection {
    let mut p = Profile::new_direct("ddl", "olifant");
    p.database = db.into();
    p.mode = ConnectionMode::Direct(DirectSettings { host: "127.0.0.1".into(), port, ssl_mode: SslMode::Disable, ..Default::default() });
    let d = build_dialer(p.clone()).await.unwrap();
    connect(d, p, Some(db.into()), Some("olifant".into()), std::future::pending()).await.unwrap()
}

async fn oid(c: &Connection, qualified: &str) -> u32 {
    c.client.query_one("select $1::text::regclass::oid", &[&qualified]).await.unwrap().get(0)
}

async fn type_oid(c: &Connection, qualified: &str) -> u32 {
    c.client.query_one("select $1::text::regtype::oid", &[&qualified]).await.unwrap().get(0)
}

async fn run_script(c: &Connection, sql: &str) {
    c.client.batch_execute(sql).await.unwrap_or_else(|e| panic!("{e:?}\n--- script ---\n{sql}"));
}

/// A scratch database that is dropped at the end of the test.
struct Scratch {
    admin: Connection,
    name: String,
    pub conn: Connection,
}

impl Scratch {
    async fn new(port: u16) -> Scratch {
        let name = format!("olifant_ddl_{}_{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst));
        let admin = conn(port, "postgres").await;
        admin.client.batch_execute(&format!("create database {name}")).await.unwrap();
        let c = conn(port, &name).await;
        Scratch { admin, name, conn: c }
    }

    async fn drop_db(self) {
        let Scratch { admin, name, conn } = self;
        drop(conn);
        let _ = admin.client.batch_execute(&format!("drop database if exists {name} with (force)")).await;
    }
}

async fn tables_equal(src: &Connection, dst: &Connection, name: &str, label: &str) {
    let a = queries::table_details(&src.client, oid(src, name).await).await.unwrap();
    let b = queries::table_details(&dst.client, oid(dst, name).await).await.unwrap();
    assert_eq!(a.columns, b.columns, "{label}: columns of {name}");
    assert_eq!(a.keys, b.keys, "{label}: keys of {name}");
    assert_eq!(a.constraints, b.constraints, "{label}: constraints of {name}");
    assert_eq!(a.indexes, b.indexes, "{label}: indexes of {name}");
    assert_eq!(a.triggers, b.triggers, "{label}: triggers of {name}");
    assert_eq!(a.policies, b.policies, "{label}: policies of {name}");
}

async fn object_ddl(c: &Connection, qualified: &str, kind: ObjectKind) -> String {
    ddl(&c.client, &DdlTarget::Object { oid: oid(c, qualified).await, kind }).await.unwrap()
}

#[tokio::test]
async fn views_functions_and_sub_objects_use_the_servers_definitions() {
    for (port, label) in PORTS {
        let c = conn(port, "olifant").await;
        let v = object_ddl(&c, "sales.paid_orders", ObjectKind::View).await;
        assert!(v.starts_with("CREATE OR REPLACE VIEW sales.paid_orders AS\n"), "{label}: {v}");
        assert!(v.contains("user_orders") && v.contains("'paid'") && v.trim_end().ends_with(';'), "{label}: {v}");

        let m = object_ddl(&c, "sales.order_totals", ObjectKind::MaterializedView).await;
        assert!(m.starts_with("CREATE MATERIALIZED VIEW sales.order_totals AS"), "{label}: {m}");
        assert!(m.contains("WITH DATA;") || m.contains("WITH NO DATA;"), "{label}: {m}");

        let f: u32 = c.client.query_one("select 'sales.add_tax(numeric)'::regprocedure::oid", &[]).await.unwrap().get(0);
        let text = ddl(&c.client, &DdlTarget::Object { oid: f, kind: ObjectKind::Function }).await.unwrap();
        assert!(text.starts_with("CREATE OR REPLACE FUNCTION sales.add_tax(amount numeric)"), "{label}: {text}");
        assert!(text.contains("amount * 1.2") && text.ends_with(';'), "{label}: {text}");

        let p: u32 = c.client.query_one("select 'sales.archive_orders(interval)'::regprocedure::oid", &[]).await.unwrap().get(0);
        let text = ddl(&c.client, &DdlTarget::Object { oid: p, kind: ObjectKind::Procedure }).await.unwrap();
        assert!(text.starts_with("CREATE OR REPLACE PROCEDURE sales.archive_orders"), "{label}: {text}");

        let t = oid(&c, "sales.user_orders").await;
        let i = ddl(&c.client, &DdlTarget::Index { table_oid: t, name: "user_orders_open_idx".into() }).await.unwrap();
        assert!(i.contains("CREATE INDEX user_orders_open_idx ON sales.user_orders") && i.contains("WHERE"), "{label}: {i}");
        let k = ddl(&c.client, &DdlTarget::Constraint { table_oid: t, name: "user_orders_customer_id_fkey".into() }).await.unwrap();
        assert!(k.starts_with("ALTER TABLE ONLY sales.user_orders\n    ADD CONSTRAINT user_orders_customer_id_fkey FOREIGN KEY (customer_id) REFERENCES sales.customers(id)"), "{label}: {k}");
        let g = ddl(&c.client, &DdlTarget::Trigger { table_oid: t, name: "user_orders_touch".into() }).await.unwrap();
        assert!(g.contains("CREATE TRIGGER user_orders_touch BEFORE UPDATE ON sales.user_orders"), "{label}: {g}");
        let pol = ddl(&c.client, &DdlTarget::Policy { table_oid: t, name: "orders_all".into() }).await.unwrap();
        assert_eq!(pol, "CREATE POLICY orders_all ON sales.user_orders\n    USING (true);", "{label}");
    }
}

#[tokio::test]
async fn a_missing_object_is_an_error_not_empty_text() {
    let c = conn(55432, "olifant").await;
    let e = ddl(&c.client, &DdlTarget::Object { oid: 1, kind: ObjectKind::Table }).await.unwrap_err();
    assert!(e.to_string().contains("no longer exists"), "{e}");
    let e = ddl(&c.client, &DdlTarget::Index { table_oid: oid(&c, "sales.customers").await, name: "nope".into() }).await.unwrap_err();
    assert!(e.to_string().contains("no longer exists"), "{e}");
}

/// Every fixture object, in an order that can be created from nothing.
const FIXTURE_ORDER: &[(&str, ObjectKind)] = &[
    ("sales.invoice_seq", ObjectKind::Sequence),
    ("sales.customers", ObjectKind::Table),
    ("sales.user_orders", ObjectKind::Table),
    ("sales.events", ObjectKind::PartitionedTable),
    ("sales.events_2025", ObjectKind::Table),
    ("sales.events_2026", ObjectKind::Table),
    ("hr.employees", ObjectKind::Table),
    ("secret.vault", ObjectKind::Table),
    ("sales.paid_orders", ObjectKind::View),
    ("sales.order_totals", ObjectKind::MaterializedView),
    ("sales.remote_customers", ObjectKind::ForeignTable),
];

#[tokio::test]
async fn fixture_objects_round_trip_into_an_empty_database() {
    for (port, label) in PORTS {
        let src = conn(port, "olifant").await;
        let scratch = Scratch::new(port).await;
        let dst = &scratch.conn;

        // What DDL for single objects cannot contain: schemas, extensions, servers, and the
        // types and functions that tables refer to. Types and functions come from the generator too.
        run_script(dst, "create schema sales; create schema hr; create schema secret; create extension postgres_fdw; \
                         create server loopback foreign data wrapper postgres_fdw options (host 'localhost', dbname 'olifant');").await;
        for t in ["sales.order_status", "sales.money_pair", "sales.positive_int"] {
            let o = type_oid(&src, t).await;
            let kind = match t {
                "sales.order_status" => ObjectKind::EnumType,
                "sales.money_pair" => ObjectKind::CompositeType,
                _ => ObjectKind::DomainType,
            };
            run_script(dst, &ddl(&src.client, &DdlTarget::Object { oid: o, kind }).await.unwrap()).await;
        }
        let f: u32 = src.client.query_one("select 'sales.touch_order()'::regprocedure::oid", &[]).await.unwrap().get(0);
        run_script(dst, &ddl(&src.client, &DdlTarget::Object { oid: f, kind: ObjectKind::Function }).await.unwrap()).await;

        for (name, kind) in FIXTURE_ORDER {
            let text = object_ddl(&src, name, *kind).await;
            run_script(dst, &text).await;
            if matches!(kind, ObjectKind::Table | ObjectKind::PartitionedTable | ObjectKind::MaterializedView) {
                tables_equal(&src, dst, name, label).await;
            }
            // A second pass: DDL generated from the recreated object is the same text.
            let again = object_ddl(dst, name, *kind).await;
            assert_eq!(text, again, "{label}: {name} did not survive a round trip");
        }

        // Comments are part of it.
        let c: Option<String> = dst.client.query_one("select obj_description('sales.customers'::regclass, 'pg_class')", &[]).await.unwrap().get(0);
        assert_eq!(c.as_deref(), Some("People who buy things"), "{label}");
        let rls: bool = dst.client.query_one("select relrowsecurity from pg_class where oid = 'sales.user_orders'::regclass", &[]).await.unwrap().get(0);
        assert!(rls, "{label}: row level security is kept");
        scratch.drop_db().await;
    }
}

#[tokio::test]
async fn table_ddl_reads_well() {
    let c = conn(55432, "olifant").await;
    let t = object_ddl(&c, "sales.customers", ObjectKind::Table).await;
    assert!(t.starts_with("CREATE TABLE sales.customers (\n    id bigint GENERATED ALWAYS AS IDENTITY NOT NULL,\n"), "{t}");
    assert!(t.contains("created_at timestamp with time zone DEFAULT now() NOT NULL"), "{t}");
    assert!(t.contains("CONSTRAINT customers_pkey PRIMARY KEY (id)") && t.contains("CONSTRAINT email_has_at CHECK"), "{t}");
    assert!(t.contains("COMMENT ON TABLE sales.customers IS 'People who buy things';"), "{t}");

    let o = object_ddl(&c, "sales.user_orders", ObjectKind::Table).await;
    assert!(o.starts_with("CREATE SEQUENCE sales.user_orders_id_seq\n    AS bigint"), "serial column: its sequence comes first\n{o}");
    assert!(o.contains("DEFAULT nextval('sales.user_orders_id_seq'::regclass)"), "{o}");
    assert!(o.contains("ALTER SEQUENCE sales.user_orders_id_seq OWNED BY sales.user_orders.id;"), "{o}");
    assert!(o.contains("ADD CONSTRAINT user_orders_customer_id_fkey FOREIGN KEY"), "foreign key after the table:\n{o}");
    assert!(o.contains("CREATE INDEX user_orders_open_idx") && o.contains("ENABLE ROW LEVEL SECURITY;") && o.contains("CREATE POLICY orders_all"), "{o}");
    assert!(!o.contains("user_orders_pkey ON"), "the primary key's index is not repeated:\n{o}");

    let e = object_ddl(&c, "sales.events", ObjectKind::PartitionedTable).await;
    assert!(e.contains("PARTITION BY RANGE (happened)"), "{e}");
    let p = object_ddl(&c, "sales.events_2025", ObjectKind::Table).await;
    assert!(p.starts_with("CREATE TABLE sales.events_2025 PARTITION OF sales.events\n    FOR VALUES FROM ('2025-01-01') TO ('2026-01-01');"), "{p}");

    let f = object_ddl(&c, "sales.remote_customers", ObjectKind::ForeignTable).await;
    assert!(f.contains("CREATE FOREIGN TABLE sales.remote_customers (") && f.contains("SERVER loopback") && f.contains("OPTIONS (schema_name 'sales', table_name 'customers')"), "{f}");
}

#[tokio::test]
async fn awkward_tables_round_trip() {
    for (port, label) in PORTS {
        let src = conn(port, "olifant").await;
        run_script(&src, "drop schema if exists ddl_x cascade; create schema ddl_x;").await;
        let setup = r#"
            create type ddl_x.mood as enum ('sad', 'it''s ok', 'happy');
            create type ddl_x.pair as (a int, "Second Field" text);
            create domain ddl_x.pct as numeric(5,2) default 0 not null constraint pct_range check (value between 0 and 100);
            create type ddl_x.irange as range (subtype = int4);
            create sequence ddl_x.cyc as smallint increment by 2 minvalue 10 maxvalue 20 start 12 cache 3 cycle;

            create table ddl_x."Weird Name" (
                "Mixed Case" int generated by default as identity (start with 5 increment by 3 cache 2) primary key,
                "select" text collate "C" not null default 'x''y',
                total numeric generated always as ("Mixed Case" * 2) stored,
                m ddl_x.mood default 'happy',
                p ddl_x.pair,
                d ddl_x.pct,
                r ddl_x.irange,
                tags text[] default '{}',
                big bigserial,
                constraint "odd name" check (length("select") < 50),
                unique (big)
            ) with (fillfactor = 70);
            create unique index weird_lower on ddl_x."Weird Name" (lower("select")) where "Mixed Case" > 0;
            create index weird_incl on ddl_x."Weird Name" ("Mixed Case") include (big);
            comment on table ddl_x."Weird Name" is 'it''s a "table"';
            comment on column ddl_x."Weird Name"."select" is E'line1\nback\\slash';
            create unlogged table ddl_x.fast (a int);
            create table ddl_x.parent (id int, v text);
            create table ddl_x.child (extra int) inherits (ddl_x.parent);
            create table ddl_x.lst (k text not null, v int) partition by list (k);
            create table ddl_x.lst_a partition of ddl_x.lst for values in ('a', 'b');
            create table ddl_x.lst_d partition of ddl_x.lst default;
            create table ddl_x.refs (id int primary key, parent_id int references ddl_x.refs(id) deferrable initially deferred);
            create table ddl_x.excl (r int4range, exclude using gist (r with &&));
            create function ddl_x.trg() returns trigger language plpgsql as $$ begin return new; end $$;
            create trigger t1 before insert on ddl_x.fast for each row execute function ddl_x.trg();
            alter table ddl_x.fast enable row level security;
            alter table ddl_x.fast force row level security;
            create policy p_restrictive on ddl_x.fast as restrictive for update to public, current_user using (a > 0) with check (a < 100);
        "#;
        run_script(&src, setup).await;

        let scratch = Scratch::new(port).await;
        let dst = &scratch.conn;
        run_script(dst, "create schema ddl_x").await;
        let types = [("ddl_x.mood", ObjectKind::EnumType), ("ddl_x.pair", ObjectKind::CompositeType), ("ddl_x.pct", ObjectKind::DomainType), ("ddl_x.irange", ObjectKind::RangeType)];
        for (n, k) in types {
            let text = ddl(&src.client, &DdlTarget::Object { oid: type_oid(&src, n).await, kind: k }).await.unwrap();
            run_script(dst, &text).await;
            let again = ddl(&dst.client, &DdlTarget::Object { oid: type_oid(dst, n).await, kind: k }).await.unwrap();
            assert_eq!(text, again, "{label}: type {n}");
        }
        let seq = object_ddl(&src, "ddl_x.cyc", ObjectKind::Sequence).await;
        run_script(dst, &seq).await;
        assert_eq!(seq, object_ddl(dst, "ddl_x.cyc", ObjectKind::Sequence).await, "{label}");
        assert!(seq.contains("CYCLE") && seq.contains("MINVALUE 10") && seq.contains("AS smallint"), "{label}: {seq}");

        let fn_oid: u32 = src.client.query_one("select 'ddl_x.trg()'::regprocedure::oid", &[]).await.unwrap().get(0);
        run_script(dst, &ddl(&src.client, &DdlTarget::Object { oid: fn_oid, kind: ObjectKind::Function }).await.unwrap()).await;

        let tables = [
            ("ddl_x.\"Weird Name\"", ObjectKind::Table),
            ("ddl_x.fast", ObjectKind::Table),
            ("ddl_x.parent", ObjectKind::Table),
            ("ddl_x.child", ObjectKind::Table),
            ("ddl_x.lst", ObjectKind::PartitionedTable),
            ("ddl_x.lst_a", ObjectKind::Table),
            ("ddl_x.lst_d", ObjectKind::Table),
            ("ddl_x.refs", ObjectKind::Table),
            ("ddl_x.excl", ObjectKind::Table),
        ];
        for (n, k) in tables {
            let text = object_ddl(&src, n, k).await;
            run_script(dst, &text).await;
            tables_equal(&src, dst, n, label).await;
            let again = object_ddl(dst, n, k).await;
            assert_eq!(text, again, "{label}: {n}");
        }
        // Things the catalog structs above do not cover.
        let q = "select relpersistence::text, coalesce(reloptions::text, ''), relrowsecurity, relforcerowsecurity from pg_class where oid = $1::text::regclass";
        for n in ["ddl_x.fast", "ddl_x.\"Weird Name\""] {
            let a = src.client.query_one(q, &[&n]).await.unwrap();
            let b = dst.client.query_one(q, &[&n]).await.unwrap();
            for i in 0..4 {
                assert_eq!(a.try_get::<_, String>(i).ok(), b.try_get::<_, String>(i).ok(), "{label}: {n} column {i}");
            }
        }
        let cm = "select col_description('ddl_x.\"Weird Name\"'::regclass, 2), obj_description('ddl_x.\"Weird Name\"'::regclass, 'pg_class')";
        let a = src.client.query_one(cm, &[]).await.unwrap();
        let b = dst.client.query_one(cm, &[]).await.unwrap();
        assert_eq!(a.get::<_, Option<String>>(0), b.get::<_, Option<String>>(0), "{label}: column comment with newline and backslash");
        assert_eq!(a.get::<_, Option<String>>(1), b.get::<_, Option<String>>(1), "{label}: table comment with quotes");
        let ident = "select attidentity::text, (select (seqstart, seqincrement, seqcache)::text from pg_sequence s join pg_depend d on d.objid = s.seqrelid and d.deptype = 'i' where d.refobjid = a.attrelid and d.refobjsubid = a.attnum) from pg_attribute a where attrelid = 'ddl_x.\"Weird Name\"'::regclass and attnum = 1";
        let a = src.client.query_one(ident, &[]).await.unwrap();
        let b = dst.client.query_one(ident, &[]).await.unwrap();
        assert_eq!(a.get::<_, String>(1), b.get::<_, String>(1), "{label}: identity options");

        scratch.drop_db().await;
        run_script(&src, "drop schema ddl_x cascade").await;
    }
}

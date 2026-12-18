//! Editing against the Docker fixtures: model loading and the guarded submit.
#![cfg(feature = "docker-tests")]

use olifant_connect::*;
use olifant_edit::*;
use olifant_engine::edit::{Applied, SubmitFailure};
use olifant_engine::*;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;

struct T {
    _engine: Engine,
    rx: UnboundedReceiver<Event>,
    h: Handle,
    c: ConsoleId,
    other: ConsoleId,
}

async fn recv(rx: &mut UnboundedReceiver<Event>) -> Event {
    tokio::time::timeout(Duration::from_secs(30), rx.recv()).await.expect("no event in 30s").expect("closed")
}

async fn start(port: u16, read_only: bool) -> T {
    let mut p = Profile::new_direct("edit-test", "olifant");
    p.database = "olifant".into();
    p.read_only = read_only;
    p.mode = ConnectionMode::Direct(DirectSettings { host: "127.0.0.1".into(), port, ssl_mode: SslMode::Disable, ..Default::default() });
    let (engine, mut rx) = Engine::start_with_history(None).unwrap();
    let h = engine.handle();
    h.connect(p, Some("olifant".into()));
    let session = loop {
        match recv(&mut rx).await {
            Event::Connected { session, .. } => break session,
            Event::ConnectFailed { error, .. } => panic!("{error}"),
            _ => {}
        }
    };
    let mut open = async |h: &Handle, rx: &mut UnboundedReceiver<Event>| {
        let req = h.open_console(session, None);
        loop {
            if let Event::Console(ConsoleEvent::Opened { request, console, .. }) = recv(rx).await
                && request == req
            {
                return console;
            }
        }
    };
    let c = open(&h, &mut rx).await;
    let other = open(&h, &mut rx).await;
    T { _engine: engine, rx, h, c, other }
}

impl T {
    async fn sql(&mut self, c: ConsoleId, sql: &str) {
        let run = self.h.run(c, vec![sql.into()], true);
        loop {
            match recv(&mut self.rx).await {
                Event::Console(ConsoleEvent::StatementFinished { outcome: Outcome::Error(e), .. }) => panic!("{sql}: {}", e.message),
                Event::Console(ConsoleEvent::RunFinished { run: r, .. }) if r == run => return,
                _ => {}
            }
        }
    }

    /// First column of every row a query returns, as text.
    async fn column(&mut self, c: ConsoleId, sql: &str) -> Vec<String> {
        let run = self.h.run(c, vec![sql.into()], true);
        let mut out = vec![];
        loop {
            match recv(&mut self.rx).await {
                Event::Console(ConsoleEvent::Rows { rows, .. }) => out.extend(rows.into_iter().filter_map(|r| r[0].display())),
                Event::Console(ConsoleEvent::RunFinished { run: r, .. }) if r == run => return out,
                _ => {}
            }
        }
    }

    async fn model(&mut self, schema: &str, table: &str) -> TableModel {
        let req = self.h.load_table_model(self.c, schema, table);
        loop {
            if let Event::Console(ConsoleEvent::TableModel { request, result, .. }) = recv(&mut self.rx).await
                && request == req
            {
                return result.unwrap();
            }
        }
    }

    async fn submit(&mut self, c: ConsoleId, st: Vec<Statement>) -> Result<Vec<Applied>, SubmitFailure> {
        let req = self.h.submit_changes(c, st);
        loop {
            if let Event::Console(ConsoleEvent::SubmitDone { request, result, .. }) = recv(&mut self.rx).await
                && request == req
            {
                return result;
            }
        }
    }
}

fn s(v: &str) -> Option<String> {
    Some(v.to_string())
}

#[tokio::test]
async fn model_detects_the_key_and_columns() {
    let mut t = start(55432, false).await;
    t.sql(t.c, "drop table if exists public.ed_pk, public.ed_uq, public.ed_none cascade").await;
    t.sql(t.c, "create table public.ed_pk (id serial primary key, name text not null, made timestamptz default now(), total numeric generated always as (id * 2) stored)").await;
    t.sql(t.c, "create table public.ed_uq (code text not null unique, v int)").await;
    t.sql(t.c, "create table public.ed_none (a int, b text)").await;
    t.sql(t.c, "create view public.ed_view as select * from public.ed_pk").await;

    let m = t.model("public", "ed_pk").await;
    assert!(m.is_editable(), "{:?}", m.read_only);
    assert_eq!(m.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["id", "name", "made", "total"]);
    assert_eq!(m.key, vec![0]);
    assert!(m.columns[0].has_default && m.columns[1].not_null && m.columns[3].generated == Some('s'));
    assert_eq!(m.columns[2].type_name, "timestamp with time zone");

    let m = t.model("public", "ed_uq").await;
    assert!(m.is_editable() && m.key == vec![0], "unique index on a NOT NULL column identifies rows");

    let m = t.model("public", "ed_none").await;
    assert!(!m.is_editable());
    assert!(m.clone().with_match_all().is_editable(), "the user can opt in");

    assert!(!t.model("public", "ed_view").await.is_editable());
    let req = t.h.load_table_model(t.c, "public", "does_not_exist");
    loop {
        if let Event::Console(ConsoleEvent::TableModel { request, result, .. }) = recv(&mut t.rx).await
            && request == req
        {
            assert!(result.unwrap_err().contains("not found"));
            break;
        }
    }
    t.sql(t.c, "drop view public.ed_view").await;
    t.sql(t.c, "drop table public.ed_pk, public.ed_uq, public.ed_none").await;
}

#[tokio::test]
async fn submit_applies_all_changes_and_reads_back_server_defaults() {
    let mut t = start(55432, false).await;
    t.sql(t.c, "drop table if exists public.ed_a").await;
    t.sql(t.c, "create table public.ed_a (id serial primary key, name text not null, tag text default 'dflt', total numeric generated always as (id * 2) stored)").await;
    t.sql(t.c, "insert into public.ed_a (name) values ('one'), ('two'), ('three')").await;
    let m = t.model("public", "ed_a").await;

    let mut cs = ChangeSet::new();
    cs.edit(&m, 1, &[s("1"), s("one"), s("dflt"), s("2")], 1, NewValue::Text("ONE".into())).unwrap();
    cs.delete(&m, 2, &[s("2"), s("two"), s("dflt"), s("4")]).unwrap();
    let n = cs.add_row(&m).unwrap();
    cs.set_new_cell(&m, n, 1, NewValue::Text("four".into())).unwrap();
    let applied = t.submit(t.c, cs.statements(&m).unwrap()).await.unwrap();
    assert_eq!(applied.len(), 3);
    let ins = applied.iter().find(|a| a.kind == Kind::Insert).unwrap();
    assert_eq!(ins.values, vec![s("4"), s("four"), s("dflt"), s("8")], "id, default tag and generated total come back");
    let upd = applied.iter().find(|a| a.kind == Kind::Update).unwrap();
    assert_eq!(upd.values[1], s("ONE"));

    // Visible to another connection: it was committed.
    let rows = t.column(t.other, "select name from public.ed_a order by id").await;
    assert_eq!(rows, ["ONE", "three", "four"]);
    t.sql(t.c, "drop table public.ed_a").await;
}

#[tokio::test]
async fn a_concurrent_change_rolls_everything_back() {
    let mut t = start(55432, false).await;
    t.sql(t.c, "drop table if exists public.ed_b").await;
    t.sql(t.c, "create table public.ed_b (id int primary key, name text, note text)").await;
    t.sql(t.c, "insert into public.ed_b values (1,'a','x'), (2,'b','y')").await;
    let m = t.model("public", "ed_b").await;

    // Someone else edits row 2 after our grid loaded it.
    t.sql(t.other, "update public.ed_b set name = 'changed' where id = 2").await;

    let mut cs = ChangeSet::new();
    cs.edit(&m, 1, &[s("1"), s("a"), s("x")], 1, NewValue::Text("A".into())).unwrap();
    cs.edit(&m, 2, &[s("2"), s("b"), s("y")], 1, NewValue::Text("B".into())).unwrap();
    let err = t.submit(t.c, cs.statements(&m).unwrap()).await.unwrap_err();
    assert!(err.rolled_back);
    assert_eq!(err.row, Some(2), "{err:?}");
    assert!(err.message.contains("changed or deleted by someone else"), "{}", err.message);
    let rows = t.column(t.other, "select name from public.ed_b order by id").await;
    assert_eq!(rows, ["a", "changed"], "row 1's edit was undone with the rest");

    // A deleted row is caught the same way.
    t.sql(t.other, "delete from public.ed_b where id = 1").await;
    let mut cs = ChangeSet::new();
    cs.delete(&m, 1, &[s("1"), s("a"), s("x")]).unwrap();
    let err = t.submit(t.c, cs.statements(&m).unwrap()).await.unwrap_err();
    assert!(err.message.contains("someone else"), "{}", err.message);
    t.sql(t.c, "drop table public.ed_b").await;
}

#[tokio::test]
async fn a_constraint_violation_rolls_back_and_names_the_problem() {
    let mut t = start(55432, false).await;
    t.sql(t.c, "drop table if exists public.ed_c").await;
    t.sql(t.c, "create table public.ed_c (id int primary key, name text unique)").await;
    t.sql(t.c, "insert into public.ed_c values (1,'a'), (2,'b')").await;
    let m = t.model("public", "ed_c").await;
    let mut cs = ChangeSet::new();
    cs.edit(&m, 1, &[s("1"), s("a")], 1, NewValue::Text("z".into())).unwrap();
    cs.edit(&m, 2, &[s("2"), s("b")], 1, NewValue::Text("z".into())).unwrap();
    let err = t.submit(t.c, cs.statements(&m).unwrap()).await.unwrap_err();
    assert!(err.message.contains("duplicate key"), "{}", err.message);
    assert_eq!(t.column(t.other, "select name from public.ed_c order by id").await, ["a", "b"]);
    t.sql(t.c, "drop table public.ed_c").await;
}

#[tokio::test]
async fn nulls_empty_strings_and_awkward_text_survive_the_round_trip() {
    let mut t = start(55432, false).await;
    t.sql(t.c, "drop table if exists public.ed_d").await;
    t.sql(t.c, "create table public.ed_d (id int primary key, v text, j jsonb, ts timestamptz, arr int[])").await;
    t.sql(t.c, "insert into public.ed_d values (1, null, '{\"a\": 1}', '2020-01-02 03:04:05+00', '{1,2}')").await;
    let m = t.model("public", "ed_d").await;
    let orig = [s("1"), None, s("{\"a\": 1}"), s("2020-01-02 03:04:05+00"), s("{1,2}")];
    let mut cs = ChangeSet::new();
    cs.edit(&m, 1, &orig, 1, NewValue::Text(String::new())).unwrap();
    cs.edit(&m, 1, &orig, 2, NewValue::Text("{\"b\": [1, 2]}".into())).unwrap();
    cs.edit(&m, 1, &orig, 4, NewValue::Text("{3,4}".into())).unwrap();
    let applied = t.submit(t.c, cs.statements(&m).unwrap()).await.unwrap();
    assert_eq!(applied[0].values[1], s(""), "empty string, not NULL");
    assert_eq!(applied[0].values[4], s("{3,4}"));
    // Edit the same row again from the values it now has: json compared as text, timestamptz as itself.
    let now = applied[0].values.clone();
    let mut cs = ChangeSet::new();
    cs.edit(&m, 1, &now, 1, NewValue::Null).unwrap();
    cs.edit(&m, 1, &now, 2, NewValue::Text("{}".into())).unwrap();
    cs.edit(&m, 1, &now, 3, NewValue::Text("2021-05-06 07:08:09+00".into())).unwrap();
    let applied = t.submit(t.c, cs.statements(&m).unwrap()).await.unwrap();
    assert_eq!(applied[0].values[1], None);
    assert!(applied[0].values[3].as_deref().unwrap().starts_with("2021-05-06"));
    // The text of a value that looks like SQL is data.
    let now = applied[0].values.clone();
    let mut cs = ChangeSet::new();
    cs.edit(&m, 1, &now, 1, NewValue::Text("x'); drop table public.ed_d; --".into())).unwrap();
    t.submit(t.c, cs.statements(&m).unwrap()).await.unwrap();
    assert_eq!(t.column(t.other, "select v from public.ed_d").await, ["x'); drop table public.ed_d; --"]);
    t.sql(t.c, "drop table public.ed_d").await;
}

#[tokio::test]
async fn submit_inside_a_user_transaction_waits_for_their_commit() {
    let mut t = start(55432, false).await;
    t.sql(t.c, "drop table if exists public.ed_e").await;
    t.sql(t.c, "create table public.ed_e (id int primary key, v text)").await;
    t.sql(t.c, "insert into public.ed_e values (1, 'a')").await;
    let m = t.model("public", "ed_e").await;
    t.sql(t.c, "begin").await;
    let mut cs = ChangeSet::new();
    cs.edit(&m, 1, &[s("1"), s("a")], 1, NewValue::Text("b".into())).unwrap();
    t.submit(t.c, cs.statements(&m).unwrap()).await.unwrap();
    assert_eq!(t.column(t.other, "select v from public.ed_e").await, ["a"], "not committed yet");
    // A failed submit undoes only itself; the user's earlier work stays.
    let mut cs = ChangeSet::new();
    cs.edit(&m, 1, &[s("1"), s("zzz")], 1, NewValue::Text("c".into())).unwrap();
    assert!(t.submit(t.c, cs.statements(&m).unwrap()).await.is_err());
    t.h.commit(t.c);
    loop {
        if let Event::Console(ConsoleEvent::Txn { state: TxnState::None, .. }) = recv(&mut t.rx).await {
            break;
        }
    }
    assert_eq!(t.column(t.other, "select v from public.ed_e").await, ["b"]);
    t.sql(t.c, "drop table public.ed_e").await;
}

#[tokio::test]
async fn a_read_only_connection_refuses_to_submit() {
    let mut t = start(55432, true).await;
    let st = Statement { kind: Kind::Delete, row: 1, sql: "delete from sales.customers".into(), params: vec![], preview: String::new(), returning: vec![] };
    let err = t.submit(t.c, vec![st]).await.unwrap_err();
    assert!(err.message.contains("read-only"));
}

#[tokio::test]
async fn query_results_are_editable_when_they_come_from_one_table_with_its_key() {
    let mut t = start(55432, false).await;
    t.sql(t.c, "drop table if exists public.ed_f").await;
    t.sql(t.c, "create table public.ed_f (id int primary key, v text)").await;
    for (sql, editable) in [
        ("select id, v from public.ed_f", true),
        ("select v from public.ed_f", false),
        ("select id, v || 'x' as v from public.ed_f", false),
        ("select f.id, c.id from public.ed_f f, sales.customers c", false),
    ] {
        let run = t.h.run(t.c, vec![sql.into()], true);
        let mut cols = None;
        loop {
            match recv(&mut t.rx).await {
                Event::Console(ConsoleEvent::Columns { columns, .. }) => cols = Some(columns),
                Event::Console(ConsoleEvent::RunFinished { run: r, .. }) if r == run => break,
                _ => {}
            }
        }
        let cols = cols.unwrap();
        let rc: Vec<ResultColumn> = cols.iter().map(|c| ResultColumn { name: c.name.clone(), table_oid: c.table_oid, column_id: c.column_id }).collect();
        let verdict = match rc.first().and_then(|c| c.table_oid) {
            Some(oid) => {
                let req = t.h.load_table_model_by_oid(t.c, oid);
                let model = loop {
                    if let Event::Console(ConsoleEvent::TableModel { request, result, .. }) = recv(&mut t.rx).await
                        && request == req
                    {
                        break result.unwrap();
                    }
                };
                let key = KeyChoice::Key { index: "pk".into(), columns: model.key.iter().map(|&k| (model.columns[k].attnum, model.columns[k].name.clone())).collect() };
                result_editability(&rc, &key).is_ok()
            }
            None => false,
        };
        assert_eq!(verdict, editable, "{sql}");
    }
    t.sql(t.c, "drop table public.ed_f").await;
}

#[tokio::test]
async fn table_pages_sort_and_filter_on_the_server() {
    let mut t = start(55432, false).await;
    t.sql(t.c, "drop table if exists public.ed_g").await;
    t.sql(t.c, "create table public.ed_g (n int, id int primary key)").await;
    t.sql(t.c, "insert into public.ed_g select (g * 7) % 1500, g from generate_series(1, 4000) g").await;
    let q = select_sql("public", "ed_g", Some("n >= 500"), &[("n".into(), Order::Desc), ("id".into(), Order::Asc)]).unwrap();
    let run = t.h.run(t.c, vec![q], true);
    let mut result = None;
    let mut ns: Vec<i64> = vec![];
    loop {
        match recv(&mut t.rx).await {
            Event::Console(ConsoleEvent::Columns { result: r, .. }) => result = Some(r),
            Event::Console(ConsoleEvent::Rows { rows, .. }) => ns.extend(rows.iter().map(|r| r[0].display().unwrap().parse::<i64>().unwrap())),
            Event::Console(ConsoleEvent::RunFinished { run: r, .. }) if r == run => break,
            _ => {}
        }
    }
    assert_eq!(ns.len(), 500, "first page");
    t.h.fetch(t.c, result.unwrap(), Fetch::Page);
    loop {
        if let Event::Console(ConsoleEvent::Rows { rows, .. }) = recv(&mut t.rx).await {
            ns.extend(rows.iter().map(|r| r[0].display().unwrap().parse::<i64>().unwrap()));
            break;
        }
    }
    assert_eq!(ns.len(), 1000, "second page");
    assert!(ns.iter().all(|n| *n >= 500), "the filter applies on the server");
    assert!(ns.windows(2).all(|w| w[0] >= w[1]), "descending, also across the page boundary");
    // An invalid filter is stopped by the client; a wrong column name by the server, with its message.
    assert!(select_sql("public", "ed_g", Some("1=1); drop table public.ed_g; --"), &[]).is_err());
    let q = select_sql("public", "ed_g", Some("nope > 1"), &[]).unwrap();
    let run = t.h.run(t.c, vec![q], true);
    loop {
        match recv(&mut t.rx).await {
            Event::Console(ConsoleEvent::StatementFinished { outcome: Outcome::Error(e), .. }) => {
                assert!(e.message.contains("nope"), "{}", e.message);
            }
            Event::Console(ConsoleEvent::RunFinished { run: r, .. }) if r == run => break,
            _ => {}
        }
    }
    t.sql(t.c, "drop table public.ed_g").await;
}

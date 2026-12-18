//! Console sessions against the Docker fixtures (`scripts/fixture-up.sh`).
#![cfg(feature = "docker-tests")]

use olifant_connect::*;
use olifant_engine::console::PAGE_ROWS;
use olifant_engine::value::Value;
use olifant_engine::*;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;

fn profile(port: u16, name: &str) -> Profile {
    let mut p = Profile::new_direct(name, "olifant");
    p.database = "olifant".into();
    p.mode = ConnectionMode::Direct(DirectSettings {
        host: "127.0.0.1".into(),
        port,
        ssl_mode: SslMode::Disable,
        ..Default::default()
    });
    p
}

struct Harness {
    engine: Engine,
    rx: UnboundedReceiver<Event>,
    h: Handle,
    session: SessionId,
    dir: tempfile::TempDir,
}

impl Harness {
    async fn new() -> Self {
        Self::with_profile(profile(55432, "console-test")).await
    }

    async fn with_profile(p: Profile) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (engine, mut rx) = Engine::start_with_history(Some(dir.path().join("history.jsonl"))).unwrap();
        let h = engine.handle();
        h.connect(p, Some("olifant".into()));
        let session = loop {
            match recv(&mut rx).await {
                Event::Connected { session, .. } => break session,
                Event::ConnectFailed { error, .. } => panic!("connect failed: {error}"),
                _ => {}
            }
        };
        Harness { engine, rx, h, session, dir }
    }

    async fn console(&mut self) -> ConsoleId {
        let req = self.h.open_console(self.session, None);
        loop {
            match recv(&mut self.rx).await {
                Event::Console(ConsoleEvent::Opened { request, console, .. }) if request == req => return console,
                Event::Console(ConsoleEvent::OpenFailed { error, .. }) => panic!("{error}"),
                _ => {}
            }
        }
    }

    /// Run statements and collect the console's events up to the end of the run.
    async fn run(&mut self, c: ConsoleId, sqls: &[&str]) -> Vec<ConsoleEvent> {
        self.run_confirmed(c, sqls, false).await
    }

    async fn run_confirmed(&mut self, c: ConsoleId, sqls: &[&str], confirmed: bool) -> Vec<ConsoleEvent> {
        let run = self.h.run(c, sqls.iter().map(|s| s.to_string()).collect(), confirmed);
        self.until(move |e| matches!(e, ConsoleEvent::RunFinished { run: r, .. } | ConsoleEvent::Refused { run: r, .. } | ConsoleEvent::ConfirmRequired { run: r, .. } if *r == run)).await
    }

    async fn until(&mut self, done: impl Fn(&ConsoleEvent) -> bool) -> Vec<ConsoleEvent> {
        let mut out = vec![];
        loop {
            if let Event::Console(e) = recv(&mut self.rx).await {
                let end = done(&e);
                out.push(e);
                if end {
                    return out;
                }
            }
        }
    }

    /// The text of the single value of the single row a statement returns.
    async fn scalar(&mut self, c: ConsoleId, sql: &str) -> Option<String> {
        let ev = self.run(c, &[sql]).await;
        rows_of(&ev).into_iter().flatten().next().and_then(|v| v.display())
    }
}

async fn recv(rx: &mut UnboundedReceiver<Event>) -> Event {
    tokio::time::timeout(Duration::from_secs(60), rx.recv()).await.expect("no event in 60s").expect("channel closed")
}

fn rows_of(ev: &[ConsoleEvent]) -> Vec<Vec<Value>> {
    ev.iter()
        .filter_map(|e| match e {
            ConsoleEvent::Rows { rows, .. } => Some(rows.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

fn outcomes(ev: &[ConsoleEvent]) -> Vec<Outcome> {
    ev.iter()
        .filter_map(|e| match e {
            ConsoleEvent::StatementFinished { outcome, .. } => Some(outcome.clone()),
            _ => None,
        })
        .collect()
}

fn result_ids(ev: &[ConsoleEvent]) -> Vec<ResultId> {
    ev.iter()
        .filter_map(|e| match e {
            ConsoleEvent::Columns { result, .. } => Some(*result),
            _ => None,
        })
        .collect()
}

fn last_txn(ev: &[ConsoleEvent]) -> Option<TxnState> {
    ev.iter().rev().find_map(|e| match e {
        ConsoleEvent::Txn { state, .. } => Some(*state),
        _ => None,
    })
}

#[tokio::test]
async fn two_consoles_keep_their_own_session_state() {
    let mut t = Harness::new().await;
    let (a, b) = (t.console().await, t.console().await);
    t.run(a, &["set search_path to sales"]).await;
    assert_eq!(t.scalar(a, "show search_path").await.as_deref(), Some("sales"));
    assert_ne!(t.scalar(b, "show search_path").await.as_deref(), Some("sales"));
}

#[tokio::test]
async fn tree_still_answers_while_a_console_is_busy() {
    let mut t = Harness::new().await;
    let c = t.console().await;
    t.h.run(c, vec!["select pg_sleep(3)".into()], false);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let started = Instant::now();
    t.h.load_schemas(t.session, "olifant", false, false);
    loop {
        if let Event::Schemas { result, .. } = recv(&mut t.rx).await {
            assert!(result.is_ok());
            break;
        }
    }
    assert!(started.elapsed() < Duration::from_secs(2), "tree waited {:?}", started.elapsed());
}

#[tokio::test]
async fn a_script_with_two_selects_gives_two_results() {
    let mut t = Harness::new().await;
    let c = t.console().await;
    let ev = t.run(c, &["select 1 as a", "select 'x' as b, 2 as c"]).await;
    assert_eq!(result_ids(&ev).len(), 2);
    assert_eq!(rows_of(&ev), vec![vec![Value::Int(1)], vec![Value::Text("x".into()), Value::Int(2)]]);
    assert_eq!(outcomes(&ev), vec![Outcome::Rows { count: 1, complete: true }, Outcome::Rows { count: 1, complete: true }]);
}

#[tokio::test]
async fn commands_report_affected_rows_and_errors_stop_the_script() {
    let mut t = Harness::new().await;
    let c = t.console().await;
    let ev = t.run(c, &["create temp table tt (a int)", "insert into tt select generate_series(1,5)", "select * from nope", "select 3"]).await;
    let o = outcomes(&ev);
    assert!(matches!(&o[0], Outcome::Command { verb, .. } if verb == "CREATE"), "{:?}", o[0]);
    assert_eq!(o[1], Outcome::Command { verb: "INSERT".into(), affected: Some(5) });
    match &o[2] {
        Outcome::Error(e) => {
            assert!(e.message.contains("nope"), "{e:?}");
            assert_eq!(e.code.as_deref(), Some("42P01"));
            assert_eq!(e.position, Some(15), "position of `nope` in the statement");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(o[3], Outcome::Skipped);
}

#[tokio::test]
async fn large_result_pages_in_order_and_ends_its_transaction() {
    let mut t = Harness::new().await;
    let c = t.console().await;
    let ev = t.run(c, &["select g from generate_series(1, 100000) g"]).await;
    let rid = result_ids(&ev)[0];
    assert_eq!(rows_of(&ev).len(), PAGE_ROWS);
    assert_eq!(outcomes(&ev), vec![Outcome::Rows { count: PAGE_ROWS as u64, complete: false }]);
    assert_eq!(last_txn(&ev), Some(TxnState::Open), "the console holds a transaction while the result is open");

    t.h.fetch(c, rid, Fetch::Page);
    let ev = t.until(|e| matches!(e, ConsoleEvent::Rows { .. })).await;
    assert_eq!(rows_of(&ev).len(), PAGE_ROWS);

    t.h.fetch(c, rid, Fetch::All);
    let ev = t.until(|e| matches!(e, ConsoleEvent::Txn { state: TxnState::None, .. })).await;
    let rows = rows_of(&ev);
    assert_eq!(rows.len(), 100000 - 2 * PAGE_ROWS);
    assert_eq!(rows[0], vec![Value::Int(1001)], "pages continue where the last one stopped");
    assert_eq!(rows.last().unwrap(), &vec![Value::Int(100000)]);
    assert!(ev.iter().any(|e| matches!(e, ConsoleEvent::Rows { complete: true, .. })));
}

#[tokio::test]
async fn closing_a_result_ends_the_console_transaction() {
    let mut t = Harness::new().await;
    let c = t.console().await;
    let ev = t.run(c, &["select g from generate_series(1, 5000) g"]).await;
    let rid = result_ids(&ev)[0];
    t.h.close_result(c, rid);
    let ev = t.until(|e| matches!(e, ConsoleEvent::Txn { state: TxnState::None, .. })).await;
    assert!(ev.iter().any(|e| matches!(e, ConsoleEvent::ResultClosed { reason: CloseReason::Closed, .. })));
}

#[tokio::test]
async fn an_idle_result_is_closed_after_the_timeout() {
    let mut t = Harness::new().await;
    t.engine.set_idle_timeout(Duration::from_millis(600));
    let c = t.console().await;
    t.run(c, &["select g from generate_series(1, 5000) g"]).await;
    let ev = t.until(|e| matches!(e, ConsoleEvent::Txn { state: TxnState::None, .. })).await;
    assert!(ev.iter().any(|e| matches!(e, ConsoleEvent::ResultClosed { reason: CloseReason::IdleTimeout, .. })), "{ev:?}");
}

#[tokio::test]
async fn a_write_after_a_select_is_not_caught_in_the_select_s_transaction() {
    let mut t = Harness::new().await;
    let (a, b) = (t.console().await, t.console().await);
    t.run(a, &["drop table if exists public.paging_t"]).await;
    let ev = t.run(a, &["select g from generate_series(1, 3000) g", "create table public.paging_t (x int)", "insert into public.paging_t values (1)"]).await;
    let first = result_ids(&ev)[0];
    assert!(outcomes(&ev).iter().all(|o| !matches!(o, Outcome::Error(_))), "{:?}", outcomes(&ev));
    // The write is committed: another session sees it.
    assert_eq!(t.scalar(b, "select count(*) from public.paging_t").await.as_deref(), Some("1"));
    // And the first result still pages.
    t.h.fetch(c_of(a), first, Fetch::Page);
    let ev = t.until(|e| matches!(e, ConsoleEvent::Rows { .. })).await;
    assert_eq!(rows_of(&ev).len(), PAGE_ROWS);
    t.run(b, &["drop table public.paging_t"]).await;
}

fn c_of(c: ConsoleId) -> ConsoleId {
    c
}

#[tokio::test]
async fn cancel_stops_a_long_statement_and_the_console_keeps_working() {
    let mut t = Harness::new().await;
    let c = t.console().await;
    let run = t.h.run(c, vec!["select pg_sleep(60)".into(), "select 2".into()], false);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let started = Instant::now();
    t.h.cancel(c);
    let ev = t.until(move |e| matches!(e, ConsoleEvent::RunFinished { run: r, .. } if *r == run)).await;
    assert!(started.elapsed() < Duration::from_secs(5), "cancel took {:?}", started.elapsed());
    let o = outcomes(&ev);
    assert!(matches!(&o[0], Outcome::Error(e) if e.cancelled), "{o:?}");
    assert_eq!(o[1], Outcome::Skipped);
    assert!(matches!(ev.last(), Some(ConsoleEvent::RunFinished { cancelled: true, .. })));
    assert_eq!(t.scalar(c, "select 42").await.as_deref(), Some("42"));
}

#[tokio::test]
async fn statement_timeout_cancels_too() {
    let mut t = Harness::new().await;
    let c = t.console().await;
    t.h.set_statement_timeout(c, Some(Duration::from_millis(300)));
    let ev = t.run(c, &["select pg_sleep(30)"]).await;
    assert!(matches!(&outcomes(&ev)[0], Outcome::Error(e) if e.cancelled && e.message.contains("timeout")), "{:?}", outcomes(&ev));
}

#[tokio::test]
async fn manual_mode_rolls_back_and_commits() {
    let mut t = Harness::new().await;
    let (a, b) = (t.console().await, t.console().await);
    t.run(a, &["drop table if exists public.manual_t", "create table public.manual_t (x int)"]).await;
    t.h.set_manual(a, true);
    let ev = t.run(a, &["insert into public.manual_t values (1)"]).await;
    assert_eq!(last_txn(&ev), Some(TxnState::Open));
    assert_eq!(t.scalar(b, "select count(*) from public.manual_t").await.as_deref(), Some("0"), "uncommitted rows are invisible elsewhere");
    t.h.rollback(a);
    t.until(|e| matches!(e, ConsoleEvent::Txn { state: TxnState::None, .. })).await;
    assert_eq!(t.scalar(a, "select count(*) from public.manual_t").await.as_deref(), Some("0"));
    t.h.commit(a);
    t.until(|e| matches!(e, ConsoleEvent::Txn { state: TxnState::None, .. })).await;
    t.run(a, &["insert into public.manual_t values (2)"]).await;
    t.h.commit(a);
    t.until(|e| matches!(e, ConsoleEvent::Txn { state: TxnState::None, .. })).await;
    assert_eq!(t.scalar(b, "select count(*) from public.manual_t").await.as_deref(), Some("1"));
    t.h.set_manual(a, false);
    t.run(b, &["drop table public.manual_t"]).await;
}

#[tokio::test]
async fn an_error_in_manual_mode_marks_the_transaction_failed_until_rollback() {
    let mut t = Harness::new().await;
    let c = t.console().await;
    t.h.set_manual(c, true);
    let ev = t.run(c, &["select 1/0"]).await;
    assert_eq!(last_txn(&ev), Some(TxnState::Failed));
    let ev = t.run(c, &["select 1"]).await;
    assert!(matches!(&outcomes(&ev)[0], Outcome::Error(e) if e.message.contains("aborted")), "{:?}", outcomes(&ev));
    t.h.rollback(c);
    t.until(|e| matches!(e, ConsoleEvent::Txn { state: TxnState::None, .. })).await;
    assert_eq!(t.scalar(c, "select 1").await.as_deref(), Some("1"));
}

#[tokio::test]
async fn switching_to_autocommit_with_an_open_transaction_is_refused() {
    let mut t = Harness::new().await;
    let c = t.console().await;
    t.h.set_manual(c, true);
    t.run(c, &["select 1"]).await;
    t.h.set_manual(c, false);
    let ev = t.until(|e| matches!(e, ConsoleEvent::Failed { .. })).await;
    assert!(matches!(ev.last(), Some(ConsoleEvent::Failed { message, .. }) if message.contains("Commit or roll back")));
}

#[tokio::test]
async fn user_begin_and_commit_are_followed() {
    let mut t = Harness::new().await;
    let c = t.console().await;
    let ev = t.run(c, &["begin"]).await;
    assert_eq!(last_txn(&ev), Some(TxnState::Open));
    let ev = t.run(c, &["commit"]).await;
    assert_eq!(last_txn(&ev), Some(TxnState::None));
}

#[tokio::test]
async fn notices_reach_the_output() {
    let mut t = Harness::new().await;
    let c = t.console().await;
    let ev = t.run(c, &["do $$ begin raise notice 'hello %', 42; end $$"]).await;
    let notice = ev.iter().find_map(|e| match e {
        ConsoleEvent::Notice { severity, message, .. } => Some((severity.clone(), message.clone())),
        _ => None,
    });
    let notice = match notice {
        Some(n) => n,
        None => t.until(|e| matches!(e, ConsoleEvent::Notice { .. })).await.into_iter().find_map(|e| match e {
            ConsoleEvent::Notice { severity, message, .. } => Some((severity, message)),
            _ => None,
        }).unwrap(),
    };
    assert_eq!(notice, ("NOTICE".to_string(), "hello 42".to_string()));
}

#[tokio::test]
async fn read_only_profile_refuses_changes_and_the_server_agrees() {
    let mut p = profile(55432, "ro");
    p.read_only = true;
    let mut t = Harness::with_profile(p).await;
    let c = t.console().await;
    let ev = t.run(c, &["delete from sales.customers"]).await;
    assert!(matches!(ev.last(), Some(ConsoleEvent::Refused { reason, .. }) if reason.contains("read-only")), "{ev:?}");
    assert_eq!(t.scalar(c, "show default_transaction_read_only").await.as_deref(), Some("on"));
    let ev = t.run(c, &["create temp table x (a int)"]).await;
    assert!(matches!(ev.last(), Some(ConsoleEvent::Refused { .. })));
    // A SELECT that writes passes the client check, and the server stops it.
    let ev = t.run(c, &["select nextval('sales.invoice_seq')"]).await;
    assert!(matches!(&outcomes(&ev)[0], Outcome::Error(e) if e.message.contains("read-only")), "{:?}", outcomes(&ev));
    assert_eq!(t.scalar(c, "select 1").await.as_deref(), Some("1"));
}

#[tokio::test]
async fn production_profile_asks_before_changing_things() {
    let mut p = profile(55432, "prod");
    p.production = true;
    let mut t = Harness::with_profile(p).await;
    let c = t.console().await;
    let ev = t.run(c, &["select 1"]).await;
    assert!(matches!(ev.last(), Some(ConsoleEvent::RunFinished { .. })), "reads run without asking");
    let ev = t.run(c, &["create temp table prod_t (a int)", "insert into prod_t values (1)"]).await;
    match ev.last() {
        Some(ConsoleEvent::ConfirmRequired { statements, .. }) => assert_eq!(statements, &vec!["CREATE".to_string(), "INSERT".to_string()]),
        other => panic!("{other:?}"),
    }
    let ev = t.run_confirmed(c, &["create temp table prod_t (a int)"], true).await;
    assert!(matches!(&outcomes(&ev)[0], Outcome::Command { .. }));
}

#[tokio::test]
async fn values_decode_into_their_types() {
    let mut t = Harness::new().await;
    let c = t.console().await;
    let ev = t
        .run(
            c,
            &["select 7::int, 7.50::numeric(5,2), 'x'::text, true, null::int, ''::text, '{1,2}'::int[], '[1,5)'::int4range, \
               '\\x0aff'::bytea, '1 day 2 hours'::interval, '2020-01-02'::date, '2020-01-02 03:04:05'::timestamp, \
               '2020-01-02 03:04:05+00'::timestamptz, 'a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11'::uuid, '{\"a\":1}'::jsonb, \
               point(1,2), 1.5::float8"],
        )
        .await;
    let row = rows_of(&ev).remove(0);
    assert_eq!(row[0], Value::Int(7));
    assert_eq!(row[1], Value::Numeric("7.50".into()));
    assert_eq!(row[2], Value::Text("x".into()));
    assert_eq!(row[3], Value::Bool(true));
    assert_eq!(row[4], Value::Null);
    assert_eq!(row[5], Value::Text(String::new()));
    assert_ne!(row[4], row[5], "NULL and the empty string differ");
    assert_eq!(row[6], Value::Array("{1,2}".into()));
    assert_eq!(row[7], Value::Range("[1,5)".into()));
    assert_eq!(row[8], Value::Bytes(vec![0x0a, 0xff]));
    assert_eq!(row[8].display().unwrap(), "\\x0aff");
    assert!(matches!(&row[9], Value::Interval(s) if s == "1 day 02:00:00"), "{:?}", row[9]);
    assert_eq!(row[10], Value::Date("2020-01-02".into()));
    assert_eq!(row[11], Value::Timestamp("2020-01-02 03:04:05".into()));
    assert!(matches!(&row[12], Value::TimestampTz(s) if s.starts_with("2020-01-02")), "{:?}", row[12]);
    assert_eq!(row[13], Value::Uuid("a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11".into()));
    assert!(matches!(&row[14], Value::Json(s) if s.contains("\"a\"")));
    assert_eq!(row[15], Value::Other("(1,2)".into()), "a type without a decoder shows as the server prints it");
    assert_eq!(row[16], Value::Float(1.5));
}

#[tokio::test]
async fn timestamps_show_in_the_session_time_zone() {
    let mut t = Harness::new().await;
    let c = t.console().await;
    t.run(c, &["set time zone 'Asia/Tokyo'"]).await;
    let v = t.scalar(c, "select '2020-01-02 03:04:05+00'::timestamptz").await.unwrap();
    assert!(v.starts_with("2020-01-02 12:04:05"), "{v}");
}

#[tokio::test]
async fn result_columns_name_their_source_table() {
    let mut t = Harness::new().await;
    let c = t.console().await;
    let ev = t.run(c, &["select id, status::text as s, 1 as k from sales.user_orders"]).await;
    let cols = ev.iter().find_map(|e| match e {
        ConsoleEvent::Columns { columns, .. } => Some(columns.clone()),
        _ => None,
    }).unwrap();
    assert!(cols[0].table_oid.is_some() && cols[0].column_id == Some(1));
    assert!(cols[1].table_oid.is_none(), "an expression has no source column");
    assert!(cols[2].table_oid.is_none());
    assert_eq!(cols[0].table_oid.is_some(), true);
}

#[tokio::test]
async fn structure_changes_tell_the_ui_to_refresh() {
    let mut t = Harness::new().await;
    let c = t.console().await;
    let ev = t.run(c, &["create temp table s_t (a int)"]).await;
    assert!(ev.iter().any(|e| matches!(e, ConsoleEvent::StructureChanged { .. })));
    let ev = t.run(c, &["select 1"]).await;
    assert!(!ev.iter().any(|e| matches!(e, ConsoleEvent::StructureChanged { .. })));
}

#[tokio::test]
async fn history_records_statements_and_is_searchable() {
    let mut t = Harness::new().await;
    let c = t.console().await;
    t.run(c, &["select 'needle_one' as a", "select 'haystack' as b", "select * from missing_table_zz"]).await;
    t.h.search_history("NEEDLE", 10);
    let ev = t.until(|e| matches!(e, ConsoleEvent::History { .. })).await;
    let ConsoleEvent::History { entries, .. } = ev.last().unwrap() else { panic!() };
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].sql, "select 'needle_one' as a");
    assert_eq!(entries[0].rows, Some(1));
    assert!(entries[0].ok && entries[0].profile_name == "console-test");
    t.h.search_history("", 10);
    let ev = t.until(|e| matches!(e, ConsoleEvent::History { .. })).await;
    let ConsoleEvent::History { entries, .. } = ev.last().unwrap() else { panic!() };
    assert_eq!(entries.len(), 3);
    assert!(!entries[0].ok && entries[0].error.as_ref().unwrap().contains("missing_table_zz"), "newest first, with its error");
    // It is on disk: a fresh engine reads the same file.
    let path = t.dir.path().join("history.jsonl");
    assert_eq!(olifant_engine::history::read_all(&path).len(), 3);
}

#[tokio::test]
async fn disconnecting_closes_the_consoles() {
    let mut t = Harness::new().await;
    let c = t.console().await;
    t.h.disconnect(t.session);
    let ev = t.until(|e| matches!(e, ConsoleEvent::Closed { .. })).await;
    assert!(matches!(ev.last(), Some(ConsoleEvent::Closed { console }) if *console == c));
    let ev = t.run(c, &["select 1"]).await;
    assert!(matches!(ev.last(), Some(ConsoleEvent::Refused { .. })));
}

#[tokio::test]
async fn float_edge_values_print_the_way_postgres_reads_them() {
    let mut t = Harness::new().await;
    let c = t.console().await;
    let ev = t.run(c, &["select 'Infinity'::float8, '-Infinity'::float8, 'NaN'::float8, 0.1::float4"]).await;
    let row = rows_of(&ev).remove(0);
    let shown: Vec<String> = row.iter().map(|v| v.display().unwrap()).collect();
    assert_eq!(shown, ["Infinity", "-Infinity", "NaN", "0.1"]);
}

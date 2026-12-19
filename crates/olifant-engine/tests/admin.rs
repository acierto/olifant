//! Rename and Drop run through the session, and for the database in use through a second connection.
#![cfg(feature = "docker-tests")]
use olifant_catalog::admin::*;
use olifant_connect::*;
use olifant_engine::*;
use std::time::Duration;

fn profile(db: &str) -> Profile {
    let mut p = Profile::new_direct("fixture", "olifant");
    p.database = db.into();
    p.mode = ConnectionMode::Direct(DirectSettings { host: "127.0.0.1".into(), port: 55432, ssl_mode: SslMode::Disable, ..Default::default() });
    p
}

async fn next(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Event>) -> Event {
    tokio::time::timeout(Duration::from_secs(20), rx.recv()).await.expect("no event").expect("closed")
}

async fn admin_done(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Event>) -> Result<u64, String> {
    loop {
        if let Event::AdminDone { result, .. } = next(rx).await {
            return result;
        }
    }
}

#[tokio::test]
async fn rename_and_drop_objects_through_the_session() {
    let (engine, mut rx) = Engine::start().unwrap();
    let h = engine.handle();
    h.connect(profile("olifant"), Some("olifant".into()));
    let Event::Connected { session: s, .. } = next(&mut rx).await else { panic!() };

    h.run_admin(s, "olifant", "create schema admin_t; create table admin_t.a (id int);", None);
    admin_done(&mut rx).await.unwrap();

    let t = Target::Relation { kind: RelationKind::Table, schema: "admin_t".into(), name: "a".into() };
    h.run_admin(s, "olifant", &rename_sql(&t, "Clients").unwrap(), None);
    admin_done(&mut rx).await.unwrap();

    // A bad statement reports the server's message.
    h.run_admin(s, "olifant", &rename_sql(&t, "b").unwrap(), None);
    assert!(admin_done(&mut rx).await.unwrap_err().contains("does not exist"));

    // The schema is not empty: a plain drop fails, cascade works.
    let sch = Target::Schema { name: "admin_t".into() };
    h.run_admin(s, "olifant", &drop_sql(&sch, false), None);
    assert!(admin_done(&mut rx).await.is_err());
    h.run_admin(s, "olifant", &drop_sql(&sch, true), None);
    admin_done(&mut rx).await.unwrap();
}

#[tokio::test]
async fn rename_then_drop_the_database_the_window_is_using() {
    let (engine, mut rx) = Engine::start().unwrap();
    let h = engine.handle();
    // A scratch database, created through a session on the main one.
    h.connect(profile("olifant"), Some("olifant".into()));
    let Event::Connected { session: s0, .. } = next(&mut rx).await else { panic!() };
    for stale in ["drop database if exists admin_a with (force);", "drop database if exists admin_b with (force);"] {
        h.run_admin(s0, "olifant", stale, None);
        admin_done(&mut rx).await.unwrap();
    }
    h.run_admin(s0, "olifant", "create database admin_a;", None);
    admin_done(&mut rx).await.unwrap();
    h.disconnect(s0);

    // The window is on admin_a: disconnect, then rename through "postgres" or "olifant".
    h.connect(profile("admin_a"), Some("olifant".into()));
    let s1 = loop {
        match next(&mut rx).await {
            Event::Connected { session, .. } => break session,
            Event::Disconnected { .. } => {}
            other => panic!("{other:?}"),
        }
    };
    h.disconnect(s1);
    let rename = rename_sql(&Target::Database { name: "admin_a".into() }, "admin_b").unwrap();
    h.run_admin_oneoff(profile("admin_a"), Some("olifant".into()), "olifant", &rename);
    admin_done(&mut rx).await.unwrap();

    let drop = drop_sql(&Target::Database { name: "admin_b".into() }, true);
    h.run_admin_oneoff(profile("admin_b"), Some("olifant".into()), "olifant", &drop);
    admin_done(&mut rx).await.unwrap();
}

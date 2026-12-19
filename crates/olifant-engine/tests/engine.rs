//! Engine behaviour: commands return at once, events come back on a channel.
use olifant_connect::*;
use olifant_engine::*;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;

fn profile(host: &str, port: u16, user: &str) -> Profile {
    let mut p = Profile::new_direct("fixture", user);
    p.database = "olifant".into();
    p.mode = ConnectionMode::Direct(DirectSettings {
        host: host.into(),
        port,
        ssl_mode: SslMode::Disable,
        ..Default::default()
    });
    p
}

async fn next_event(rx: &mut UnboundedReceiver<Event>) -> Event {
    tokio::time::timeout(Duration::from_secs(15), rx.recv()).await.expect("no event in 15s").expect("channel closed")
}

#[tokio::test]
async fn connect_to_an_unreachable_host_returns_at_once_and_cancels_cleanly() {
    let (engine, mut rx) = Engine::start().unwrap();
    let h = engine.handle();
    let t = Instant::now();
    let req = h.connect(profile("10.255.255.1", 5432, "x"), Some("x".into()));
    assert!(t.elapsed() < Duration::from_millis(50), "connect() blocked for {:?}", t.elapsed());

    tokio::time::sleep(Duration::from_millis(150)).await;
    let t = Instant::now();
    h.cancel_connect(req);
    match next_event(&mut rx).await {
        Event::ConnectFailed { request, error: ConnectError::Cancelled } => assert_eq!(request, req),
        other => panic!("{other:?}"),
    }
    assert!(t.elapsed() < Duration::from_secs(1), "cancel took {:?}", t.elapsed());
}

#[tokio::test]
async fn missing_password_is_reported_as_an_event() {
    let (engine, mut rx) = Engine::start().unwrap();
    let req = engine.handle().connect(profile("127.0.0.1", 55432, "olifant"), None);
    match next_event(&mut rx).await {
        Event::ConnectFailed { request, error: ConnectError::PasswordRequired } => assert_eq!(request, req),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn cancel_after_the_attempt_finished_is_harmless() {
    let (engine, mut rx) = Engine::start().unwrap();
    let h = engine.handle();
    let req = h.connect(profile("127.0.0.1", 1, "x"), Some("x".into()));
    assert!(matches!(next_event(&mut rx).await, Event::ConnectFailed { .. }));
    h.cancel_connect(req); // must not panic or emit anything
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(rx.try_recv().is_err());
}

#[cfg(feature = "docker-tests")]
mod docker {
    use super::*;

    async fn connected(h: &Handle, rx: &mut UnboundedReceiver<Event>, user: &str) -> SessionId {
        h.connect(profile("127.0.0.1", 55432, user), Some(user.into()));
        match next_event(rx).await {
            Event::Connected { session, server_version, database, .. } => {
                assert!(!server_version.is_empty());
                assert_eq!(database, "olifant");
                session
            }
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn connect_then_browse_the_tree() {
        let (engine, mut rx) = Engine::start().unwrap();
        let h = engine.handle();
        let s = connected(&h, &mut rx, "olifant").await;

        h.load_schemas(s, "olifant", false, false);
        let Event::Schemas { result: Ok(schemas), database, .. } = next_event(&mut rx).await else { panic!() };
        assert_eq!(database, "olifant");
        assert!(schemas.iter().any(|s| s.name == "sales"));

        h.load_schema(s, "olifant", "sales", false);
        let Event::SchemaObjects { result: Ok(objs), .. } = next_event(&mut rx).await else { panic!() };
        let oid = objs.iter().find(|o| o.name == "user_orders").unwrap().oid;

        h.load_table(s, "olifant", oid, false);
        let Event::TableDetails { result: Ok(d), .. } = next_event(&mut rx).await else { panic!() };
        assert_eq!(d.columns.len(), 5);

        h.load_databases(s, false);
        let Event::Databases { result: Ok(dbs), .. } = next_event(&mut rx).await else { panic!() };
        assert!(dbs.iter().any(|d| d.name == "second"));

        h.load_server_objects(s, false);
        let Event::ServerObjects { result: Ok(so), .. } = next_event(&mut rx).await else { panic!() };
        assert!(so.roles.iter().any(|r| r.name == "olifant" && r.superuser));

        h.load_db_extras(s, "olifant", false);
        let Event::DbExtras { result: Ok(x), .. } = next_event(&mut rx).await else { panic!() };
        assert!(x.extensions.iter().any(|e| e.name == "plpgsql" && !e.schema.is_empty()));
        assert!(x.connections >= 1);

        h.load_activity(s);
        let Event::Activity { result: Ok(a), .. } = next_event(&mut rx).await else { panic!() };
        assert!(a.max_connections > 0 && a.started_at > 0 && a.signed_in_as == "olifant");
        assert!(!a.sessions.is_empty());

        h.quick_open(s, "usrord", 5);
        let Event::QuickOpen { hits, .. } = next_event(&mut rx).await else { panic!() };
        assert_eq!(hits[0].object.name, "user_orders");
    }

    #[tokio::test]
    async fn a_second_database_opens_a_second_connection() {
        let (engine, mut rx) = Engine::start().unwrap();
        let h = engine.handle();
        let s = connected(&h, &mut rx, "olifant").await;
        h.load_schemas(s, "second", false, false);
        let Event::Schemas { database, result: Ok(schemas), .. } = next_event(&mut rx).await else { panic!() };
        assert_eq!(database, "second");
        assert!(schemas.iter().any(|s| s.name == "other"));
        // Both databases keep working.
        h.load_schemas(s, "olifant", false, false);
        let Event::Schemas { result: Ok(first), .. } = next_event(&mut rx).await else { panic!() };
        assert!(first.iter().any(|s| s.name == "sales"));
    }

    #[tokio::test]
    async fn a_database_that_fails_to_open_reports_on_its_own_node_only() {
        let (engine, mut rx) = Engine::start().unwrap();
        let h = engine.handle();
        let s = connected(&h, &mut rx, "limited").await;
        h.load_schemas(s, "second", false, false);
        let Event::Schemas { database, result: Err(msg), .. } = next_event(&mut rx).await else { panic!() };
        assert_eq!(database, "second");
        assert!(msg.contains("permission denied"), "{msg}");
        h.load_schemas(s, "olifant", false, false);
        let Event::Schemas { result: Ok(ok), .. } = next_event(&mut rx).await else { panic!() };
        assert!(ok.iter().any(|s| s.name == "sales"));
    }

    #[tokio::test]
    async fn disconnect_ends_the_session() {
        let (engine, mut rx) = Engine::start().unwrap();
        let h = engine.handle();
        let s = connected(&h, &mut rx, "olifant").await;
        h.disconnect(s);
        assert!(matches!(next_event(&mut rx).await, Event::Disconnected { session } if session == s));
        h.load_schemas(s, "olifant", false, false);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(rx.try_recv().is_err(), "a dead session produces no events");
    }

    #[tokio::test]
    async fn the_core_does_its_work_on_its_own_threads() {
        let (engine, mut rx) = Engine::start().unwrap();
        let h = engine.handle();
        // A slow connect must not stall the calling runtime: a ticker on it keeps running.
        let ticks = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let t = ticks.clone();
        let ticker = tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(5)).await;
                t.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        });
        let s = connected(&h, &mut rx, "olifant").await;
        h.load_schema(s, "olifant", "sales", false);
        let _ = next_event(&mut rx).await;
        ticker.abort();
        assert!(ticks.load(std::sync::atomic::Ordering::Relaxed) > 0);
    }
}

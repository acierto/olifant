//! A Cloud SQL profile on a machine with no Google credentials fails with a
//! clear message. Runs in its own process because it changes the environment.
use olifant_connect::*;
use olifant_engine::*;
use std::time::{Duration, Instant};

#[tokio::test]
async fn missing_credentials_give_the_gcloud_hint() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: this test binary has a single test, so nothing else reads the environment concurrently.
    unsafe {
        std::env::set_var("HOME", home.path());
        std::env::set_var("APPDATA", home.path());
        std::env::set_var("XDG_CONFIG_HOME", home.path());
        std::env::remove_var("GOOGLE_APPLICATION_CREDENTIALS");
        std::env::remove_var("CLOUDSDK_CONFIG");
    }
    let mut p = Profile::new_cloud_sql(
        "c",
        CloudSqlSettings {
            project: "p".into(),
            region: "r".into(),
            instance: "i".into(),
            login: CloudSqlLogin::Iam,
            credentials: GoogleCredentials::ApplicationDefault,
            ip_type: IpType::Public,
        },
    );
    p.user = "me@example.com".into();

    let (engine, mut rx) = Engine::start().unwrap();
    let t = Instant::now();
    engine.handle().connect(p, None);
    let ev = tokio::time::timeout(Duration::from_secs(60), rx.recv()).await.expect("no event").unwrap();
    assert!(t.elapsed() < Duration::from_secs(15), "took {:?}", t.elapsed());
    match ev {
        Event::ConnectFailed { error, .. } => {
            let msg = error.to_string();
            assert!(matches!(error, ConnectError::MissingGoogleCredentials), "{msg}");
            assert!(msg.contains("gcloud auth application-default login"));
        }
        other => panic!("{other:?}"),
    }
}

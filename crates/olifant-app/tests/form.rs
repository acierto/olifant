use olifant_app::form::*;
use olifant_connect::*;

fn direct() -> FormData {
    FormData { name: "Local".into(), user: "olifant".into(), ..Default::default() }
}

#[test]
fn a_valid_direct_form_becomes_a_profile() {
    let p = direct().to_profile().unwrap();
    assert_eq!(p.name, "Local");
    let ConnectionMode::Direct(d) = &p.mode else { panic!() };
    assert_eq!((d.host.as_str(), d.port), ("localhost", 5432));
}

#[test]
fn problems_are_listed_together() {
    let f = FormData { host: "".into(), port: "99999".into(), ..Default::default() };
    let errs = f.to_profile().unwrap_err();
    assert!(errs.iter().any(|e| e.contains("name")));
    assert!(errs.iter().any(|e| e.contains("User")));
    assert!(errs.iter().any(|e| e.contains("Host")));
    assert!(errs.iter().any(|e| e.contains("Port")));
}

#[test]
fn cert_without_key_is_refused() {
    let f = FormData { client_cert_path: "c.pem".into(), ..direct() };
    assert!(f.to_profile().unwrap_err().iter().any(|e| e.contains("together")));
}

#[test]
fn cloud_sql_iam_form_needs_no_password_and_ignores_remember() {
    let f = FormData {
        mode: Mode::CloudSql,
        name: "prod-eu".into(),
        user: "dev@example.com".into(),
        project: "shop".into(),
        region: "europe-west4".into(),
        instance: "shop-primary".into(),
        remember_password: true,
        production: true,
        ..Default::default()
    };
    let p = f.to_profile().unwrap();
    assert!(!p.remember_password, "IAM has no password to remember");
    assert!(p.production);
    assert!(!p.needs_password());
}

#[test]
fn cloud_sql_requires_project_and_instance() {
    let f = FormData { mode: Mode::CloudSql, name: "x".into(), user: "u".into(), ..Default::default() };
    let errs = f.to_profile().unwrap_err();
    assert!(errs.iter().any(|e| e.contains("project")) && errs.iter().any(|e| e.contains("Instance")));
}

#[test]
fn profile_round_trips_through_the_form() {
    let f = FormData {
        mode: Mode::CloudSql,
        name: "c".into(),
        user: "sa@p.iam.gserviceaccount.com".into(),
        project: "p".into(),
        region: "r".into(),
        instance: "i".into(),
        key_file: "/k.json".into(),
        ..Default::default()
    };
    let p = f.to_profile().unwrap();
    let back = FormData::from_profile(&p);
    assert_eq!(back.to_profile().unwrap(), p);
    assert!(matches!(&p.mode, ConnectionMode::CloudSql(c) if matches!(c.credentials, GoogleCredentials::ServiceAccountKey { .. })));
}

#[test]
fn editing_keeps_the_profile_id() {
    let p = direct().to_profile().unwrap();
    let mut f = FormData::from_profile(&p);
    f.name = "Renamed".into();
    assert_eq!(f.to_profile().unwrap().id, p.id);
}

#[test]
fn pasted_url_fills_the_parts() {
    use olifant_app::form::{parse_pg_url, without_password};
    let u = parse_pg_url("postgres://ann:s3cret@db.example.com:6543/shop?sslmode=require").unwrap();
    assert_eq!(u.user.as_deref(), Some("ann"));
    assert_eq!(u.password.as_deref(), Some("s3cret"));
    assert_eq!(u.host, "db.example.com");
    assert_eq!(u.port.as_deref(), Some("6543"));
    assert_eq!(u.database.as_deref(), Some("shop"));
    assert_eq!(u.ssl_mode, Some(olifant_connect::SslMode::Require));
    assert_eq!(without_password("postgres://ann:s3cret@db.example.com:6543/shop"), "postgres://ann@db.example.com:6543/shop");
    let bare = parse_pg_url("postgresql://localhost").unwrap();
    assert_eq!((bare.host.as_str(), bare.port, bare.user), ("localhost", None, None));
    assert!(parse_pg_url("mysql://x").is_none());
    assert!(parse_pg_url("postgres://").is_none());
    assert!(parse_pg_url("postgres://a b@c").is_none());
}

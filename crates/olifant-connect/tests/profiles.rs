use olifant_connect::*;
use std::sync::Arc;

fn store(dir: &tempfile::TempDir, secrets: Arc<dyn SecretStore>) -> ProfileStore {
    ProfileStore::open(dir.path().join("profiles.toml"), secrets).unwrap()
}

#[test]
fn create_persists_across_restart() {
    let dir = tempfile::tempdir().unwrap();
    let secrets: Arc<dyn SecretStore> = Arc::new(MemoryStore::default());
    let mut s = store(&dir, secrets.clone());
    let p = Profile::new_direct("Local", "olifant");
    let id = p.id.clone();
    s.create(p, None).unwrap();

    let s2 = store(&dir, secrets);
    assert_eq!(s2.list().len(), 1);
    assert_eq!(s2.get(&id).unwrap().name, "Local");
}

#[test]
fn duplicate_name_is_rejected_case_insensitively() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store(&dir, Arc::new(MemoryStore::default()));
    s.create(Profile::new_direct("Prod", "a"), None).unwrap();
    let err = s.create(Profile::new_direct("prod", "b"), None).unwrap_err();
    assert!(matches!(err, StoreError::DuplicateName(_)));
    assert_eq!(s.list().len(), 1);
}

#[test]
fn empty_name_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store(&dir, Arc::new(MemoryStore::default()));
    assert!(matches!(
        s.create(Profile::new_direct("  ", "a"), None),
        Err(StoreError::EmptyName)
    ));
}

#[test]
fn edit_keeps_id_and_allows_same_name() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store(&dir, Arc::new(MemoryStore::default()));
    let mut p = Profile::new_direct("A", "u");
    s.create(p.clone(), None).unwrap();
    p.user = "other".into();
    s.update(p.clone(), None).unwrap();
    assert_eq!(s.get(&p.id).unwrap().user, "other");
    assert_eq!(s.list().len(), 1);
}

#[test]
fn duplicate_makes_unique_names_and_copies_password() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store(&dir, Arc::new(MemoryStore::default()));
    let mut p = Profile::new_direct("DB", "u");
    p.remember_password = true;
    let id = p.id.clone();
    s.create(p, Some("pw")).unwrap();
    let c1 = s.duplicate(&id).unwrap();
    let c2 = s.duplicate(&id).unwrap();
    assert_eq!(c1.name, "DB copy");
    assert_eq!(c2.name, "DB copy 2");
    assert_ne!(c1.id, id);
    assert_eq!(s.password(&c1.id).unwrap().as_deref(), Some("pw"));
}

#[test]
fn delete_removes_profile_and_password() {
    let dir = tempfile::tempdir().unwrap();
    let secrets: Arc<dyn SecretStore> = Arc::new(MemoryStore::default());
    let mut s = store(&dir, secrets.clone());
    let mut p = Profile::new_direct("DB", "u");
    p.remember_password = true;
    let id = p.id.clone();
    s.create(p, Some("pw")).unwrap();
    s.delete(&id).unwrap();
    assert!(s.list().is_empty());
    assert_eq!(secrets.get(&id).unwrap(), None);
    assert!(matches!(s.delete(&id), Err(StoreError::NotFound(_))));
    assert!(store(&dir, secrets).list().is_empty());
}

#[test]
fn profile_file_never_contains_the_password() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store(&dir, Arc::new(MemoryStore::default()));
    let mut p = Profile::new_direct("DB", "u");
    p.remember_password = true;
    s.create(p, Some("hunter2-secret")).unwrap();
    let text = std::fs::read_to_string(s.path()).unwrap();
    assert!(!text.contains("hunter2-secret"), "{text}");
    assert!(text.contains("remember_password = true"));
}

#[test]
fn password_without_remember_is_not_stored() {
    let dir = tempfile::tempdir().unwrap();
    let secrets: Arc<dyn SecretStore> = Arc::new(MemoryStore::default());
    let mut s = store(&dir, secrets.clone());
    let p = Profile::new_direct("DB", "u");
    let id = p.id.clone();
    s.create(p, Some("pw")).unwrap();
    assert_eq!(secrets.get(&id).unwrap(), None);
}

#[test]
fn remembered_password_is_read_back() {
    let secrets = MemoryStore::default();
    secrets.set("id1", "pw").unwrap();
    assert_eq!(resolve_password(&secrets, "id1", true, None).unwrap().as_deref(), Some("pw"));
    // A typed password wins.
    assert_eq!(
        resolve_password(&secrets, "id1", true, Some("typed".into())).unwrap().as_deref(),
        Some("typed")
    );
    // Not remembered: ask the user.
    assert_eq!(resolve_password(&secrets, "id1", false, None).unwrap(), None);
}

#[test]
fn no_keychain_means_ask_and_store_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let secrets: Arc<dyn SecretStore> = Arc::new(UnavailableStore);
    // Connect time: the lookup yields None so the UI prompts.
    assert_eq!(resolve_password(&*secrets, "x", true, None).unwrap(), None);
    // Save time: the profile saves, stops asking to remember, nothing is stored.
    let mut s = store(&dir, secrets);
    let mut p = Profile::new_direct("DB", "u");
    p.remember_password = true;
    let id = p.id.clone();
    s.create(p, Some("pw")).unwrap();
    assert!(!s.get(&id).unwrap().remember_password);
    let text = std::fs::read_to_string(s.path()).unwrap();
    assert!(!text.contains("pw\n") && text.contains("remember_password = false"));
    // Editing and deleting still work.
    let mut p2 = s.get(&id).unwrap().clone();
    p2.user = "v".into();
    s.update(p2, None).unwrap();
    s.delete(&id).unwrap();
}

#[test]
fn read_only_and_production_flags_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let secrets: Arc<dyn SecretStore> = Arc::new(MemoryStore::default());
    let mut s = store(&dir, secrets.clone());
    let mut p = Profile::new_direct("Prod", "u");
    p.read_only = true;
    p.production = true;
    let id = p.id.clone();
    s.create(p, None).unwrap();
    let got = store(&dir, secrets).get(&id).unwrap().clone();
    assert!(got.read_only && got.production);
}

#[test]
fn cloud_sql_profile_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let secrets: Arc<dyn SecretStore> = Arc::new(MemoryStore::default());
    let mut s = store(&dir, secrets.clone());
    let mut p = Profile::new_cloud_sql(
        "Cloud",
        CloudSqlSettings {
            project: "proj".into(),
            region: "europe-west1".into(),
            instance: "db1".into(),
            login: CloudSqlLogin::Iam,
            credentials: GoogleCredentials::ServiceAccountKey { path: "/k/key.json".into() },
            ip_type: IpType::Public,
        },
    );
    p.user = "me@example.com".into();
    let id = p.id.clone();
    s.create(p.clone(), None).unwrap();
    assert_eq!(store(&dir, secrets).get(&id).unwrap(), &p);
}

#[test]
fn newer_schema_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("profiles.toml");
    std::fs::write(&path, "schema = 99\n").unwrap();
    let r = ProfileStore::open(&path, Arc::new(MemoryStore::default()));
    assert!(matches!(r, Err(StoreError::NewerSchema(99))));
}

#[test]
fn corrupt_file_is_an_error_not_a_wipe() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("profiles.toml");
    std::fs::write(&path, "this is not toml [[[").unwrap();
    assert!(matches!(
        ProfileStore::open(&path, Arc::new(MemoryStore::default())),
        Err(StoreError::Parse(_))
    ));
    assert!(std::fs::read_to_string(&path).unwrap().starts_with("this is"));
}

#[test]
fn iam_user_names() {
    assert_eq!(iam_db_user("me@example.com"), "me@example.com");
    assert_eq!(
        iam_db_user("sa-name@project-id.iam.gserviceaccount.com"),
        "sa-name@project-id.iam"
    );
}

#[test]
fn cloud_sql_iam_profile_uses_iam_user_and_needs_no_password() {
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
    p.user = "sa@proj.iam.gserviceaccount.com".into();
    assert_eq!(p.db_user(), "sa@proj.iam");
    assert!(!p.needs_password());
    if let ConnectionMode::CloudSql(c) = &mut p.mode {
        c.login = CloudSqlLogin::Password;
    }
    assert_eq!(p.db_user(), "sa@proj.iam.gserviceaccount.com");
    assert!(p.needs_password());
}

#[test]
fn validation_catches_incomplete_profiles() {
    let mut p = Profile::new_direct("n", "u");
    assert!(p.validate().is_ok());
    p.user = "".into();
    assert!(p.validate().is_err());
    let mut p = Profile::new_direct("n", "u");
    if let ConnectionMode::Direct(d) = &mut p.mode {
        d.client_cert_path = Some("c.pem".into());
    }
    assert!(p.validate().is_err(), "cert without key");
}

/// Talks to the real OS keychain. Ignored by default because a headless Linux
/// box has no Secret Service; run with `cargo test -p olifant-connect -- --ignored`.
#[test]
#[ignore]
fn real_keychain_round_trip() {
    let store = KeychainStore;
    let id = format!("olifant-test-{}", Profile::new_direct("x", "x").id);
    assert_eq!(store.get(&id).unwrap(), None);
    store.set(&id, "s3cret").unwrap();
    assert_eq!(store.get(&id).unwrap().as_deref(), Some("s3cret"));
    store.set(&id, "changed").unwrap();
    assert_eq!(store.get(&id).unwrap().as_deref(), Some("changed"));
    store.delete(&id).unwrap();
    assert_eq!(store.get(&id).unwrap(), None);
    store.delete(&id).unwrap(); // deleting twice is fine
}

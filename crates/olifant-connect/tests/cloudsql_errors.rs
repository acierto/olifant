//! Admin API failures map to distinct, actionable errors (no network needed).
use olifant_connect::ConnectError;
use olifant_connect::cloudsql::classify_api_failure;

#[test]
fn disabled_api_is_named() {
    let e = classify_api_failure(
        "my-proj",
        "db",
        Some(403),
        "Cloud SQL Admin API has not been used in project 123 before or it is disabled (SERVICE_DISABLED)",
    );
    assert!(matches!(e, ConnectError::AdminApiDisabled(p) if p == "my-proj"));
}

#[test]
fn missing_role_is_named() {
    let e = classify_api_failure("my-proj", "db", Some(403), "caller does not have permission");
    assert!(matches!(e, ConnectError::MissingRole(ref p) if p == "my-proj"));
    assert!(e.to_string().contains("Cloud SQL Client"));
}

#[test]
fn unknown_instance_is_named() {
    let e = classify_api_failure("p", "db", Some(404), "instance does not exist");
    assert!(matches!(e, ConnectError::InstanceNotFound(n) if n == "p:db"));
}

#[test]
fn rejected_token_means_missing_credentials() {
    let e = classify_api_failure("p", "db", Some(401), "invalid authentication credentials");
    assert!(matches!(e, ConnectError::MissingGoogleCredentials));
    assert!(e.to_string().contains("gcloud auth application-default login"));
}

#[test]
fn the_three_messages_differ() {
    let a = classify_api_failure("p", "d", Some(403), "SERVICE_DISABLED").to_string();
    let b = classify_api_failure("p", "d", Some(403), "denied").to_string();
    let c = classify_api_failure("p", "d", Some(401), "x").to_string();
    assert!(a != b && b != c && a != c);
}

#[test]
fn other_failures_keep_their_text() {
    let e = classify_api_failure("p", "d", Some(500), "backend exploded");
    assert!(e.to_string().contains("backend exploded"));
}

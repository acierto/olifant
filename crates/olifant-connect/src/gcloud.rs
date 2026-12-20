//! Reads from the user's `gcloud` sign-in, for the Cloud SQL form: the signed-in account and the
//! Postgres instances of a project. Blocking; run it off the UI thread.

use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceInfo {
    pub name: String,
    pub region: String,
    /// Like `PostgreSQL 16`.
    pub version: String,
}

/// A project id is lowercase letters, digits and hyphens (older ones also have `:` and `.`).
fn safe(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | ':' | '.' | '_'))
}

fn gcloud(args: &str) -> Result<String, String> {
    // A login shell finds gcloud even when the app was started from the Dock with a short PATH.
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
    let out = Command::new(shell)
        .args(["-lc", &format!("gcloud {args}")])
        .output()
        .map_err(|e| format!("could not run gcloud: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let first = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("gcloud failed");
        Err(first.trim().to_string())
    }
}

/// The account `gcloud` is signed in with.
pub fn account() -> Option<String> {
    gcloud("config get-value account 2>/dev/null").ok().filter(|a| !a.is_empty() && a != "(unset)")
}

/// Postgres instances of `project`.
pub fn list_instances(project: &str) -> Result<Vec<InstanceInfo>, String> {
    if !safe(project) {
        return Err("That does not look like a project id".into());
    }
    let text = gcloud(&format!("sql instances list --project {project} --format=json"))?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(v.as_array()
        .map(|a| {
            a.iter()
                .filter(|i| i["databaseVersion"].as_str().is_some_and(|d| d.starts_with("POSTGRES")))
                .filter_map(|i| {
                    let v = i["databaseVersion"].as_str()?;
                    let num = v.trim_start_matches("POSTGRES_");
                    Some(InstanceInfo { name: i["name"].as_str()?.to_string(), region: i["region"].as_str()?.to_string(), version: format!("PostgreSQL {num}") })
                })
                .collect()
        })
        .unwrap_or_default())
}

/// Ids of the projects the signed-in account can see.
pub fn list_projects() -> Result<Vec<String>, String> {
    let text = gcloud("projects list --format=json")?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let mut ids: Vec<String> = v.as_array().map(|a| a.iter().filter_map(|p| p["projectId"].as_str().map(str::to_string)).collect()).unwrap_or_default();
    ids.sort();
    Ok(ids)
}

//! Small user settings kept next to the profile file (`settings.json`). Only the theme today.
//! Spec: "Light is the default theme, dark is a full second theme, and the user's choice is remembered."

use std::path::PathBuf;

fn path() -> Option<PathBuf> {
    olifant_connect::default_profiles_path().and_then(|p| p.parent().map(|d| d.join("settings.json")))
}

/// True when the user last chose the dark theme.
pub fn load_dark() -> bool {
    let Some(text) = path().and_then(|p| std::fs::read_to_string(p).ok()) else { return false };
    serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| v.get("theme").and_then(|t| t.as_str().map(|s| s == "dark")))
        .unwrap_or(false)
}

pub fn save_dark(dark: bool) {
    let Some(p) = path() else { return };
    let body = serde_json::json!({ "theme": if dark { "dark" } else { "light" } });
    let _ = std::fs::write(p, body.to_string());
}

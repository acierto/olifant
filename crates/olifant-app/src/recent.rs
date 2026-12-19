//! What the start page remembers: the server version of each connection, when it was last used, and
//! the latest consoles, tables and plans ("Jump back in"). Stored as `recent.json` next to the profiles.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Item {
    pub profile_id: String,
    pub profile_name: String,
    /// "console", "table" or "plan".
    pub kind: String,
    /// The name shown: a qualified table, or the statement's first line.
    pub name: String,
    pub database: String,
    pub sql: Option<String>,
    /// For a table: its oid and kind label, so it reopens without browsing.
    #[serde(default)]
    pub oid: Option<u32>,
    #[serde(default)]
    pub obj_kind: Option<String>,
    pub at: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Recent {
    pub versions: HashMap<String, String>,
    pub used: HashMap<String, u64>,
    pub items: Vec<Item>,
}

fn path() -> Option<PathBuf> {
    olifant_connect::default_profiles_path().and_then(|p| p.parent().map(|d| d.join("recent.json")))
}

impl Recent {
    pub fn load() -> Recent {
        path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self) {
        if let Some(p) = path() {
            let _ = std::fs::write(p, serde_json::to_string(self).unwrap_or_default());
        }
    }

    /// Remember an opened item: newest first, one per profile, kind and name, at most ten.
    pub fn push(&mut self, item: Item) {
        self.items.retain(|i| !(i.profile_id == item.profile_id && i.kind == item.kind && i.name == item.name));
        self.items.insert(0, item);
        self.items.truncate(10);
    }
}

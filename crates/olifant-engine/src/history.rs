//! Statement history: one JSON line per executed statement, kept in the OS
//! config directory. Searched by plain text, newest first.

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Keep at most this many entries; older ones are dropped when the file is trimmed.
pub const MAX_ENTRIES: usize = 5000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Seconds since the Unix epoch.
    pub at: u64,
    pub profile_id: String,
    pub profile_name: String,
    pub database: String,
    pub sql: String,
    pub duration_ms: u64,
    /// Rows returned or affected, when known.
    pub rows: Option<u64>,
    pub ok: bool,
    pub error: Option<String>,
}

pub fn default_path() -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", "olifant").map(|d| d.config_dir().join("history.jsonl"))
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn append(path: &Path, entry: &Entry) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    let mut line = serde_json::to_string(entry).map_err(std::io::Error::other)?;
    line.push('\n');
    f.write_all(line.as_bytes())
}

/// All entries, oldest first. Unreadable lines are skipped.
pub fn read_all(path: &Path) -> Vec<Entry> {
    let Ok(text) = std::fs::read_to_string(path) else { return vec![] };
    text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// Entries whose statement contains `query` (case-insensitive), newest first.
/// An empty query matches everything.
pub fn search(path: &Path, query: &str, limit: usize) -> Vec<Entry> {
    let q = query.to_lowercase();
    let mut all = read_all(path);
    all.reverse();
    all.into_iter().filter(|e| q.is_empty() || e.sql.to_lowercase().contains(&q)).take(limit).collect()
}

/// Drop the oldest entries beyond [`MAX_ENTRIES`].
pub fn trim(path: &Path) -> std::io::Result<()> {
    let all = read_all(path);
    if all.len() <= MAX_ENTRIES {
        return Ok(());
    }
    let keep = &all[all.len() - MAX_ENTRIES..];
    let tmp = path.with_extension("jsonl.tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        for e in keep {
            let mut line = serde_json::to_string(e).map_err(std::io::Error::other)?;
            line.push('\n');
            f.write_all(line.as_bytes())?;
        }
    }
    std::fs::rename(tmp, path)
}

//! Pure text helpers for the Structure view and the review panel: index and key columns, check rules
//! and the formatted statements. No UI toolkit here, so they are tested from `tests/structure.rs`.

use olifant_catalog::{Constraint, Index, KeyKind, TableDetails};

/// The column names inside the last parenthesis of a key or index definition.
pub fn columns_in(def: &str) -> Vec<String> {
    let (Some(a), Some(b)) = (def.find('('), def.rfind(')')) else { return vec![] };
    if b <= a {
        return vec![];
    }
    def[a + 1..b].split(',').map(|c| c.trim().trim_matches('"').to_string()).filter(|c| !c.is_empty()).collect()
}

/// Columns and kind of an index as shown in the Structure view, for example `("a, b", "unique btree")`.
/// The raw `CREATE INDEX` text is never shown (spec).
pub fn index_parts(i: &Index) -> (String, String) {
    let after = i.definition.split(" USING ").nth(1).unwrap_or("");
    let using = after.split([' ', '(']).next().filter(|s| !s.is_empty()).unwrap_or("btree");
    let cols = columns_in(after);
    let kind = if i.primary {
        format!("primary {using}")
    } else if i.unique {
        format!("unique {using}")
    } else {
        using.to_string()
    };
    (cols.join(", "), kind)
}

/// The rule of a check constraint without the `CHECK (...)` wrapper.
pub fn check_rule(c: &Constraint) -> String {
    let d = c.definition.trim();
    let inner = d.strip_prefix("CHECK").map(str::trim).unwrap_or(d);
    if inner.starts_with('(') && inner.ends_with(')') && inner.len() >= 2 {
        inner[1..inner.len() - 1].to_string()
    } else {
        inner.to_string()
    }
}

/// "PK" or "unique" for a column, from the table's keys.
pub fn key_mark(d: &TableDetails, column: &str) -> Option<&'static str> {
    let mut mark = None;
    for k in &d.keys {
        let cols = columns_in(&k.definition);
        match k.kind {
            KeyKind::Primary if cols.iter().any(|c| c == column) => return Some("PK"),
            KeyKind::Unique if cols.len() == 1 && cols[0] == column => mark = Some("unique"),
            _ => {}
        }
    }
    mark
}

// ---- the statements of the review panel --------------------------------------------------

/// Index of the first top-level (outside quotes) occurrence of `pat` at or after `from`.
fn find_top(s: &str, pat: &str, from: usize) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut quoted = false;
    while i < b.len() {
        if b[i] == b'\'' {
            quoted = !quoted;
        } else if !quoted && i >= from && s[i..].starts_with(pat) {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Split at top-level (outside quotes and parentheses) occurrences of `sep`.
fn split_top<'a>(s: &'a str, sep: &str) -> Vec<&'a str> {
    let b = s.as_bytes();
    let (mut out, mut start, mut depth, mut quoted, mut i) = (vec![], 0, 0i32, false, 0);
    while i < b.len() {
        match b[i] {
            b'\'' => quoted = !quoted,
            b'(' if !quoted => depth += 1,
            b')' if !quoted => depth -= 1,
            _ if !quoted && depth == 0 && s[i..].starts_with(sep) => {
                out.push(&s[start..i]);
                i += sep.len();
                start = i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    out.push(&s[start..]);
    out
}

/// Remove `::type` casts that are outside quotes; the review shows the values the way a person writes them.
fn strip_casts(s: &str) -> String {
    let mut out = String::new();
    let (mut quoted, mut it) = (false, s.char_indices().peekable());
    while let Some((i, c)) = it.next() {
        if c == '\'' {
            quoted = !quoted;
        }
        if !quoted && s[i..].starts_with("::") {
            // Skip the type name: up to a comma, a closing parenthesis or the next clause word.
            let rest = &s[i + 2..];
            let end = rest.find([',', ')']).unwrap_or(rest.len());
            let end = [" and ", " where ", " returning "].iter().filter_map(|k| rest[..end].find(k)).min().unwrap_or(end);
            for _ in 0..(2 + rest[..end].chars().count() - 1) {
                it.next();
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// The statement as the review panel shows it: lower-case keywords, one clause per line, no casts
/// and no `returning` list other than `returning *` on an insert (spec "Review and submit").
pub fn format_change(preview: &str) -> String {
    let clean = strip_casts(preview.trim().trim_end_matches(';'));
    let (body, returning) = match find_top(&clean, " returning ", 0) {
        Some(i) => (clean[..i].to_string(), true),
        None => (clean.clone(), false),
    };
    let mut out = if let Some(rest) = body.strip_prefix("update ") {
        let (head, tail) = rest.split_once(" set ").unwrap_or((rest, ""));
        let (set, wher) = match find_top(tail, " where ", 0) {
            Some(i) => (&tail[..i], &tail[i + 7..]),
            None => (tail, ""),
        };
        let sets = split_top(set, ", ");
        let mut o = format!("update {head}");
        for (n, x) in sets.iter().enumerate() {
            o.push_str(if n == 0 { "\n   set " } else { ",\n       " });
            o.push_str(x);
        }
        for (n, w) in split_top(wher, " and ").iter().enumerate() {
            o.push_str(if n == 0 { "\n where " } else { "\n   and " });
            o.push_str(w);
        }
        o
    } else if let Some(rest) = body.strip_prefix("delete from ") {
        let (head, wher) = match find_top(rest, " where ", 0) {
            Some(i) => (&rest[..i], &rest[i + 7..]),
            None => (rest, ""),
        };
        let mut o = format!("delete from {head}");
        for (n, w) in split_top(wher, " and ").iter().enumerate() {
            o.push_str(if n == 0 { "\n where " } else { "\n   and " });
            o.push_str(w);
        }
        o
    } else if let Some(i) = find_top(&body, " values ", 0) {
        format!("{}\n{}", &body[..i], body[i + 1..].trim())
    } else {
        body
    };
    if returning && out.starts_with("insert") {
        out.push_str("\nreturning *");
    }
    out.push(';');
    out
}


// ---- Format (console toolbar) -----------------------------------------------------------

/// Words the editor treats as keywords; Format lower-cases them.
pub const SQL_KEYWORDS: &[&str] = &[
    "select", "from", "where", "and", "or", "not", "insert", "into", "values", "update", "set", "delete", "create", "table", "alter",
    "drop", "rename", "to", "column", "schema", "database", "view", "materialized", "foreign", "function", "procedure", "sequence",
    "type", "domain", "role", "extension", "cascade", "with", "force", "returning", "default", "null", "is", "distinct", "join",
    "left", "right", "inner", "outer", "full", "cross", "on", "group", "by", "order", "limit", "offset", "having", "as", "in", "like",
    "ilike", "case", "when", "then", "else", "end", "union", "all", "explain", "analyze", "begin", "commit", "rollback", "primary",
    "key", "references", "unique", "check", "index", "using", "if", "exists", "desc", "asc", "between", "true", "false",
];

fn split_statements(sql: &str) -> Vec<String> {
    let (mut out, mut cur, mut quote): (Vec<String>, String, Option<char>) = (vec![], String::new(), None);
    for c in sql.chars() {
        match quote {
            Some(q) => {
                cur.push(c);
                if c == q {
                    quote = None;
                }
            }
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                cur.push(c);
            }
            None if c == ';' => out.push(std::mem::take(&mut cur)),
            None => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

/// One statement: lower-case keywords, each main clause on its own line (spec "Editor").
fn format_one(sql: &str) -> String {
    let chars: Vec<char> = sql.trim().chars().collect();
    let (mut out, mut depth, mut i) = (String::new(), 0i32, 0);
    let mut prev_word = String::new();
    let break_words = ["from", "where", "group", "order", "limit", "having", "union", "left", "right", "inner", "full", "cross", "join"];
    let join_mods = ["left", "right", "inner", "full", "cross", "outer", "natural"];
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' || c == '"' {
            let mut j = i + 1;
            while j < chars.len() && chars[j] != c {
                j += 1;
            }
            let j = (j + 1).min(chars.len());
            out.extend(&chars[i..j]);
            i = j;
            prev_word.clear();
        } else if c == '-' && chars.get(i + 1) == Some(&'-') {
            let j = chars[i..].iter().position(|&x| x == '\n').map(|p| i + p).unwrap_or(chars.len());
            out.extend(&chars[i..j]);
            out.push('\n');
            i = j + 1;
        } else if c.is_alphabetic() || c == '_' {
            let mut j = i;
            while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_' || chars[j] == '$') {
                j += 1;
            }
            let word: String = chars[i..j].iter().collect();
            let lower = word.to_lowercase();
            let is_kw = SQL_KEYWORDS.contains(&lower.as_str());
            let breaks = depth == 0
                && break_words.contains(&lower.as_str())
                && !out.is_empty()
                && prev_word != "delete"
                && !join_mods.contains(&prev_word.as_str())
                && !(lower == "join" && join_mods.contains(&prev_word.as_str()))
                && !(lower == "by" || lower == "outer");
            if breaks {
                while out.ends_with(' ') {
                    out.pop();
                }
                out.push('\n');
            }
            out.push_str(if is_kw { &lower } else { &word });
            prev_word = lower;
            i = j;
        } else if c.is_whitespace() {
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            if !out.is_empty() && !out.ends_with('\n') {
                out.push(' ');
            }
        } else {
            if c == '(' {
                depth += 1;
            } else if c == ')' {
                depth -= 1;
            }
            out.push(c);
            i += 1;
            prev_word.clear();
        }
    }
    out.trim().to_string()
}

/// Format every statement of the editor text; statements are separated by a blank line.
pub fn format_sql(sql: &str) -> String {
    let parts: Vec<String> = split_statements(sql).iter().map(|s| format_one(s)).filter(|s| !s.is_empty()).collect();
    let mut text = parts.join(";\n\n");
    if !parts.is_empty() && sql.trim_end().ends_with(';') {
        text.push(';');
    }
    text
}

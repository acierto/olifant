//! Splitting a script into statements with Postgres' own parser, so dollar-quoted
//! bodies and semicolons inside strings and comments do not split a statement.

/// One statement of a script and where it sits in the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stmt {
    /// Byte range in the script, without surrounding whitespace and the final `;`.
    pub start: usize,
    pub end: usize,
    pub sql: String,
}

fn locate<'a>(script: &str, parts: impl IntoIterator<Item = &'a str>) -> Vec<Stmt> {
    let base = script.as_ptr() as usize;
    let mut out = vec![];
    for part in parts {
        let off = part.as_ptr() as usize;
        if off < base || off + part.len() > base + script.len() {
            continue; // not a slice of the script; cannot happen with pg_query
        }
        let start0 = off - base;
        let trimmed = part.trim_end().trim_end_matches(';').trim_end();
        let lead = trimmed.len() - trimmed.trim_start().len();
        let t = trimmed.trim_start();
        // A piece that holds only comments or nothing is not a statement.
        if strip_comments(t).trim().is_empty() {
            continue;
        }
        out.push(Stmt { start: start0 + lead, end: start0 + lead + t.len(), sql: t.to_string() });
    }
    out
}

/// Remove `--` and `/* */` comments, for checking whether anything is left.
fn strip_comments(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (String::new(), 0);
    while i < b.len() {
        if b[i..].starts_with(b"--") {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if b[i..].starts_with(b"/*") {
            let mut depth = 0;
            while i < b.len() {
                if b[i..].starts_with(b"/*") {
                    depth += 1;
                    i += 2;
                } else if b[i..].starts_with(b"*/") {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
        } else {
            out.push(b[i] as char);
            i += 1;
        }
    }
    out
}

/// Split `script` into statements. Uses the real Postgres parser. When the
/// script has a syntax error the parser refuses all of it, so a small scanner
/// that understands quotes, dollar quotes and comments splits it instead; one
/// bad statement then never hides or stops the others.
pub fn split(script: &str) -> Vec<Stmt> {
    match pg_query::split_with_parser(script) {
        Ok(parts) => locate(script, parts),
        Err(_) => locate(script, scan(script)),
    }
}

/// Split at top-level semicolons. Pieces are slices of `script`.
fn scan(script: &str) -> Vec<&str> {
    let b = script.as_bytes();
    let (mut parts, mut start, mut i) = (vec![], 0, 0);
    while i < b.len() {
        match b[i] {
            b'\'' => {
                // String literal; `''` is an escaped quote. After an E prefix a backslash escapes too.
                let escape = i > 0 && matches!(b[i - 1], b'e' | b'E');
                i += 1;
                while i < b.len() {
                    if escape && b[i] == b'\\' {
                        i += 2;
                    } else if b[i] == b'\'' {
                        if b.get(i + 1) == Some(&b'\'') {
                            i += 2;
                        } else {
                            i += 1;
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
            }
            b'"' => {
                i += 1;
                while i < b.len() {
                    if b[i] == b'"' {
                        if b.get(i + 1) == Some(&b'"') {
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    i += 1;
                }
            }
            b'-' if b.get(i + 1) == Some(&b'-') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let mut depth = 0;
                while i < b.len() {
                    if b[i..].starts_with(b"/*") {
                        depth += 1;
                        i += 2;
                    } else if b[i..].starts_with(b"*/") {
                        depth -= 1;
                        i += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
            }
            b'$' => {
                // `$tag$ ... $tag$`, where the tag is empty or an identifier.
                let tag_end = b[i + 1..].iter().position(|c| !(c.is_ascii_alphanumeric() || *c == b'_'));
                match tag_end {
                    Some(n) if b.get(i + 1 + n) == Some(&b'$') && !b.get(i + 1).is_some_and(|c| c.is_ascii_digit()) => {
                        let tag = &script[i..i + n + 2];
                        i += n + 2;
                        match script[i..].find(tag) {
                            Some(p) => i += p + tag.len(),
                            None => i = b.len(),
                        }
                    }
                    _ => i += 1,
                }
            }
            b';' => {
                parts.push(&script[start..i]);
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    parts.push(&script[start..]);
    parts
}

/// The statement the cursor is in, or the one just before it when the cursor
/// sits in whitespace after a statement. `None` for an empty script.
pub fn statement_at(stmts: &[Stmt], offset: usize) -> Option<&Stmt> {
    stmts
        .iter()
        .find(|s| offset >= s.start && offset <= s.end)
        .or_else(|| stmts.iter().rev().find(|s| s.end <= offset))
        .or_else(|| stmts.first())
}

/// The statements that overlap the byte range `[from, to)`.
pub fn statements_in(stmts: &[Stmt], from: usize, to: usize) -> Vec<&Stmt> {
    stmts.iter().filter(|s| s.start < to && s.end > from).collect()
}

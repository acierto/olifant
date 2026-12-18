//! Fuzzy name matching for quick open: the query's letters must appear in
//! order in the name; consecutive runs and word starts score higher.

/// Score of `query` against `name`, or `None` when it does not match.
/// Higher is better. Case is ignored.
pub fn score(query: &str, name: &str) -> Option<i32> {
    let q: Vec<char> = query.chars().filter(|c| !c.is_whitespace()).flat_map(|c| c.to_lowercase()).collect();
    if q.is_empty() {
        return Some(0);
    }
    let n: Vec<char> = name.chars().collect();
    let lower: Vec<char> = n.iter().flat_map(|c| c.to_lowercase()).collect();
    if lower.len() != n.len() {
        // Rare case-folding that changes length: fall back to a plain subsequence check.
        let mut it = lower.iter();
        return q.iter().all(|c| it.any(|x| x == c)).then_some(0);
    }

    let mut total = 0;
    let mut pos = 0;
    let mut prev: Option<usize> = None;
    for &qc in &q {
        let found = (pos..lower.len()).find(|&i| lower[i] == qc)?;
        let mut s = 10;
        if prev.is_some_and(|p| p + 1 == found) {
            s += 15; // consecutive
        }
        if found == 0 || !n[found - 1].is_alphanumeric() || (n[found].is_uppercase() && n[found - 1].is_lowercase()) {
            s += 10; // word start
        }
        if found == 0 {
            s += 5;
        }
        total += s;
        prev = Some(found);
        pos = found + 1;
    }
    // Prefer shorter names and tighter matches.
    total -= (lower.len() as i32 - q.len() as i32).min(20);
    Some(total)
}

//! Turns `EXPLAIN (FORMAT JSON)` output into a plan model with per-node timings
//! and warnings. Pure: a JSON string in, a model out. No database access.

use serde_json::Value;

#[derive(Debug, thiserror::Error)]
pub enum PlanError {
    #[error("the plan is not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("the JSON is not an EXPLAIN plan: {0}")]
    Shape(&'static str),
}

/// Something worth looking at in a node.
#[derive(Debug, Clone, PartialEq)]
pub enum Warning {
    /// A sequential scan that throws away most of the rows it reads.
    SeqScanDiscardsRows { removed: f64, kept: f64 },
    /// A sort or hash that spilled to disk.
    SpilledToDisk { what: String },
    /// An inner side of a nested loop that ran very many times.
    HighLoopCount { loops: f64 },
    /// The planner's row estimate is far from the actual row count.
    BadEstimate { planned: f64, actual: f64, factor: f64 },
}

impl Warning {
    pub fn describe(&self) -> String {
        match self {
            Warning::SeqScanDiscardsRows { removed, kept } => {
                format!("sequential scan discards {removed:.0} rows and keeps {kept:.0}; an index may help")
            }
            Warning::SpilledToDisk { what } => format!("{what} spilled to disk; more work_mem may help"),
            Warning::HighLoopCount { loops } => format!("inner side of a nested loop ran {loops:.0} times"),
            Warning::BadEstimate { planned, actual, factor } => {
                format!("planner expected {planned:.0} rows per loop, got {actual:.0} ({factor:.0}x off)")
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct Node {
    /// Position in pre-order, starting at 0 for the root.
    pub id: usize,
    pub node_type: String,
    pub relation: Option<String>,
    pub alias: Option<String>,
    pub index_name: Option<String>,
    pub startup_cost: f64,
    pub total_cost: f64,
    /// Rows the planner expects, per loop.
    pub plan_rows: f64,
    /// Rows produced, per loop. `None` when the statement was not executed.
    pub actual_rows: Option<f64>,
    pub loops: Option<f64>,
    /// Time of one loop in milliseconds.
    pub actual_total_time: Option<f64>,
    /// Own time across all loops in milliseconds, children excluded.
    pub self_ms: Option<f64>,
    /// `self_ms` as a share of the whole run, 0 to 1.
    pub share: Option<f64>,
    /// How far actual rows are from planned rows: always at least 1.
    pub estimate_factor: Option<f64>,
    pub buffers_hit: Option<f64>,
    pub buffers_read: Option<f64>,
    /// Every property of the node as text, in the order Postgres gave them.
    pub properties: Vec<(String, String)>,
    pub warnings: Vec<Warning>,
    pub children: Vec<Node>,
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub root: Node,
    pub planning_ms: Option<f64>,
    pub execution_ms: Option<f64>,
    /// True when the plan came from `EXPLAIN ANALYZE`.
    pub analyzed: bool,
    pub node_count: usize,
}

impl Plan {
    /// Nodes in display order with their depth.
    pub fn flatten(&self) -> Vec<(usize, &Node)> {
        fn walk<'a>(n: &'a Node, depth: usize, out: &mut Vec<(usize, &'a Node)>) {
            out.push((depth, n));
            for c in &n.children {
                walk(c, depth + 1, out);
            }
        }
        let mut out = Vec::with_capacity(self.node_count);
        walk(&self.root, 0, &mut out);
        out
    }

    pub fn warning_count(&self) -> usize {
        self.flatten().iter().map(|(_, n)| n.warnings.len()).sum()
    }
}

/// Estimate error above this factor raises a warning.
pub const ESTIMATE_FACTOR_LIMIT: f64 = 10.0;
/// A nested-loop inner side running at least this many times raises a warning.
pub const HIGH_LOOP_COUNT: f64 = 10_000.0;
/// A sequential scan needs to discard at least this many rows to raise a warning.
pub const SEQ_SCAN_MIN_REMOVED: f64 = 1_000.0;
/// ...and discard more than this share of the rows it read.
pub const SEQ_SCAN_REMOVED_SHARE: f64 = 0.9;

pub fn parse(json: &str) -> Result<Plan, PlanError> {
    let v: Value = serde_json::from_str(json)?;
    let top = match &v {
        Value::Array(a) => a.first().ok_or(PlanError::Shape("empty array"))?,
        other => other,
    };
    let plan = top.get("Plan").ok_or(PlanError::Shape("no \"Plan\" key"))?;
    let mut counter = 0;
    let mut root = build(plan, &mut counter, None);
    let analyzed = root.actual_total_time.is_some();
    let total_ms = root.actual_total_time.map(|t| t * root.loops.unwrap_or(1.0));
    finish(&mut root, total_ms);
    Ok(Plan {
        root,
        planning_ms: top.get("Planning Time").and_then(Value::as_f64),
        execution_ms: top.get("Execution Time").and_then(Value::as_f64),
        analyzed,
        node_count: counter,
    })
}

fn num(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64)
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

fn render(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(render).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

fn build(v: &Value, counter: &mut usize, parent_type: Option<&str>) -> Node {
    let id = *counter;
    *counter += 1;
    let node_type = text(v, "Node Type").unwrap_or_default();
    let properties: Vec<(String, String)> = v
        .as_object()
        .map(|o| {
            o.iter()
                .filter(|(k, _)| k.as_str() != "Plans")
                .map(|(k, val)| (k.clone(), render(val)))
                .collect()
        })
        .unwrap_or_default();
    let hit = sum(v, &["Shared Hit Blocks", "Local Hit Blocks"]);
    let read = sum(v, &["Shared Read Blocks", "Local Read Blocks"]);
    let _ = parent_type;
    let children: Vec<Node> = v
        .get("Plans")
        .and_then(Value::as_array)
        .map(|a| a.iter().map(|c| build(c, counter, Some(&node_type))).collect())
        .unwrap_or_default();
    Node {
        id,
        relation: text(v, "Relation Name"),
        alias: text(v, "Alias"),
        index_name: text(v, "Index Name"),
        startup_cost: num(v, "Startup Cost").unwrap_or(0.0),
        total_cost: num(v, "Total Cost").unwrap_or(0.0),
        plan_rows: num(v, "Plan Rows").unwrap_or(0.0),
        actual_rows: num(v, "Actual Rows"),
        loops: num(v, "Actual Loops"),
        actual_total_time: num(v, "Actual Total Time"),
        self_ms: None,
        share: None,
        estimate_factor: None,
        buffers_hit: hit,
        buffers_read: read,
        properties,
        warnings: vec![],
        children,
        node_type,
    }
}

fn sum(v: &Value, keys: &[&str]) -> Option<f64> {
    let vals: Vec<f64> = keys.iter().filter_map(|k| num(v, k)).collect();
    if vals.is_empty() { None } else { Some(vals.iter().sum()) }
}

fn prop<'a>(n: &'a Node, key: &str) -> Option<&'a str> {
    n.properties.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

fn prop_num(n: &Node, key: &str) -> Option<f64> {
    prop(n, key).and_then(|s| s.parse().ok())
}

/// Fills in the computed fields once the tree is built.
fn finish(n: &mut Node, total_ms: Option<f64>) {
    for c in &mut n.children {
        finish(c, total_ms);
    }
    let loops = n.loops.unwrap_or(1.0);
    if let Some(t) = n.actual_total_time {
        let own_total = t * loops;
        let children: f64 = n
            .children
            .iter()
            .map(|c| c.actual_total_time.unwrap_or(0.0) * c.loops.unwrap_or(1.0))
            .sum();
        let self_ms = (own_total - children).max(0.0);
        n.self_ms = Some(self_ms);
        n.share = total_ms.filter(|t| *t > 0.0).map(|t| (self_ms / t).clamp(0.0, 1.0));
    }
    if let Some(actual) = n.actual_rows {
        let a = actual.max(1.0);
        let p = n.plan_rows.max(1.0);
        n.estimate_factor = Some((a / p).max(p / a));
    }

    // Warnings.
    let mut w = vec![];
    if n.node_type == "Seq Scan"
        && let Some(actual) = n.actual_rows
    {
        let removed = prop_num(n, "Rows Removed by Filter").unwrap_or(0.0) * loops;
        let kept = actual * loops;
        if removed >= SEQ_SCAN_MIN_REMOVED && removed / (removed + kept) > SEQ_SCAN_REMOVED_SHARE {
            w.push(Warning::SeqScanDiscardsRows { removed, kept });
        }
    }
    if prop(n, "Sort Space Type") == Some("Disk") {
        w.push(Warning::SpilledToDisk { what: "sort".into() });
    }
    if n.node_type == "Hash" && prop_num(n, "Hash Batches").is_some_and(|b| b > 1.0) {
        w.push(Warning::SpilledToDisk { what: "hash".into() });
    }
    if n.node_type == "Aggregate" && prop_num(n, "Disk Usage").is_some_and(|d| d > 0.0) {
        w.push(Warning::SpilledToDisk { what: "aggregate".into() });
    }
    if n.node_type == "Nested Loop"
        && let Some(inner) = n.children.get(1)
        && let Some(l) = inner.loops
        && l >= HIGH_LOOP_COUNT
    {
        w.push(Warning::HighLoopCount { loops: l });
    }
    if let (Some(f), Some(actual)) = (n.estimate_factor, n.actual_rows)
        && f > ESTIMATE_FACTOR_LIMIT
    {
        w.push(Warning::BadEstimate { planned: n.plan_rows, actual, factor: f });
    }
    n.warnings = w;
}

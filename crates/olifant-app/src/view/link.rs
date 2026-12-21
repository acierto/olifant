//! What a tab knows about its console: connection state, results, output.
//! Both console tabs and table tabs hold one. Engine events are folded in by
//! [`Link::apply`]; the tab decides what else to do about them.

use olifant_engine::console::ConsoleEvent;
use olifant_engine::value::Value;
use olifant_engine::{CloseReason, ColumnInfo, ConsoleId, ErrorInfo, Outcome, RequestId, ResultId, RunId, TxnState};
use gpui_kit::UniformListScrollHandle;
use std::sync::Arc;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutKind {
    Ok,
    Error,
    Notice,
    Info,
}

#[derive(Debug, Clone)]
pub struct OutLine {
    pub kind: OutKind,
    pub text: String,
    pub detail: Option<String>,
}

pub struct Grid {
    pub result: ResultId,
    /// Position of the statement in its run, for the tab label.
    pub index: usize,
    pub columns: Arc<Vec<ColumnInfo>>,
    pub rows: Vec<Vec<Value>>,
    pub complete: bool,
    pub closed: Option<CloseReason>,
    pub widths: Vec<f32>,
    pub scroll: UniformListScrollHandle,
    pub selected: Option<(usize, usize)>,
    pub fetching: bool,
    /// Column and direction (true: ascending) the loaded rows are sorted by, chosen on a header.
    pub sort: Option<(usize, bool)>,
}

const CHAR_PX: f32 = 7.4;

/// Numbers by value, booleans false before true, everything else as text without regard to case.
/// A null is greater than anything, so it ends up last when ascending.
pub fn cmp_values(a: Option<&Value>, b: Option<&Value>) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    fn num(v: &Value) -> Option<f64> {
        match v {
            Value::Int(i) => Some(*i as f64),
            Value::Float(f) => Some(*f),
            Value::Numeric(s) => s.parse().ok(),
            Value::Bool(b) => Some(*b as u8 as f64),
            _ => None,
        }
    }
    let (Some(a), Some(b)) = (a, b) else { return Equal };
    match (matches!(a, Value::Null), matches!(b, Value::Null)) {
        (true, true) => return Equal,
        (true, false) => return Greater,
        (false, true) => return Less,
        _ => {}
    }
    if let (Some(x), Some(y)) = (num(a), num(b)) {
        return x.partial_cmp(&y).unwrap_or(Equal);
    }
    let text = |v: &Value| v.display().map(|t| t.to_lowercase()).unwrap_or_default();
    text(a).cmp(&text(b))
}

impl Grid {
    pub fn new(result: ResultId, index: usize, columns: Arc<Vec<ColumnInfo>>) -> Self {
        let widths = columns.iter().map(|c| (c.name.chars().count() as f32 * 7.4 + c.type_name.chars().count() as f32 * 6.6 + 44.0).clamp(90.0, 420.0)).collect();
        Grid {
            result,
            index,
            columns,
            rows: vec![],
            complete: false,
            closed: None,
            widths,
            scroll: UniformListScrollHandle::new(),
            selected: None,
            fetching: false,
            sort: None,
        }
    }

    pub fn push(&mut self, rows: Vec<Vec<Value>>, complete: bool) {
        // Column widths follow the content of the first rows only, so they do not jump while paging.
        if self.rows.len() < 100 {
            for r in rows.iter().take(100 - self.rows.len()) {
                for (i, v) in r.iter().enumerate() {
                    let n = v.display().map(|t| t.chars().take(60).count()).unwrap_or(4);
                    let w = (n as f32 * CHAR_PX + 24.0).clamp(80.0, 420.0);
                    if let Some(slot) = self.widths.get_mut(i)
                        && w > *slot
                    {
                        *slot = w;
                    }
                }
            }
        }
        self.rows.extend(rows);
        self.complete |= complete;
        self.fetching = false;
        self.apply_sort();
    }

    /// Order the rows loaded so far by the chosen column. Nulls go last. Rows that arrive later
    /// are merged in by the next call.
    pub fn apply_sort(&mut self) {
        let Some((col, asc)) = self.sort else { return };
        self.rows.sort_by(|a, b| {
            let o = cmp_values(a.get(col), b.get(col));
            if asc { o } else { o.reverse() }
        });
        self.selected = None;
    }

    pub fn total_width(&self) -> f32 {
        50.0 + self.widths.iter().sum::<f32>()
    }

    /// `500+` while more rows are waiting on the server.
    pub fn count_label(&self) -> String {
        if self.complete || self.closed == Some(CloseReason::Completed) {
            format!("{} rows", self.rows.len())
        } else {
            format!("{}+ rows", self.rows.len())
        }
    }
}

#[derive(Debug, Clone)]
pub struct StmtLine {
    pub sql: String,
    pub state: StmtState,
}

#[derive(Debug, Clone)]
pub enum StmtState {
    Waiting,
    Running,
    Done,
}

#[derive(Default)]
pub struct Link {
    pub console: Option<ConsoleId>,
    pub open_request: Option<RequestId>,
    pub open_error: Option<String>,
    pub txn: Option<TxnState>,
    pub manual: bool,
    pub running: Option<RunId>,
    pub run_started: Option<Instant>,
    /// The statements of the last run, for re-running after a confirmation.
    pub last_run: Vec<String>,
    pub statements: Vec<StmtLine>,
    pub grids: Vec<Grid>,
    pub output: Vec<OutLine>,
    /// Which result is shown: an index into `grids`, or `None` for the output pane.
    pub active: Option<usize>,
    pub last_error: Option<ErrorInfo>,
    /// Waiting for the user to confirm a change on a production connection.
    pub confirm: Option<Vec<String>>,
    pub last_summary: String,
}

impl Link {
    pub fn is_open(&self) -> bool {
        self.console.is_some()
    }

    pub fn txn_state(&self) -> TxnState {
        self.txn.unwrap_or(TxnState::None)
    }

    pub fn grid_mut(&mut self, r: ResultId) -> Option<&mut Grid> {
        self.grids.iter_mut().find(|g| g.result == r)
    }

    fn out(&mut self, kind: OutKind, text: impl Into<String>, detail: Option<String>) {
        self.output.push(OutLine { kind, text: text.into(), detail });
        if self.output.len() > 2000 {
            self.output.drain(..500);
        }
    }

    pub fn info(&mut self, text: impl Into<String>) {
        self.out(OutKind::Info, text, None);
    }

    /// Fold one event of this tab's console into the state.
    pub fn apply(&mut self, ev: &ConsoleEvent) {
        match ev {
            ConsoleEvent::Opened { console, .. } => {
                self.console = Some(*console);
                self.open_request = None;
                self.open_error = None;
            }
            ConsoleEvent::OpenFailed { error, .. } => {
                self.open_request = None;
                self.open_error = Some(error.clone());
            }
            ConsoleEvent::Closed { .. } => {
                self.console = None;
                self.running = None;
                self.open_error = Some("The connection was closed.".into());
            }
            ConsoleEvent::ConfirmRequired { statements, .. } => {
                self.confirm = Some(statements.clone());
            }
            ConsoleEvent::Refused { reason, .. } => {
                self.running = None;
                self.last_summary = reason.clone();
                self.out(OutKind::Error, reason.clone(), None);
                self.active = None;
            }
            ConsoleEvent::RunStarted { run, count, .. } => {
                self.running = Some(*run);
                self.run_started = Some(Instant::now());
                self.confirm = None;
                self.last_error = None;
                self.grids.clear();
                self.active = None;
                self.statements = (0..*count).map(|_| StmtLine { sql: String::new(), state: StmtState::Waiting }).collect();
                self.last_summary = "Running…".into();
            }
            ConsoleEvent::StatementStarted { index, sql, .. } => {
                if let Some(s) = self.statements.get_mut(*index) {
                    s.sql = sql.clone();
                    s.state = StmtState::Running;
                }
            }
            ConsoleEvent::Columns { result, index, columns, .. } => {
                self.grids.push(Grid::new(*result, *index, columns.clone()));
                self.active = Some(self.grids.len() - 1);
            }
            ConsoleEvent::Rows { result, rows, complete, .. } => {
                if let Some(g) = self.grid_mut(*result) {
                    g.push(rows.clone(), *complete);
                }
            }
            ConsoleEvent::StatementFinished { index, outcome, elapsed, .. } => {
                let sql = self.statements.get(*index).map(|s| s.sql.clone()).unwrap_or_default();
                let first = sql.lines().next().unwrap_or("").chars().take(80).collect::<String>();
                match outcome {
                    Outcome::Rows { count, complete } => {
                        let n = if *complete { format!("{count} rows") } else { format!("{count}+ rows") };
                        self.out(OutKind::Ok, format!("{n} in {} ms", elapsed.as_millis()), Some(first));
                    }
                    Outcome::Command { verb, affected } => {
                        let text = match affected {
                            Some(n) => format!("{verb} {n} in {} ms", elapsed.as_millis()),
                            None => format!("{verb} done in {} ms", elapsed.as_millis()),
                        };
                        self.out(OutKind::Ok, text, Some(first));
                        if self.grids.is_empty() {
                            self.active = None;
                        }
                    }
                    Outcome::Error(e) => {
                        let mut detail = Vec::new();
                        if let Some(d) = &e.detail {
                            detail.push(format!("Detail: {d}"));
                        }
                        if let Some(h) = &e.hint {
                            detail.push(format!("Hint: {h}"));
                        }
                        if let Some(p) = e.position {
                            let (line, col) = line_col(&sql, p);
                            detail.push(format!("At line {line}, column {col} of the statement"));
                        }
                        let head = if e.cancelled { format!("Cancelled: {}", e.message) } else { format!("Error: {}", e.message) };
                        self.out(OutKind::Error, head, (!detail.is_empty()).then(|| detail.join("\n")));
                        self.last_error = Some(e.clone());
                        self.active = None;
                    }
                    Outcome::Skipped => {
                        self.out(OutKind::Info, "Not run", Some(first));
                    }
                }
                if let Some(s) = self.statements.get_mut(*index) {
                    s.state = StmtState::Done;
                }
            }
            ConsoleEvent::RunFinished { cancelled, .. } => {
                self.running = None;
                let total = self.run_started.map(|t| t.elapsed()).unwrap_or_default();
                self.last_summary = format!(
                    "{}{} statement{} in {} ms",
                    if *cancelled { "Cancelled. " } else { "" },
                    self.statements.len(),
                    if self.statements.len() == 1 { "" } else { "s" },
                    total.as_millis()
                );
            }
            ConsoleEvent::ResultClosed { result, reason, .. } => {
                if let Some(g) = self.grid_mut(*result) {
                    g.closed = Some(*reason);
                    g.fetching = false;
                    if *reason == CloseReason::Completed {
                        g.complete = true;
                    }
                }
                let msg = match reason {
                    CloseReason::IdleTimeout => Some("A result was closed after sitting unused for a while, which ends the transaction it held. Run the statement again to see more rows."),
                    CloseReason::TransactionEnded => Some("A result was closed because its transaction ended. Run the statement again to see more rows."),
                    _ => None,
                };
                if let Some(m) = msg {
                    self.out(OutKind::Info, m, None);
                }
            }
            ConsoleEvent::Notice { severity, message, .. } => {
                self.out(OutKind::Notice, format!("{severity}: {message}"), None);
            }
            ConsoleEvent::Txn { state, manual, .. } => {
                self.txn = Some(*state);
                self.manual = *manual;
            }
            ConsoleEvent::Failed { message, .. } => {
                self.out(OutKind::Error, message.clone(), None);
                self.active = None;
                for g in &mut self.grids {
                    g.fetching = false;
                }
            }
            _ => {}
        }
    }
}

/// Line and column (both 1-based) of a character offset in `sql`.
pub fn line_col(sql: &str, pos_chars: usize) -> (usize, usize) {
    let mut line = 1;
    let mut col = 1;
    for (i, ch) in sql.chars().enumerate() {
        if i + 1 >= pos_chars {
            break;
        }
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

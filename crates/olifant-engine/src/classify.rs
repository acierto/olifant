//! What a statement does, read from Postgres' own parse tree. Used to refuse
//! writes on read-only profiles, to ask before changing a production database,
//! to page row-returning statements with a cursor, and to follow transactions.

use pg_query::NodeEnum;
use pg_query::protobuf::TransactionStmtKind as T;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxnControl {
    Begin,
    Commit,
    Rollback,
    /// `SAVEPOINT`, `RELEASE`, `ROLLBACK TO`: no change to whether a transaction is open.
    Savepoint,
    /// `PREPARE TRANSACTION` and friends.
    TwoPhase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Reads only: `SELECT`, `SHOW`, `EXPLAIN` without analyze, `SET`.
    Read,
    /// Changes rows: `INSERT`, `UPDATE`, `DELETE`, `MERGE`, `COPY ... FROM`, `SELECT INTO`.
    Write,
    /// Changes structure or anything else that may change the database.
    Ddl,
    Transaction(TxnControl),
    /// The text did not parse. The server will report the error.
    Unparsed,
}

#[derive(Debug, Clone)]
pub struct Info {
    pub kind: Kind,
    /// Can be paged with `DECLARE ... CURSOR`.
    pub cursorable: bool,
    /// Upper-case verb for messages, such as `INSERT` or `CREATE TABLE`.
    pub verb: String,
}

impl Info {
    /// Changes data or structure, so a production profile asks first.
    pub fn changes_database(&self) -> bool {
        matches!(self.kind, Kind::Write | Kind::Ddl)
    }
}

pub fn classify(sql: &str) -> Info {
    let Ok(parsed) = pg_query::parse(sql, pg_query::ParserOptions::default()) else {
        return Info { kind: Kind::Unparsed, cursorable: false, verb: String::new() };
    };
    let Some(node) = parsed.protobuf.stmts.first().and_then(|s| s.stmt.as_ref()).and_then(|n| n.node.as_ref()) else {
        return Info { kind: Kind::Unparsed, cursorable: false, verb: String::new() };
    };
    let info = |kind, cursorable, verb: &str| Info { kind, cursorable, verb: verb.to_string() };
    match node {
        NodeEnum::SelectStmt(s) => {
            let writes_in_cte = s
                .with_clause
                .as_ref()
                .is_some_and(|w| w.ctes.iter().any(|c| matches!(c.node, Some(NodeEnum::CommonTableExpr(ref e)) if e.ctequery.as_ref().and_then(|q| q.node.as_ref()).is_some_and(|n| !matches!(n, NodeEnum::SelectStmt(_))))));
            if s.into_clause.is_some() {
                info(Kind::Write, false, "SELECT INTO")
            } else if writes_in_cte {
                info(Kind::Write, false, "WITH")
            } else {
                info(Kind::Read, true, "SELECT")
            }
        }
        NodeEnum::InsertStmt(_) => info(Kind::Write, false, "INSERT"),
        NodeEnum::UpdateStmt(_) => info(Kind::Write, false, "UPDATE"),
        NodeEnum::DeleteStmt(_) => info(Kind::Write, false, "DELETE"),
        NodeEnum::MergeStmt(_) => info(Kind::Write, false, "MERGE"),
        NodeEnum::CopyStmt(c) => info(if c.is_from { Kind::Write } else { Kind::Read }, false, "COPY"),
        NodeEnum::VariableShowStmt(_) => info(Kind::Read, false, "SHOW"),
        NodeEnum::VariableSetStmt(_) => info(Kind::Read, false, "SET"),
        NodeEnum::ExplainStmt(e) => {
            let analyze = e.options.iter().any(|o| match &o.node {
                Some(NodeEnum::DefElem(d)) => d.defname.eq_ignore_ascii_case("analyze") && !defelem_is_false(d),
                _ => false,
            });
            let inner_reads = e
                .query
                .as_ref()
                .and_then(|q| q.node.as_ref())
                .is_some_and(|n| matches!(n, NodeEnum::SelectStmt(_)));
            if analyze && !inner_reads {
                info(Kind::Write, false, "EXPLAIN ANALYZE")
            } else {
                info(Kind::Read, false, "EXPLAIN")
            }
        }
        NodeEnum::TransactionStmt(t) => {
            let ctl = match T::try_from(t.kind) {
                Ok(T::TransStmtBegin | T::TransStmtStart) => TxnControl::Begin,
                Ok(T::TransStmtCommit) => TxnControl::Commit,
                Ok(T::TransStmtRollback) => TxnControl::Rollback,
                Ok(T::TransStmtSavepoint | T::TransStmtRelease | T::TransStmtRollbackTo) => TxnControl::Savepoint,
                _ => TxnControl::TwoPhase,
            };
            info(Kind::Transaction(ctl), false, "TRANSACTION")
        }
        other => info(Kind::Ddl, false, &verb_of(other)),
    }
}

fn defelem_is_false(d: &pg_query::protobuf::DefElem) -> bool {
    use pg_query::protobuf::a_const::Val;
    match d.arg.as_ref().and_then(|a| a.node.as_ref()) {
        Some(NodeEnum::String(s)) => matches!(s.sval.to_ascii_lowercase().as_str(), "false" | "off"),
        Some(NodeEnum::Integer(i)) => i.ival == 0,
        Some(NodeEnum::AConst(c)) => matches!(&c.val, Some(Val::Boolval(b)) if !b.boolval) || matches!(&c.val, Some(Val::Ival(i)) if i.ival == 0) || matches!(&c.val, Some(Val::Sval(s)) if matches!(s.sval.to_ascii_lowercase().as_str(), "false" | "off")),
        _ => false,
    }
}

/// `CreateStmt` becomes `CREATE`; good enough for a message.
fn verb_of(n: &NodeEnum) -> String {
    let dbg = format!("{n:?}");
    let name = dbg.split('(').next().unwrap_or("").trim_end_matches("Stmt");
    // `CreateStmt` -> `CREATE`, `AlterTableStmt` -> `ALTER`, `DropStmt` -> `DROP`.
    let mut word = String::new();
    for (i, c) in name.chars().enumerate() {
        if i > 0 && c.is_uppercase() {
            break;
        }
        word.push(c.to_ascii_uppercase());
    }
    if word.is_empty() { "STATEMENT".into() } else { word }
}

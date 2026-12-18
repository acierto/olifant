use crate::quote_ident;
use pg_query::NodeEnum;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Asc,
    Desc,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SelectError {
    #[error("the filter must be a single expression, such as: total > 100")]
    NotAnExpression,
    #[error("the filter is not valid SQL: {0}")]
    Syntax(String),
}

/// Check that `filter` is one boolean expression and nothing else, so it
/// cannot smuggle in a second statement. The server still checks names and types.
pub fn validate_filter(filter: &str) -> Result<(), SelectError> {
    let probe = format!("select 1 where ({filter}\n)");
    let parsed = pg_query::parse(&probe, pg_query::ParserOptions::default()).map_err(|e| SelectError::Syntax(e.to_string()))?;
    let stmts = &parsed.protobuf.stmts;
    let ok = stmts.len() == 1
        && matches!(
            stmts[0].stmt.as_ref().and_then(|s| s.node.as_ref()),
            Some(NodeEnum::SelectStmt(s)) if s.where_clause.is_some() && s.from_clause.is_empty() && s.target_list.len() == 1
        );
    if ok { Ok(()) } else { Err(SelectError::NotAnExpression) }
}

/// The query that reads a table for the grid: every column, an optional filter
/// and an optional sort by column names. Names are quoted; the filter is validated.
pub fn select_sql(
    schema: &str,
    table: &str,
    filter: Option<&str>,
    order: &[(String, Order)],
) -> Result<String, SelectError> {
    let mut sql = format!("select * from {}.{}", quote_ident(schema), quote_ident(table));
    if let Some(f) = filter.map(str::trim).filter(|f| !f.is_empty()) {
        validate_filter(f)?;
        sql.push_str(&format!(" where ({f}\n)"));
    }
    if !order.is_empty() {
        let parts: Vec<String> = order
            .iter()
            .map(|(c, o)| format!("{} {}", quote_ident(c), if *o == Order::Asc { "asc nulls last" } else { "desc nulls first" }))
            .collect();
        sql.push_str(&format!(" order by {}", parts.join(", ")));
    }
    Ok(sql)
}

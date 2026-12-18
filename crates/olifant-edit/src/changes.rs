use crate::{TableModel, quote_ident, quote_literal};
use std::collections::BTreeMap;

/// Identifies a loaded row in the grid. The UI picks the numbers; the change
/// set only keeps them apart.
pub type RowRef = u64;

/// What a cell is set to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewValue {
    Null,
    /// The column's default.
    Default,
    /// The value in Postgres' text form; the server converts it to the column's type.
    Text(String),
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum EditError {
    #[error("{0}")]
    ReadOnly(String),
    #[error("column \"{column}\" is {reason}")]
    ColumnNotEditable { column: String, reason: &'static str },
    #[error("column \"{0}\" cannot be NULL")]
    NullInNotNull(String),
    #[error("the new row has no values; give it at least one")]
    EmptyInsert,
    #[error("column number {0} does not exist")]
    NoSuchColumn(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Update,
    Insert,
    Delete,
}

/// One statement to run: parameterised SQL, its parameters, and a preview with values filled in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    pub kind: Kind,
    /// The grid row this belongs to; for an insert, the number of the new row.
    pub row: RowRef,
    /// `$n` parameters are text; each is cast to the column type inside the SQL.
    pub sql: String,
    pub params: Vec<Option<String>>,
    /// Same statement for people to read. Never executed.
    pub preview: String,
    /// Names of the columns the statement returns, in order, as text, for the read-back.
    pub returning: Vec<String>,
}

#[derive(Debug, Clone, Default)]
struct RowEdit {
    /// The row as loaded, in text form, aligned with the model's columns.
    original: Vec<Option<String>>,
    cells: BTreeMap<usize, NewValue>,
}

#[derive(Debug, Clone, Default)]
pub struct ChangeSet {
    edits: BTreeMap<RowRef, RowEdit>,
    deletes: BTreeMap<RowRef, Vec<Option<String>>>,
    inserts: Vec<BTreeMap<usize, NewValue>>,
}

impl ChangeSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.edits.is_empty() && self.deletes.is_empty() && self.inserts.is_empty()
    }

    /// Rows with pending changes, new rows and deletions, for the badge on the Submit button.
    pub fn counts(&self) -> (usize, usize, usize) {
        (self.edits.len(), self.inserts.len(), self.deletes.len())
    }

    pub fn is_deleted(&self, row: RowRef) -> bool {
        self.deletes.contains_key(&row)
    }

    /// The pending value of a cell, when it was edited.
    pub fn cell(&self, row: RowRef, col: usize) -> Option<&NewValue> {
        self.edits.get(&row).and_then(|e| e.cells.get(&col))
    }

    pub fn inserted_cell(&self, new_row: usize, col: usize) -> Option<&NewValue> {
        self.inserts.get(new_row).and_then(|r| r.get(&col))
    }

    pub fn insert_count(&self) -> usize {
        self.inserts.len()
    }

    /// Set a cell of a loaded row. Setting it back to its loaded value removes the edit.
    pub fn edit(&mut self, model: &TableModel, row: RowRef, original: &[Option<String>], col: usize, value: NewValue) -> Result<(), EditError> {
        model.read_only.as_ref().map_or(Ok(()), |r| Err(EditError::ReadOnly(r.clone())))?;
        let meta = model.columns.get(col).ok_or(EditError::NoSuchColumn(col))?;
        if let Some(reason) = meta.read_only_reason() {
            return Err(EditError::ColumnNotEditable { column: meta.name.clone(), reason });
        }
        if value == NewValue::Null && meta.not_null {
            return Err(EditError::NullInNotNull(meta.name.clone()));
        }
        let unchanged = match (&value, original.get(col)) {
            (NewValue::Null, Some(None)) => true,
            (NewValue::Text(t), Some(Some(o))) => t == o,
            _ => false,
        };
        let e = self.edits.entry(row).or_insert_with(|| RowEdit { original: original.to_vec(), cells: BTreeMap::new() });
        if unchanged {
            e.cells.remove(&col);
        } else {
            e.cells.insert(col, value);
        }
        if e.cells.is_empty() {
            self.edits.remove(&row);
        }
        Ok(())
    }

    /// Add an empty new row; returns its number among the new rows.
    pub fn add_row(&mut self, model: &TableModel) -> Result<usize, EditError> {
        model.read_only.as_ref().map_or(Ok(()), |r| Err(EditError::ReadOnly(r.clone())))?;
        self.inserts.push(BTreeMap::new());
        Ok(self.inserts.len() - 1)
    }

    pub fn set_new_cell(&mut self, model: &TableModel, new_row: usize, col: usize, value: NewValue) -> Result<(), EditError> {
        let meta = model.columns.get(col).ok_or(EditError::NoSuchColumn(col))?;
        if let Some(reason) = meta.read_only_reason() {
            return Err(EditError::ColumnNotEditable { column: meta.name.clone(), reason });
        }
        if value == NewValue::Null && meta.not_null {
            return Err(EditError::NullInNotNull(meta.name.clone()));
        }
        if let Some(r) = self.inserts.get_mut(new_row) {
            r.insert(col, value);
        }
        Ok(())
    }

    pub fn remove_new_row(&mut self, new_row: usize) {
        if new_row < self.inserts.len() {
            self.inserts.remove(new_row);
        }
    }

    /// Mark a loaded row for deletion; its pending edits are dropped.
    pub fn delete(&mut self, model: &TableModel, row: RowRef, original: &[Option<String>]) -> Result<(), EditError> {
        model.read_only.as_ref().map_or(Ok(()), |r| Err(EditError::ReadOnly(r.clone())))?;
        self.edits.remove(&row);
        self.deletes.insert(row, original.to_vec());
        Ok(())
    }

    pub fn undelete(&mut self, row: RowRef) {
        self.deletes.remove(&row);
    }

    pub fn revert_cell(&mut self, row: RowRef, col: usize) {
        if let Some(e) = self.edits.get_mut(&row) {
            e.cells.remove(&col);
            if e.cells.is_empty() {
                self.edits.remove(&row);
            }
        }
    }

    pub fn revert_row(&mut self, row: RowRef) {
        self.edits.remove(&row);
        self.deletes.remove(&row);
    }

    pub fn revert_all(&mut self) {
        *self = ChangeSet::default();
    }

    /// The statements a submit will run: deletes, then updates, then inserts.
    pub fn statements(&self, model: &TableModel) -> Result<Vec<Statement>, EditError> {
        model.read_only.as_ref().map_or(Ok(()), |r| Err(EditError::ReadOnly(r.clone())))?;
        let mut out = vec![];
        for (row, orig) in &self.deletes {
            out.push(self.delete_stmt(model, *row, orig));
        }
        for (row, edit) in &self.edits {
            out.push(self.update_stmt(model, *row, edit));
        }
        for (i, cells) in self.inserts.iter().enumerate() {
            out.push(self.insert_stmt(model, i as RowRef, cells)?);
        }
        Ok(out)
    }

    fn returning(model: &TableModel) -> Vec<String> {
        model.columns.iter().map(|c| c.name.clone()).collect()
    }

    fn returning_sql(model: &TableModel) -> String {
        model.columns.iter().map(|c| format!("{}::text", quote_ident(&c.name))).collect::<Vec<_>>().join(", ")
    }

    /// `WHERE` for a row: key columns by value, plus (for updates) the original
    /// values of the edited columns, which catches a row someone else changed.
    fn where_clause(model: &TableModel, orig: &[Option<String>], edited: &[usize], b: &mut Builder) {
        b.raw(" where ");
        let mut first = true;
        let mut and = |b: &mut Builder| {
            if !first {
                b.raw(" and ");
            }
            first = false;
        };
        for &k in &model.key {
            and(b);
            let col = &model.columns[k];
            match orig.get(k).cloned().flatten() {
                Some(v) => {
                    b.raw(&format!("{} = ", quote_ident(&col.name)));
                    b.param(Some(v), &col.type_name);
                }
                None => b.raw(&format!("{} is null", quote_ident(&col.name))),
            }
        }
        for &c in edited {
            if model.key.contains(&c) {
                continue; // already matched on its original value
            }
            and(b);
            let col = &model.columns[c];
            let v = orig.get(c).cloned().flatten();
            if col.has_equality {
                b.raw(&format!("{} is not distinct from ", quote_ident(&col.name)));
                b.param(v, &col.type_name);
            } else {
                b.raw(&format!("{}::text is not distinct from ", quote_ident(&col.name)));
                b.param_text(v);
            }
        }
    }

    fn delete_stmt(&self, model: &TableModel, row: RowRef, orig: &[Option<String>]) -> Statement {
        let mut b = Builder::default();
        b.raw(&format!("delete from {}", model.qualified()));
        Self::where_clause(model, orig, &[], &mut b);
        b.raw(&format!(" returning {}", Self::returning_sql(model)));
        b.finish(Kind::Delete, row, vec![])
    }

    fn update_stmt(&self, model: &TableModel, row: RowRef, edit: &RowEdit) -> Statement {
        let mut b = Builder::default();
        b.raw(&format!("update {} set ", model.qualified()));
        let mut first = true;
        for (&c, v) in &edit.cells {
            if !first {
                b.raw(", ");
            }
            first = false;
            let col = &model.columns[c];
            b.raw(&format!("{} = ", quote_ident(&col.name)));
            b.value(v, &col.type_name);
        }
        let edited: Vec<usize> = edit.cells.keys().copied().collect();
        Self::where_clause(model, &edit.original, &edited, &mut b);
        b.raw(&format!(" returning {}", Self::returning_sql(model)));
        b.finish(Kind::Update, row, Self::returning(model))
    }

    fn insert_stmt(&self, model: &TableModel, row: RowRef, cells: &BTreeMap<usize, NewValue>) -> Result<Statement, EditError> {
        if cells.is_empty() {
            return Err(EditError::EmptyInsert);
        }
        let mut b = Builder::default();
        b.raw(&format!("insert into {} (", model.qualified()));
        let names: Vec<String> = cells.keys().map(|&c| quote_ident(&model.columns[c].name)).collect();
        b.raw(&names.join(", "));
        b.raw(") values (");
        let mut first = true;
        for (&c, v) in cells {
            if !first {
                b.raw(", ");
            }
            first = false;
            b.value(v, &model.columns[c].type_name);
        }
        b.raw(&format!(") returning {}", Self::returning_sql(model)));
        Ok(b.finish(Kind::Insert, row, Self::returning(model)))
    }
}

/// Builds the executable SQL and its human-readable preview side by side.
#[derive(Default)]
struct Builder {
    sql: String,
    preview: String,
    params: Vec<Option<String>>,
}

impl Builder {
    fn raw(&mut self, s: &str) {
        self.sql.push_str(s);
        self.preview.push_str(s);
    }

    /// A value cast to `ty`, passed as a text parameter.
    fn param(&mut self, v: Option<String>, ty: &str) {
        let n = self.params.len() + 1;
        self.sql.push_str(&format!("(${n}::text)::{ty}"));
        self.preview.push_str(&match &v {
            Some(t) => format!("{}::{ty}", quote_literal(t)),
            None => "null".to_string(),
        });
        self.params.push(v);
    }

    /// A text value compared as text.
    fn param_text(&mut self, v: Option<String>) {
        let n = self.params.len() + 1;
        self.sql.push_str(&format!("${n}::text"));
        self.preview.push_str(&match &v {
            Some(t) => quote_literal(t),
            None => "null".to_string(),
        });
        self.params.push(v);
    }

    fn value(&mut self, v: &NewValue, ty: &str) {
        match v {
            NewValue::Null => self.param(None, ty),
            NewValue::Default => self.raw("default"),
            NewValue::Text(t) => self.param(Some(t.clone()), ty),
        }
    }

    fn finish(self, kind: Kind, row: RowRef, returning: Vec<String>) -> Statement {
        Statement { kind, row, sql: self.sql, params: self.params, preview: self.preview, returning }
    }
}

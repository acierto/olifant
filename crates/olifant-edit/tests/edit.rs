use olifant_edit::*;

fn col(n: i16, name: &str, ty: &str) -> ColumnMeta {
    ColumnMeta { attnum: n, name: name.into(), type_name: ty.into(), not_null: false, has_default: false, identity: None, generated: None, has_equality: true }
}

fn idx(name: &str, primary: bool, cols: &[(i16, &str, bool)]) -> IndexInfo {
    IndexInfo { name: name.into(), primary, partial: false, has_expressions: false, columns: cols.iter().map(|(n, c, nn)| (*n, c.to_string(), *nn)).collect() }
}

fn model() -> TableModel {
    let mut id = col(1, "id", "integer");
    id.not_null = true;
    let mut generated_col = col(4, "total", "numeric");
    generated_col.generated = Some('s');
    let cols = vec![id, col(2, "name", "text"), col(3, "note", "text"), generated_col];
    let key = choose_key(&[idx("t_pkey", true, &[(1, "id", true)])]);
    TableModel::new("public", "t", 1, cols, &key)
}

fn row(id: &str, name: &str) -> Vec<Option<String>> {
    vec![Some(id.into()), Some(name.into()), None, Some("0".into())]
}

#[test]
fn key_prefers_primary_then_the_smallest_not_null_unique_index() {
    let pk = idx("pk", true, &[(1, "a", true), (2, "b", true)]);
    let u = idx("u", false, &[(3, "c", true)]);
    assert!(matches!(choose_key(&[u.clone(), pk]), KeyChoice::Key { index, .. } if index == "pk"));
    assert!(matches!(choose_key(std::slice::from_ref(&u)), KeyChoice::Key { index, .. } if index == "u"));
    // A nullable unique index does not identify a row (NULLs are distinct).
    assert_eq!(choose_key(&[idx("n", false, &[(3, "c", false)])]), KeyChoice::None);
    let mut partial = u.clone();
    partial.partial = true;
    assert_eq!(choose_key(&[partial]), KeyChoice::None);
    let mut expr = u;
    expr.has_expressions = true;
    assert_eq!(choose_key(&[expr]), KeyChoice::None);
    assert_eq!(choose_key(&[]), KeyChoice::None);
}

#[test]
fn a_table_without_a_key_is_read_only_until_the_user_opts_in() {
    let m = TableModel::new("public", "t", 1, vec![col(1, "a", "int")], &KeyChoice::None);
    assert!(!m.is_editable());
    assert!(m.read_only.as_ref().unwrap().contains("no primary key"));
    let mut cs = ChangeSet::new();
    assert!(matches!(cs.edit(&m, 1, &[Some("1".into())], 0, NewValue::Text("2".into())), Err(EditError::ReadOnly(_))));
    let m = m.with_match_all();
    assert!(m.is_editable() && m.match_all);
    cs.edit(&m, 1, &[Some("1".into())], 0, NewValue::Text("2".into())).unwrap();
    let s = &cs.statements(&m).unwrap()[0];
    assert!(s.sql.contains("\"a\" = ($2::text)::int"), "{}", s.sql);
}

#[test]
fn update_sets_only_edited_columns_and_matches_on_key_and_original() {
    let m = model();
    let mut cs = ChangeSet::new();
    cs.edit(&m, 7, &row("5", "old"), 1, NewValue::Text("new".into())).unwrap();
    let st = cs.statements(&m).unwrap();
    assert_eq!(st.len(), 1);
    let s = &st[0];
    assert_eq!(s.kind, Kind::Update);
    assert_eq!(
        s.sql,
        "update \"public\".\"t\" set \"name\" = ($1::text)::text where \"id\" = ($2::text)::integer and \"name\" is not distinct from ($3::text)::text returning \"id\"::text, \"name\"::text, \"note\"::text, \"total\"::text"
    );
    assert_eq!(s.params, vec![Some("new".into()), Some("5".into()), Some("old".into())]);
    assert!(s.preview.contains("'new'::text") && s.preview.contains("'5'::integer"));
}

#[test]
fn nulls_and_defaults_are_expressed_not_stringified() {
    let m = model();
    let mut cs = ChangeSet::new();
    cs.edit(&m, 1, &row("5", "old"), 1, NewValue::Null).unwrap();
    cs.edit(&m, 1, &row("5", "old"), 2, NewValue::Default).unwrap();
    let s = &cs.statements(&m).unwrap()[0];
    assert!(s.sql.contains("\"name\" = ($1::text)::text, \"note\" = default"), "{}", s.sql);
    assert_eq!(s.params[0], None, "NULL is a NULL parameter, not the word null");
    // The original `note` was NULL: matched with `is not distinct from`, so NULL = NULL holds.
    assert!(s.sql.contains("is not distinct from"));
}

#[test]
fn empty_string_and_the_word_null_stay_text() {
    let m = model();
    let mut cs = ChangeSet::new();
    cs.edit(&m, 1, &row("5", "x"), 1, NewValue::Text(String::new())).unwrap();
    cs.edit(&m, 2, &row("6", "x"), 1, NewValue::Text("NULL".into())).unwrap();
    let st = cs.statements(&m).unwrap();
    assert_eq!(st[0].params[0], Some(String::new()));
    assert_eq!(st[1].params[0], Some("NULL".into()));
}

#[test]
fn editing_back_to_the_original_removes_the_edit() {
    let m = model();
    let mut cs = ChangeSet::new();
    let orig = row("5", "old");
    cs.edit(&m, 1, &orig, 1, NewValue::Text("new".into())).unwrap();
    assert!(!cs.is_empty());
    cs.edit(&m, 1, &orig, 1, NewValue::Text("old".into())).unwrap();
    assert!(cs.is_empty());
    cs.edit(&m, 1, &orig, 2, NewValue::Null).unwrap();
    assert!(cs.is_empty(), "NULL over NULL is no change");
}

#[test]
fn editing_a_key_column_matches_on_the_old_key() {
    let m = model();
    let mut cs = ChangeSet::new();
    cs.edit(&m, 1, &row("5", "x"), 0, NewValue::Text("9".into())).unwrap();
    let s = &cs.statements(&m).unwrap()[0];
    assert_eq!(s.sql.matches("\"id\" =").count(), 2, "set and where: {}", s.sql);
    assert_eq!(s.params, vec![Some("9".into()), Some("5".into())]);
}

#[test]
fn types_without_equality_are_compared_as_text() {
    let mut m = model();
    m.columns[2] = ColumnMeta { has_equality: false, type_name: "json".into(), ..col(3, "note", "json") };
    let mut cs = ChangeSet::new();
    let mut orig = row("5", "x");
    orig[2] = Some("{\"a\": 1}".into());
    cs.edit(&m, 1, &orig, 2, NewValue::Text("{}".into())).unwrap();
    let s = &cs.statements(&m).unwrap()[0];
    assert!(s.sql.contains("\"note\"::text is not distinct from $3::text"), "{}", s.sql);
}

#[test]
fn delete_matches_on_the_key_only() {
    let m = model();
    let mut cs = ChangeSet::new();
    cs.edit(&m, 1, &row("5", "x"), 1, NewValue::Text("y".into())).unwrap();
    cs.delete(&m, 1, &row("5", "x")).unwrap();
    let st = cs.statements(&m).unwrap();
    assert_eq!(st.len(), 1, "deleting a row drops its pending edits");
    assert_eq!(st[0].kind, Kind::Delete);
    assert_eq!(st[0].sql, "delete from \"public\".\"t\" where \"id\" = ($1::text)::integer returning \"id\"::text, \"name\"::text, \"note\"::text, \"total\"::text");
    cs.undelete(1);
    assert!(cs.is_empty());
}

#[test]
fn insert_lists_only_the_cells_the_user_filled() {
    let m = model();
    let mut cs = ChangeSet::new();
    let n = cs.add_row(&m).unwrap();
    assert!(matches!(cs.statements(&m), Err(EditError::EmptyInsert)));
    cs.set_new_cell(&m, n, 0, NewValue::Text("10".into())).unwrap();
    cs.set_new_cell(&m, n, 1, NewValue::Default).unwrap();
    let s = &cs.statements(&m).unwrap()[0];
    assert_eq!(s.kind, Kind::Insert);
    assert!(s.sql.starts_with("insert into \"public\".\"t\" (\"id\", \"name\") values (($1::text)::integer, default) returning"), "{}", s.sql);
    assert_eq!(s.params, vec![Some("10".into())]);
}

#[test]
fn statements_run_deletes_then_updates_then_inserts() {
    let m = model();
    let mut cs = ChangeSet::new();
    let n = cs.add_row(&m).unwrap();
    cs.set_new_cell(&m, n, 0, NewValue::Text("1".into())).unwrap();
    cs.edit(&m, 2, &row("2", "a"), 1, NewValue::Text("b".into())).unwrap();
    cs.delete(&m, 3, &row("3", "c")).unwrap();
    let kinds: Vec<Kind> = cs.statements(&m).unwrap().iter().map(|s| s.kind).collect();
    assert_eq!(kinds, vec![Kind::Delete, Kind::Update, Kind::Insert]);
    assert_eq!(cs.counts(), (1, 1, 1));
}

#[test]
fn generated_and_always_identity_columns_refuse_values() {
    let mut m = model();
    let mut cs = ChangeSet::new();
    assert!(matches!(cs.edit(&m, 1, &row("1", "a"), 3, NewValue::Text("1".into())), Err(EditError::ColumnNotEditable { .. })));
    m.columns[0].identity = Some('a');
    assert!(matches!(cs.edit(&m, 1, &row("1", "a"), 0, NewValue::Text("2".into())), Err(EditError::ColumnNotEditable { .. })));
    m.columns[0].identity = Some('d');
    assert!(cs.edit(&m, 1, &row("1", "a"), 0, NewValue::Text("2".into())).is_ok(), "BY DEFAULT identity accepts values");
}

#[test]
fn null_in_a_not_null_column_is_refused_before_submit() {
    let m = model();
    let mut cs = ChangeSet::new();
    assert_eq!(cs.edit(&m, 1, &row("1", "a"), 0, NewValue::Null), Err(EditError::NullInNotNull("id".into())));
}

#[test]
fn identifiers_are_quoted_and_values_never_appear_in_sql() {
    let cols = vec![col(1, "we\"ird col", "text")];
    let key = KeyChoice::Key { index: "k".into(), columns: vec![(1, "we\"ird col".into())] };
    let m = TableModel::new("my schema", "T;drop table x", 1, cols, &key);
    let mut cs = ChangeSet::new();
    cs.edit(&m, 1, &[Some("a".into())], 0, NewValue::Text("'; drop table x; --".into())).unwrap();
    let s = &cs.statements(&m).unwrap()[0];
    assert!(s.sql.contains("\"my schema\".\"T;drop table x\"") && s.sql.contains("\"we\"\"ird col\""), "{}", s.sql);
    assert!(!s.sql.contains("drop table x; --"), "values travel as parameters");
    assert!(s.preview.contains("'''; drop table x; --'"), "the preview escapes: {}", s.preview);
}

#[test]
fn editing_a_query_result_needs_one_table_and_its_key() {
    let key = KeyChoice::Key { index: "pk".into(), columns: vec![(1, "id".into())] };
    let c = |n: &str, t: Option<u32>, i: Option<i16>| ResultColumn { name: n.into(), table_oid: t, column_id: i };
    assert_eq!(result_editability(&[c("id", Some(9), Some(1)), c("n", Some(9), Some(2))], &key), Ok((9, vec![1, 2])));
    assert!(result_editability(&[c("n", Some(9), Some(2))], &key).unwrap_err().contains("key column \"id\""));
    assert!(result_editability(&[c("id", Some(9), Some(1)), c("x", None, None)], &key).unwrap_err().contains("computed"));
    assert!(result_editability(&[c("id", Some(9), Some(1)), c("y", Some(8), Some(1))], &key).unwrap_err().contains("more than one table"));
    assert!(result_editability(&[c("id", Some(9), Some(1))], &KeyChoice::None).unwrap_err().contains("no key"));
}

#[test]
fn table_query_quotes_names_and_validates_the_filter() {
    assert_eq!(select_sql("s", "t", None, &[]).unwrap(), "select * from \"s\".\"t\"");
    let q = select_sql("s", "t", Some("total > 100 and name like 'a%'"), &[("name".into(), Order::Desc), ("id".into(), Order::Asc)]).unwrap();
    assert_eq!(q, "select * from \"s\".\"t\" where (total > 100 and name like 'a%'\n) order by \"name\" desc nulls first, \"id\" asc nulls last");
    assert_eq!(select_sql("s", "t", Some("   "), &[]).unwrap(), "select * from \"s\".\"t\"");
    // The filter cannot end the expression and add a statement or a clause.
    for bad in ["1=1); drop table t; --", "true) union select 1 where (true", "1=1 order by 1", "1 = 1 limit 0", "(select 1)) , (select 2"] {
        assert!(validate_filter(bad).is_err(), "{bad}");
    }
    assert!(validate_filter("a = 1 -- trailing comment").is_ok(), "a trailing comment is fine: the closing paren is on its own line");
    assert!(validate_filter("a in (select b from u)").is_ok());
}

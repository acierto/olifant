use olifant_app::view::link::cmp_values;
use olifant_engine::value::Value;
use std::cmp::Ordering::*;

#[test]
fn numbers_sort_by_value_not_text() {
    assert_eq!(cmp_values(Some(&Value::Int(9)), Some(&Value::Int(10))), Less);
    assert_eq!(cmp_values(Some(&Value::Numeric("2.5".into())), Some(&Value::Int(2))), Greater);
}

#[test]
fn text_ignores_case_and_nulls_go_last() {
    assert_eq!(cmp_values(Some(&Value::Text("apple".into())), Some(&Value::Text("Banana".into()))), Less);
    assert_eq!(cmp_values(Some(&Value::Null), Some(&Value::Int(1))), Greater);
    assert_eq!(cmp_values(Some(&Value::Int(1)), Some(&Value::Null)), Less);
}

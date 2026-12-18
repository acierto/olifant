use olifant_plan::*;

fn load(name: &str) -> String {
    std::fs::read_to_string(format!("{}/tests/plans/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn saved_plans_from_postgres_14_and_18_parse() {
    for v in ["14", "18"] {
        let p = parse(&load(&format!("pg{v}-analyze.json"))).unwrap();
        assert!(p.analyzed, "pg{v}");
        assert_eq!(p.root.node_type, "Sort", "pg{v}");
        assert!(p.node_count >= 4, "pg{v}: {}", p.node_count);
        assert!(p.execution_ms.is_some());
        let plain = parse(&load(&format!("pg{v}-plain.json"))).unwrap();
        assert!(!plain.analyzed);
        assert!(plain.root.actual_rows.is_none() && plain.root.self_ms.is_none());
        assert!(plain.root.total_cost > 0.0);
    }
}

#[test]
fn plan_with_relation_names_keeps_them() {
    let p = parse(&load("pg18-plain.json")).unwrap();
    let rel: Vec<_> = p.flatten().iter().filter_map(|(_, n)| n.relation.clone()).collect();
    assert_eq!(rel, vec!["user_orders"]);
}

#[test]
fn not_a_plan_is_a_clear_error() {
    assert!(matches!(parse("{"), Err(PlanError::Json(_))));
    assert!(matches!(parse("[]"), Err(PlanError::Shape(_))));
    assert!(matches!(parse("{\"x\":1}"), Err(PlanError::Shape(_))));
}

fn node(t: &str, time: f64, loops: f64, rows: f64, plan_rows: f64, extra: &str, kids: &str) -> String {
    format!(
        r#"{{"Node Type":"{t}","Startup Cost":0,"Total Cost":10,"Plan Rows":{plan_rows},"Actual Total Time":{time},"Actual Rows":{rows},"Actual Loops":{loops},"Shared Hit Blocks":5,"Shared Read Blocks":2 {extra} {kids}}}"#
    )
}

fn wrap(root: &str) -> String {
    format!(r#"[{{"Plan":{root},"Planning Time":0.1,"Execution Time":100.0}}]"#)
}

#[test]
fn self_time_multiplies_loops_and_subtracts_children() {
    // Root 100 ms x1. Child "Nested" 40 ms x2 = 80 ms, with its own child 10 ms x3 = 30 ms.
    let leaf = node("Index Scan", 10.0, 3.0, 1.0, 1.0, "", "");
    let mid = node("Nested Loop", 40.0, 2.0, 1.0, 1.0, "", &format!(r#","Plans":[{leaf}]"#));
    let root = node("Gather", 100.0, 1.0, 1.0, 1.0, "", &format!(r#","Plans":[{mid}]"#));
    let p = parse(&wrap(&root)).unwrap();
    let nodes = p.flatten();
    let by = |t: &str| nodes.iter().find(|(_, n)| n.node_type == t).unwrap().1;
    assert_eq!(by("Index Scan").self_ms, Some(30.0));
    assert_eq!(by("Nested Loop").self_ms, Some(50.0)); // 80 - 30
    assert_eq!(by("Gather").self_ms, Some(20.0)); // 100 - 80
    assert!((by("Nested Loop").share.unwrap() - 0.5).abs() < 1e-9);
    assert!((by("Index Scan").share.unwrap() - 0.3).abs() < 1e-9);
}

#[test]
fn self_time_never_goes_negative() {
    let kid = node("Seq Scan", 60.0, 1.0, 1.0, 1.0, "", "");
    let root = node("Limit", 50.0, 1.0, 1.0, 1.0, "", &format!(r#","Plans":[{kid}]"#));
    let p = parse(&wrap(&root)).unwrap();
    assert_eq!(p.root.self_ms, Some(0.0));
}

#[test]
fn buffers_are_summed() {
    let p = parse(&wrap(&node("Seq Scan", 1.0, 1.0, 1.0, 1.0, "", ""))).unwrap();
    assert_eq!(p.root.buffers_hit, Some(5.0));
    assert_eq!(p.root.buffers_read, Some(2.0));
}

#[test]
fn bad_estimate_is_flagged_both_directions() {
    let under = parse(&wrap(&node("Seq Scan", 1.0, 1.0, 5000.0, 10.0, "", ""))).unwrap();
    assert!(matches!(under.root.warnings[..], [Warning::BadEstimate { .. }]));
    assert_eq!(under.root.estimate_factor, Some(500.0));
    let over = parse(&wrap(&node("Seq Scan", 1.0, 1.0, 10.0, 5000.0, "", ""))).unwrap();
    assert!(matches!(over.root.warnings[..], [Warning::BadEstimate { .. }]));
    // Exactly ten times off is not flagged; 5 vs 1 is fine.
    let ten = parse(&wrap(&node("Seq Scan", 1.0, 1.0, 100.0, 10.0, "", ""))).unwrap();
    assert!(ten.root.warnings.is_empty());
    let ok = parse(&wrap(&node("Seq Scan", 1.0, 1.0, 5.0, 1.0, "", ""))).unwrap();
    assert!(ok.root.warnings.is_empty());
}

#[test]
fn zero_rows_do_not_divide_by_zero() {
    let p = parse(&wrap(&node("Seq Scan", 1.0, 1.0, 0.0, 0.0, "", ""))).unwrap();
    assert_eq!(p.root.estimate_factor, Some(1.0));
    assert!(p.root.warnings.is_empty());
}

#[test]
fn seq_scan_that_discards_most_rows_is_flagged() {
    let bad = node("Seq Scan", 5.0, 1.0, 10.0, 10.0, r#","Rows Removed by Filter":99990"#, "");
    let p = parse(&wrap(&bad)).unwrap();
    assert!(p.root.warnings.iter().any(|w| matches!(w, Warning::SeqScanDiscardsRows { .. })));
    // Keeps most rows: no warning.
    let fine = node("Seq Scan", 5.0, 1.0, 90000.0, 90000.0, r#","Rows Removed by Filter":10000"#, "");
    assert!(parse(&wrap(&fine)).unwrap().root.warnings.is_empty());
    // Removes few rows in absolute terms: no warning.
    let small = node("Seq Scan", 5.0, 1.0, 1.0, 1.0, r#","Rows Removed by Filter":50"#, "");
    assert!(parse(&wrap(&small)).unwrap().root.warnings.is_empty());
    // An index scan is never flagged this way.
    let idx = node("Index Scan", 5.0, 1.0, 10.0, 10.0, r#","Rows Removed by Filter":99990"#, "");
    assert!(parse(&wrap(&idx)).unwrap().root.warnings.is_empty());
}

#[test]
fn spills_are_flagged() {
    let sort = node("Sort", 5.0, 1.0, 1.0, 1.0, r#","Sort Space Type":"Disk","Sort Method":"external merge""#, "");
    assert!(matches!(parse(&wrap(&sort)).unwrap().root.warnings[..], [Warning::SpilledToDisk { .. }]));
    let mem = node("Sort", 5.0, 1.0, 1.0, 1.0, r#","Sort Space Type":"Memory""#, "");
    assert!(parse(&wrap(&mem)).unwrap().root.warnings.is_empty());
    let hash = node("Hash", 5.0, 1.0, 1.0, 1.0, r#","Hash Batches":8"#, "");
    assert!(matches!(parse(&wrap(&hash)).unwrap().root.warnings[..], [Warning::SpilledToDisk { .. }]));
    let agg = node("Aggregate", 5.0, 1.0, 1.0, 1.0, r#","Disk Usage":1024"#, "");
    assert!(matches!(parse(&wrap(&agg)).unwrap().root.warnings[..], [Warning::SpilledToDisk { .. }]));
}

#[test]
fn nested_loop_with_many_inner_loops_is_flagged() {
    let outer = node("Seq Scan", 1.0, 1.0, 20000.0, 20000.0, "", "");
    let inner = node("Index Scan", 0.01, 20000.0, 1.0, 1.0, "", "");
    let nl = node("Nested Loop", 300.0, 1.0, 20000.0, 20000.0, "", &format!(r#","Plans":[{outer},{inner}]"#));
    let p = parse(&wrap(&nl)).unwrap();
    assert!(p.root.warnings.iter().any(|w| matches!(w, Warning::HighLoopCount { loops } if *loops == 20000.0)));
    let few = node("Index Scan", 0.01, 50.0, 1.0, 1.0, "", "");
    let nl2 = node("Nested Loop", 3.0, 1.0, 50.0, 50.0, "", &format!(r#","Plans":[{outer},{few}]"#));
    assert!(parse(&wrap(&nl2)).unwrap().root.warnings.is_empty());
}

#[test]
fn raw_properties_are_kept_for_the_detail_view() {
    let n = node("Sort", 1.0, 1.0, 1.0, 1.0, r#","Sort Key":["a","b DESC"]"#, "");
    let p = parse(&wrap(&n)).unwrap();
    let key = p.root.properties.iter().find(|(k, _)| k == "Sort Key").unwrap();
    assert_eq!(key.1, "a, b DESC");
}

#[test]
fn flatten_is_pre_order_with_depth() {
    let l = node("Seq Scan", 1.0, 1.0, 1.0, 1.0, "", "");
    let r = node("Hash", 1.0, 1.0, 1.0, 1.0, "", &format!(r#","Plans":[{l}]"#));
    let root = node("Hash Join", 3.0, 1.0, 1.0, 1.0, "", &format!(r#","Plans":[{l},{r}]"#));
    let p = parse(&wrap(&root)).unwrap();
    let f: Vec<_> = p.flatten().iter().map(|(d, n)| (*d, n.node_type.as_str(), n.id)).collect();
    assert_eq!(f, vec![(0, "Hash Join", 0), (1, "Seq Scan", 1), (1, "Hash", 2), (2, "Seq Scan", 3)]);
}

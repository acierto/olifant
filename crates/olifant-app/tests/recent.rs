use olifant_app::recent::{Item, Recent};

fn item(name: &str, kind: &str, at: u64) -> Item {
    Item { profile_id: "p".into(), profile_name: "P".into(), kind: kind.into(), name: name.into(), database: "db".into(), sql: None, oid: None, obj_kind: None, at }
}

#[test]
fn newest_first_and_no_duplicates() {
    let mut r = Recent::default();
    r.push(item("a", "table", 1));
    r.push(item("b", "table", 2));
    r.push(item("a", "table", 3));
    let names: Vec<_> = r.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["a", "b"]);
    assert_eq!(r.items[0].at, 3);
}

#[test]
fn same_name_of_another_kind_is_kept_and_the_list_is_capped() {
    let mut r = Recent::default();
    r.push(item("x", "table", 1));
    r.push(item("x", "console", 2));
    assert_eq!(r.items.len(), 2);
    for i in 0..20 {
        r.push(item(&format!("t{i}"), "table", 10 + i));
    }
    assert_eq!(r.items.len(), 10);
}

#[test]
fn old_files_without_the_newer_fields_still_load() {
    let json = r#"{"versions":{},"used":{},"items":[{"profile_id":"p","profile_name":"P","kind":"console","name":"Console 1","database":"db","sql":null,"at":5}]}"#;
    let r: Recent = serde_json::from_str(json).unwrap();
    assert_eq!(r.items[0].oid, None);
}

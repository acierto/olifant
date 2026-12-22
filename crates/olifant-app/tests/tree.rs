use olifant_app::tree::*;
use olifant_catalog::*;

fn db(n: &str) -> DatabaseInfo {
    DatabaseInfo { name: n.into(), owner: "owner".into(), size_bytes: 0, encoding: "UTF8".into(), connections: 0, created_at: None, last_active: None }
}
fn schema(n: &str, system: bool) -> SchemaInfo {
    SchemaInfo { name: n.into(), owner: "o".into(), system }
}
fn obj(schema: &str, oid: u32, name: &str, kind: ObjectKind) -> Object {
    Object { oid, schema: schema.into(), name: name.into(), kind, args: None, partition_of: None, comment: None, size_bytes: None, rows_estimate: None }
}
fn labels(t: &Tree) -> Vec<String> {
    t.rows().iter().map(|r| format!("{}{}", "  ".repeat(r.depth), r.label)).collect()
}

/// A tree with databases loaded and the connected database's schemas loaded.
fn loaded() -> Tree {
    let mut t = Tree::new("fixture", "app");
    let reqs = t.initial_requests();
    assert_eq!(reqs, vec![Request::Databases { refresh: false }, Request::ServerObjects { refresh: false }, Request::Activity, Request::Schemas { db: "app".into(), refresh: false }, Request::DbExtras { db: "app".into(), refresh: false }]);
    t.set_databases(Ok(&[db("app"), db("other")]));
    t.toggle(&Tree::db_key("app"));
    t.set_schemas("app", Ok(&[schema("public", false), schema("sales", false)]));
    t
}

#[test]
fn connecting_asks_for_databases_and_server_objects() {
    let mut t = Tree::new("fixture", "app");
    assert_eq!(t.initial_requests(), vec![Request::Databases { refresh: false }, Request::ServerObjects { refresh: false }, Request::Activity, Request::Schemas { db: "app".into(), refresh: false }, Request::DbExtras { db: "app".into(), refresh: false }]);
    assert_eq!(labels(&t), ["fixture", "  Databases", "  Roles"]);
}

#[test]
fn schema_names_appear_without_objects() {
    let t = loaded();
    assert_eq!(
        labels(&t),
        ["fixture", "  Databases", "    app", "      public", "      sales", "    other", "  Roles"]
    );
}

#[test]
fn expanding_a_schema_asks_once_and_the_cache_answers_after() {
    let mut t = loaded();
    let key = Tree::schema_key("app", "sales");
    let reqs = t.toggle(&key);
    assert_eq!(reqs, vec![Request::Schema { db: "app".into(), schema: "sales".into(), refresh: false }]);
    assert_eq!(t.find(&key).unwrap().load, Load::Loading);
    t.set_schema_objects("app", "sales", Ok(&[obj("sales", 1, "orders", ObjectKind::Table)]));
    t.toggle(&key); // close
    assert!(t.toggle(&key).is_empty(), "re-expanding a loaded schema asks for nothing");
}

#[test]
fn objects_are_grouped_by_kind_with_counts() {
    let mut t = loaded();
    let key = Tree::schema_key("app", "sales");
    t.toggle(&key);
    t.set_schema_objects(
        "app",
        "sales",
        Ok(&[
            obj("sales", 1, "orders", ObjectKind::Table),
            obj("sales", 2, "customers", ObjectKind::Table),
            obj("sales", 3, "paid", ObjectKind::View),
            obj("sales", 4, "order_totals", ObjectKind::MaterializedView),
            obj("sales", 5, "seq", ObjectKind::Sequence),
            Object { args: Some("numeric".into()), ..obj("sales", 6, "add_tax", ObjectKind::Function) },
            obj("sales", 7, "status", ObjectKind::EnumType),
        ]),
    );
    let g = t.find(&format!("{key}/grp:Tables")).unwrap();
    assert_eq!(g.detail.as_deref(), Some("2"));
    let names: Vec<_> = t.find(&key).unwrap().children.iter().map(|c| c.label.clone()).collect();
    assert_eq!(names, ["Tables", "Views", "Materialized views", "Sequences", "Functions", "Types"]);
    assert_eq!(t.find(&format!("{key}/grp:Functions/obj:6")).unwrap().label, "add_tax(numeric)");
}

#[test]
fn partitions_are_nested_under_their_parent_not_listed_flat() {
    let mut t = loaded();
    let key = Tree::schema_key("app", "sales");
    t.toggle(&key);
    let mut p1 = obj("sales", 11, "events_2025", ObjectKind::Table);
    p1.partition_of = Some((10, "events".into()));
    t.set_schema_objects("app", "sales", Ok(&[obj("sales", 10, "events", ObjectKind::PartitionedTable), p1]));
    let tables = t.find(&format!("{key}/grp:Tables")).unwrap();
    assert_eq!(tables.children.len(), 1, "only the parent is listed at schema level");
    let parent = &tables.children[0];
    assert_eq!(parent.label, "events");
    assert_eq!(parent.children[0].label, "Partitions");
    assert_eq!(parent.children[0].children[0].label, "events_2025");
}

#[test]
fn table_columns_sit_under_the_table_with_types_and_key_marks() {
    let mut t = loaded();
    let skey = Tree::schema_key("app", "sales");
    t.toggle(&skey);
    t.set_schema_objects("app", "sales", Ok(&[obj("sales", 1, "orders", ObjectKind::Table)]));
    let okey = format!("{skey}/grp:Tables/obj:1");
    t.toggle(&format!("{skey}/grp:Tables"));
    let reqs = t.toggle(&okey);
    assert_eq!(reqs, vec![Request::Table { db: "app".into(), oid: 1, refresh: false }]);
    let col = |name: &str, ty: &str| Column { position: 1, name: name.into(), data_type: ty.into(), not_null: true, default: None, identity: None, generated: None, comment: None };
    let details = TableDetails {
        columns: vec![col("id", "bigint"), col("note", "text")],
        keys: vec![Key { name: "orders_pkey".into(), kind: KeyKind::Primary, definition: "PRIMARY KEY (id)".into() }],
        ..Default::default()
    };
    t.set_table_details("app", 1, Ok(&details));
    let n = t.find(&okey).unwrap();
    let cols: Vec<_> = n.children.iter().map(|c| (c.label.as_str(), c.detail.as_deref().unwrap(), c.pk)).collect();
    assert_eq!(cols, [("id", "bigint", true), ("note", "text", false)]);
    assert_eq!(t.parent_key(&n.children[0].key).as_deref(), Some(okey.as_str()));
}

#[test]
fn extensions_sit_under_each_database_and_only_when_there_are_some() {
    let mut t = loaded();
    let ext = |n: &str| ExtensionInfo { name: n.into(), version: "1.0".into(), schema: "public".into(), description: String::new() };
    t.set_db_extras("app", Ok(&DbExtras { extensions: vec![ext("plpgsql"), ext("pgcrypto")], ..Default::default() }));
    let g = t.find(&format!("{}/grp:Extensions", Tree::db_key("app"))).unwrap();
    assert_eq!(g.detail.as_deref(), Some("2"));
    assert_eq!(g.children[0].detail.as_deref(), Some("1.0"));
    t.set_db_extras("app", Ok(&DbExtras::default()));
    assert!(t.find(&format!("{}/grp:Extensions", Tree::db_key("app"))).is_none());
}

#[test]
fn empty_and_unconnected_items_say_so() {
    let mut t = loaded();
    t.toggle(&Tree::db_key("other"));
    assert!(labels(&t).iter().any(|l| l.trim() == "not connected"));
    let skey = Tree::schema_key("app", "public");
    t.toggle(&skey);
    t.set_schema_objects("app", "public", Ok(&[]));
    assert!(labels(&t).iter().any(|l| l.trim() == "empty"));
    // Connecting to the other database asks for its schemas and extensions.
    let reqs = t.connect_database("other");
    assert_eq!(reqs.len(), 2);
    assert_eq!(t.find(&Tree::db_key("other")).unwrap().detail.as_deref(), Some("connected"));
}

#[test]
fn a_failed_read_marks_only_that_node() {
    let mut t = loaded();
    let bad = Tree::schema_key("app", "sales");
    let ok = Tree::schema_key("app", "public");
    t.toggle(&bad);
    t.toggle(&ok);
    t.set_schema_objects("app", "sales", Err("permission denied for schema sales".into()));
    t.set_schema_objects("app", "public", Ok(&[obj("public", 9, "t", ObjectKind::Table)]));
    assert_eq!(t.find(&bad).unwrap().load, Load::Failed("permission denied for schema sales".into()));
    assert_eq!(t.find(&ok).unwrap().load, Load::Loaded);
    assert_eq!(t.find(&ok).unwrap().children.len(), 1);
}

#[test]
fn a_database_that_fails_to_open_shows_the_error_on_its_node() {
    let mut t = loaded();
    let k = Tree::db_key("other");
    assert_eq!(t.connect_database("other").len(), 2);
    t.set_schemas("other", Err("permission denied for database other".into()));
    assert!(matches!(&t.find(&k).unwrap().load, Load::Failed(m) if m.contains("permission denied")));
    assert_eq!(t.find(&Tree::db_key("app")).unwrap().load, Load::Loaded);
    // Refresh retries.
    assert_eq!(t.refresh(&k), vec![Request::Schemas { db: "other".into(), refresh: true }, Request::DbExtras { db: "other".into(), refresh: true }]);
}

#[test]
fn refresh_keeps_open_state_and_picks_up_new_objects() {
    let mut t = loaded();
    let skey = Tree::schema_key("app", "sales");
    t.toggle(&skey);
    t.set_schema_objects("app", "sales", Ok(&[obj("sales", 1, "orders", ObjectKind::Table)]));
    t.toggle(&format!("{skey}/grp:Tables"));
    assert_eq!(t.refresh(&skey), vec![Request::Schema { db: "app".into(), schema: "sales".into(), refresh: true }]);
    t.set_schema_objects("app", "sales", Ok(&[obj("sales", 1, "orders", ObjectKind::Table), obj("sales", 2, "new_table", ObjectKind::Table)]));
    let g = t.find(&format!("{skey}/grp:Tables")).unwrap();
    assert!(g.expanded, "open groups stay open");
    assert_eq!(g.children.len(), 2);
}

#[test]
fn roles_load_with_the_server_objects() {
    let mut t = Tree::new("fixture", "app");
    t.initial_requests();
    t.set_server_objects(Ok(&ServerObjects {
        roles: vec![
            RoleInfo { name: "app".into(), can_login: true, superuser: true, create_db: true, member_of: vec![] },
            RoleInfo { name: "ro".into(), can_login: false, superuser: false, create_db: false, member_of: vec![] },
        ],
    }));
    assert_eq!(t.find("server/Roles").unwrap().children.len(), 2);
    assert_eq!(t.find("server/Roles").unwrap().detail.as_deref(), Some("2"));
}

#[test]
fn system_schema_toggle_rereads_schema_names_of_loaded_databases() {
    let mut t = loaded();
    let reqs = t.set_show_system(true);
    assert_eq!(reqs, vec![Request::Schemas { db: "app".into(), refresh: false }]);
    assert!(t.show_system);
    t.set_schemas("app", Ok(&[schema("information_schema", true), schema("public", false), schema("sales", false)]));
    let l = labels(&t);
    assert!(l.iter().any(|x| x.trim() == "information_schema"));
    t.set_show_system(false);
    t.set_schemas("app", Ok(&[schema("public", false), schema("sales", false)]));
    assert!(!labels(&t).iter().any(|x| x.trim() == "information_schema"));
}

#[test]
fn keyboard_navigation_walks_the_tree() {
    let mut t = loaded();
    t.move_down();
    assert_eq!(t.selected.as_deref(), Some("server"));
    t.move_down(); // Databases
    t.move_down(); // app
    assert_eq!(t.selected.as_deref(), Some(Tree::db_key("app").as_str()));
    t.key_right(); // already open: step into first child
    assert_eq!(t.selected.as_deref(), Some(Tree::schema_key("app", "public").as_str()));
    let reqs = t.key_right(); // open schema: asks for it
    assert_eq!(reqs.len(), 1);
    t.key_left(); // close
    assert!(!t.find(&Tree::schema_key("app", "public")).unwrap().expanded);
    t.key_left(); // step out to parent
    assert_eq!(t.selected.as_deref(), Some(Tree::db_key("app").as_str()));
    t.key_left(); // close db
    assert!(!t.find(&Tree::db_key("app")).unwrap().expanded);
    t.move_up();
    assert_eq!(t.selected.as_deref(), Some("server/Databases"));
    let before = t.find("server/Databases").unwrap().expanded;
    t.toggle("server/Databases");
    assert_ne!(t.find("server/Databases").unwrap().expanded, before);
}

#[test]
fn moving_past_the_ends_stays_put() {
    let mut t = Tree::new("s", "app");
    t.move_up();
    assert_eq!(t.selected.as_deref(), Some("server"));
    for _ in 0..20 {
        t.move_down();
    }
    assert_eq!(t.selected.as_deref(), Some("server/Roles"));
}

#[test]
fn reveal_opens_every_ancestor_and_selects_the_object() {
    let mut t = loaded();
    let skey = Tree::schema_key("app", "sales");
    t.toggle(&skey);
    let mut part = obj("sales", 11, "events_2025", ObjectKind::Table);
    part.partition_of = Some((10, "events".into()));
    t.set_schema_objects("app", "sales", Ok(&[obj("sales", 10, "events", ObjectKind::PartitionedTable), part]));
    t.toggle(&skey); // close the schema: everything below is hidden
    assert!(t.reveal_object("app", 11), "a partition can be revealed");
    let rows = t.rows();
    let sel = rows.iter().find(|r| Some(&r.key) == t.selected.as_ref()).expect("selected row is visible");
    assert_eq!(sel.label, "events_2025");
    assert!(!t.reveal_object("app", 999), "unknown objects are not found");
    assert!(!t.reveal_object("other", 11), "oids are per database");
}

#[test]
fn a_database_can_be_disconnected_and_reconnected() {
    let mut t = loaded();
    let k = Tree::db_key("other");
    t.connect_database("other");
    t.set_schemas("other", Ok(&[]));
    assert!(t.is_connected("other"));
    // Disconnect: the node goes back to "not connected" and forgets what it had read.
    assert!(t.disconnect_database("other"));
    assert!(!t.is_connected("other"));
    let n = t.find(&k).unwrap();
    assert!(n.detail.is_none() && n.children.is_empty() && !n.expanded);
    assert_eq!(n.load, Load::Idle);
    // Reconnect opens it again and asks for fresh schemas.
    assert_eq!(t.reconnect_database("other").len(), 2);
    assert!(t.is_connected("other"));
    // The profile's own database cannot be disconnected, but can be re-read.
    assert!(!t.disconnect_database("app"));
    assert!(t.is_connected("app"));
    assert_eq!(t.reconnect_database("app"), vec![Request::Schemas { db: "app".into(), refresh: true }, Request::DbExtras { db: "app".into(), refresh: true }]);
}

//! The schema tree as plain data: what is shown, what is loading, what failed,
//! and which catalog read a click needs. No UI toolkit here, so it is tested
//! without a window.

use olifant_catalog::{DatabaseInfo, Object, ObjectKind, SchemaInfo, ServerObjects, TableDetails};

/// A catalog read the tree needs the engine to perform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Databases { refresh: bool },
    ServerObjects { refresh: bool },
    Schemas { db: String, refresh: bool },
    Schema { db: String, schema: String, refresh: bool },
    Table { db: String, oid: u32, refresh: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GroupKind {
    Databases,
    Roles,
    Extensions,
    Tables,
    Views,
    MaterializedViews,
    ForeignTables,
    Sequences,
    Functions,
    Procedures,
    Types,
    Columns,
    Keys,
    Indexes,
    Constraints,
    Triggers,
    Policies,
    Partitions,
}

impl GroupKind {
    pub fn label(self) -> &'static str {
        match self {
            GroupKind::Databases => "Databases",
            GroupKind::Roles => "Roles",
            GroupKind::Extensions => "Extensions",
            GroupKind::Tables => "Tables",
            GroupKind::Views => "Views",
            GroupKind::MaterializedViews => "Materialized views",
            GroupKind::ForeignTables => "Foreign tables",
            GroupKind::Sequences => "Sequences",
            GroupKind::Functions => "Functions",
            GroupKind::Procedures => "Procedures",
            GroupKind::Types => "Types",
            GroupKind::Columns => "Columns",
            GroupKind::Keys => "Keys",
            GroupKind::Indexes => "Indexes",
            GroupKind::Constraints => "Constraints",
            GroupKind::Triggers => "Triggers",
            GroupKind::Policies => "Policies",
            GroupKind::Partitions => "Partitions",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Server,
    Group(GroupKind),
    Database,
    Schema,
    Object(ObjectKind),
    Leaf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Load {
    Idle,
    Loading,
    Loaded,
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct Node {
    pub key: String,
    pub label: String,
    pub detail: Option<String>,
    pub kind: NodeKind,
    pub load: Load,
    pub expanded: bool,
    pub children: Vec<Node>,
    /// Database this node belongs to, when it belongs to one.
    pub db: Option<String>,
    pub schema: Option<String>,
    pub oid: Option<u32>,
    /// Owner, size in bytes and estimated rows, for the overview pages.
    pub owner: Option<String>,
    pub size: Option<i64>,
    pub rows: Option<i64>,
}

impl Node {
    fn new(key: impl Into<String>, label: impl Into<String>, kind: NodeKind) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            detail: None,
            kind,
            load: Load::Idle,
            expanded: false,
            children: Vec::new(),
            db: None,
            schema: None,
            oid: None,
            owner: None,
            size: None,
            rows: None,
        }
    }

    /// Whether a click can open this node.
    fn expandable(&self) -> bool {
        match self.kind {
            NodeKind::Leaf => false,
            NodeKind::Object(k) => k.has_details(),
            _ => true,
        }
    }
}

/// One visible line of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub key: String,
    pub depth: usize,
    pub label: String,
    pub detail: Option<String>,
    pub kind: NodeKind,
    pub expandable: bool,
    pub expanded: bool,
    pub load: Load,
}

pub struct Tree {
    root: Node,
    pub selected: Option<String>,
    pub show_system: bool,
    current_db: String,
}

fn group_for(kind: ObjectKind) -> Option<GroupKind> {
    Some(match kind {
        ObjectKind::Table | ObjectKind::PartitionedTable => GroupKind::Tables,
        ObjectKind::View => GroupKind::Views,
        ObjectKind::MaterializedView => GroupKind::MaterializedViews,
        ObjectKind::ForeignTable => GroupKind::ForeignTables,
        ObjectKind::Sequence => GroupKind::Sequences,
        ObjectKind::Function => GroupKind::Functions,
        ObjectKind::Procedure => GroupKind::Procedures,
        ObjectKind::EnumType | ObjectKind::CompositeType | ObjectKind::DomainType | ObjectKind::RangeType => {
            GroupKind::Types
        }
    })
}

const SCHEMA_GROUP_ORDER: [GroupKind; 8] = [
    GroupKind::Tables,
    GroupKind::Views,
    GroupKind::MaterializedViews,
    GroupKind::ForeignTables,
    GroupKind::Sequences,
    GroupKind::Functions,
    GroupKind::Procedures,
    GroupKind::Types,
];

impl Tree {
    /// A tree for a fresh connection. Nothing is loaded yet; call
    /// [`Tree::initial_requests`] for the first reads.
    pub fn new(server_label: &str, current_db: &str) -> Self {
        let mut root = Node::new("server", server_label, NodeKind::Server);
        root.expanded = true;
        root.load = Load::Loaded;
        for g in [GroupKind::Databases, GroupKind::Roles, GroupKind::Extensions] {
            let mut n = Node::new(format!("server/{}", g.label()), g.label(), NodeKind::Group(g));
            n.expanded = g == GroupKind::Databases;
            root.children.push(n);
        }
        Tree { root, selected: None, show_system: false, current_db: current_db.to_string() }
    }

    /// On connect: the database list and the schema names of the connected
    /// database. No schema's objects are read.
    pub fn initial_requests(&mut self) -> Vec<Request> {
        let mut out = Vec::new();
        if let Some(n) = self.find_mut("server/Databases") {
            n.load = Load::Loading;
            out.push(Request::Databases { refresh: false });
        }
        // Roles and extensions feed the server overview, so load them up front.
        for key in ["server/Roles", "server/Extensions"] {
            if let Some(n) = self.find_mut(key) {
                n.load = Load::Loading;
            }
        }
        out.push(Request::ServerObjects { refresh: false });
        out
    }

    // ---- lookup -----------------------------------------------------------

    fn find_mut(&mut self, key: &str) -> Option<&mut Node> {
        fn go<'a>(n: &'a mut Node, key: &str) -> Option<&'a mut Node> {
            if n.key == key {
                return Some(n);
            }
            n.children.iter_mut().find_map(|c| go(c, key))
        }
        go(&mut self.root, key)
    }

    pub fn find(&self, key: &str) -> Option<&Node> {
        fn go<'a>(n: &'a Node, key: &str) -> Option<&'a Node> {
            if n.key == key {
                return Some(n);
            }
            n.children.iter().find_map(|c| go(c, key))
        }
        go(&self.root, key)
    }

    pub fn db_key(db: &str) -> String {
        format!("server/Databases/db:{db}")
    }
    pub fn schema_key(db: &str, schema: &str) -> String {
        format!("{}/schema:{schema}", Self::db_key(db))
    }
    fn obj_key(parent_key: &str, oid: u32) -> String {
        format!("{parent_key}/obj:{oid}")
    }

    // ---- visible rows -----------------------------------------------------

    pub fn rows(&self) -> Vec<Row> {
        fn walk(n: &Node, depth: usize, out: &mut Vec<Row>) {
            out.push(Row {
                key: n.key.clone(),
                depth,
                label: n.label.clone(),
                detail: n.detail.clone(),
                kind: n.kind,
                expandable: n.expandable(),
                expanded: n.expanded,
                load: n.load.clone(),
            });
            if n.expanded {
                for c in &n.children {
                    walk(c, depth + 1, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.root, 0, &mut out);
        out
    }

    // ---- interaction ------------------------------------------------------

    /// The read a node's first expansion needs, if any.
    fn lazy_request(&self, key: &str, refresh: bool) -> Option<Request> {
        let n = self.find(key)?;
        let db = n.db.clone().unwrap_or_else(|| self.current_db.clone());
        match n.kind {
            NodeKind::Group(GroupKind::Databases) => Some(Request::Databases { refresh }),
            NodeKind::Group(GroupKind::Roles | GroupKind::Extensions) => Some(Request::ServerObjects { refresh }),
            NodeKind::Database => Some(Request::Schemas { db, refresh }),
            NodeKind::Schema => Some(Request::Schema { db, schema: n.schema.clone()?, refresh }),
            NodeKind::Object(k) if k.has_details() => Some(Request::Table { db, oid: n.oid?, refresh }),
            _ => None,
        }
    }

    /// Open or close a node. Opening a node that was never loaded asks for it.
    pub fn toggle(&mut self, key: &str) -> Vec<Request> {
        let Some(n) = self.find(key) else { return vec![] };
        if !n.expandable() {
            return vec![];
        }
        let now_open = !n.expanded;
        let needs_load = now_open && n.load == Load::Idle;
        let req = if needs_load { self.lazy_request(key, false) } else { None };
        let n = self.find_mut(key).unwrap();
        n.expanded = now_open;
        if req.is_some() {
            n.load = Load::Loading;
        }
        req.into_iter().collect()
    }

    /// Ask for the selected node's contents without opening it, so its overview can show them.
    pub fn load_selected(&mut self) -> Vec<Request> {
        let Some(key) = self.selected.clone() else { return vec![] };
        let Some(n) = self.find(&key) else { return vec![] };
        // A database overview lists schema sizes, which need each schema's objects.
        if n.kind == NodeKind::Database && n.load == Load::Loaded {
            let pending: Vec<String> = n.children.iter().filter(|c| c.kind == NodeKind::Schema && c.load == Load::Idle).map(|c| c.key.clone()).collect();
            let mut out = vec![];
            for k in pending {
                if let Some(r) = self.lazy_request(&k, false) {
                    if let Some(c) = self.find_mut(&k) {
                        c.load = Load::Loading;
                    }
                    out.push(r);
                }
            }
            return out;
        }
        if !n.expandable() || n.load != Load::Idle {
            return vec![];
        }
        let req = self.lazy_request(&key, false);
        if req.is_some()
            && let Some(n) = self.find_mut(&key)
        {
            n.load = Load::Loading;
        }
        req.into_iter().collect()
    }

    /// Re-read a node from the server, replacing its cached contents.
    pub fn refresh(&mut self, key: &str) -> Vec<Request> {
        let Some(req) = self.lazy_request(key, true) else { return vec![] };
        if let Some(n) = self.find_mut(key) {
            n.load = Load::Loading;
        }
        vec![req]
    }

    /// Turn system schemas on or off; asks for the schema names again.
    pub fn set_show_system(&mut self, on: bool) -> Vec<Request> {
        self.show_system = on;
        let mut dbs = Vec::new();
        fn collect(n: &Node, out: &mut Vec<String>) {
            if n.kind == NodeKind::Database && n.load == Load::Loaded {
                if let Some(d) = &n.db {
                    out.push(d.clone());
                }
            }
            for c in &n.children {
                collect(c, out);
            }
        }
        collect(&self.root, &mut dbs);
        dbs.into_iter().map(|db| Request::Schemas { db, refresh: false }).collect()
    }

    /// The server row shows the connection's name; renaming changes only this label.
    pub fn set_server_label(&mut self, label: &str) {
        self.root.label = label.to_string();
    }

    pub fn select(&mut self, key: &str) {
        if self.find(key).is_some() {
            self.selected = Some(key.to_string());
        }
    }

    fn selected_index(&self, rows: &[Row]) -> Option<usize> {
        let k = self.selected.as_ref()?;
        rows.iter().position(|r| &r.key == k)
    }

    pub fn move_down(&mut self) {
        let rows = self.rows();
        let next = match self.selected_index(&rows) {
            Some(i) => (i + 1).min(rows.len() - 1),
            None => 0,
        };
        self.selected = Some(rows[next].key.clone());
    }

    pub fn move_up(&mut self) {
        let rows = self.rows();
        let next = match self.selected_index(&rows) {
            Some(i) => i.saturating_sub(1),
            None => 0,
        };
        self.selected = Some(rows[next].key.clone());
    }

    /// Right arrow: open the node, or step into its first child if already open.
    pub fn key_right(&mut self) -> Vec<Request> {
        let rows = self.rows();
        let Some(i) = self.selected_index(&rows) else { return vec![] };
        let row = &rows[i];
        if row.expandable && !row.expanded {
            return self.toggle(&row.key.clone());
        }
        if row.expanded && rows.get(i + 1).is_some_and(|n| n.depth > row.depth) {
            self.selected = Some(rows[i + 1].key.clone());
        }
        vec![]
    }

    /// Left arrow: close the node, or step out to its parent if already closed.
    pub fn key_left(&mut self) {
        let rows = self.rows();
        let Some(i) = self.selected_index(&rows) else { return };
        let row = &rows[i];
        if row.expandable && row.expanded {
            let k = row.key.clone();
            if let Some(n) = self.find_mut(&k) {
                n.expanded = false;
            }
            return;
        }
        if let Some(p) = rows[..i].iter().rev().find(|r| r.depth < row.depth) {
            self.selected = Some(p.key.clone());
        }
    }

    /// Enter: toggle the selected node.
    pub fn activate(&mut self) -> Vec<Request> {
        match self.selected.clone() {
            Some(k) => self.toggle(&k),
            None => vec![],
        }
    }

    // ---- results from the engine ------------------------------------------

    fn fail(&mut self, key: &str, msg: String) {
        if let Some(n) = self.find_mut(key) {
            n.load = Load::Failed(msg);
        }
    }

    pub fn set_databases(&mut self, result: Result<&[DatabaseInfo], String>) {
        let key = "server/Databases";
        match result {
            Err(m) => self.fail(key, m),
            Ok(list) => {
                let current = self.current_db.clone();
                let old: Vec<Node> = self.find(key).map(|n| n.children.clone()).unwrap_or_default();
                let n = self.find_mut(key).unwrap();
                n.children = list
                    .iter()
                    .map(|d| {
                        let k = Tree::db_key(&d.name);
                        // Keep what was already loaded under a database across a refresh.
                        if let Some(prev) = old.iter().find(|o| o.key == k) {
                            let mut prev = prev.clone();
                            prev.owner = Some(d.owner.clone());
                            prev.size = Some(d.size_bytes);
                            return prev;
                        }
                        let mut c = Node::new(k, d.name.clone(), NodeKind::Database);
                        c.db = Some(d.name.clone());
                        c.owner = Some(d.owner.clone());
                        c.size = Some(d.size_bytes);
                        if d.name == current {
                            c.detail = Some("connected".into());
                        }
                        c
                    })
                    .collect();
                n.load = Load::Loaded;
                n.detail = Some(list.len().to_string());
            }
        }
    }

    pub fn set_server_objects(&mut self, result: Result<&ServerObjects, String>) {
        for (g, key) in [
            (GroupKind::Roles, "server/Roles"),
            (GroupKind::Extensions, "server/Extensions"),
        ] {
            match &result {
                Err(m) => self.fail(key, m.clone()),
                Ok(so) => {
                    let n = self.find_mut(key).unwrap();
                    n.children = match g {
                        GroupKind::Roles => so
                            .roles
                            .iter()
                            .map(|r| {
                                let mut c = Node::new(format!("{key}/{}", r.name), r.name.clone(), NodeKind::Leaf);
                                let mut tags = vec![];
                                if r.superuser {
                                    tags.push("superuser");
                                }
                                if !r.can_login {
                                    tags.push("no login");
                                }
                                c.detail = (!tags.is_empty()).then(|| tags.join(", "));
                                c
                            })
                            .collect(),
                        _ => so
                            .extensions
                            .iter()
                            .map(|e| {
                                let mut c = Node::new(format!("{key}/{}", e.name), e.name.clone(), NodeKind::Leaf);
                                c.detail = Some(e.version.clone());
                                c
                            })
                            .collect(),
                    };
                    n.load = Load::Loaded;
                    n.detail = Some(n.children.len().to_string());
                }
            }
        }
    }

    pub fn set_schemas(&mut self, db: &str, result: Result<&[SchemaInfo], String>) {
        let dkey = Tree::db_key(db);
        match result {
            Err(m) => self.fail(&dkey, m),
            Ok(list) => {
                let old: Vec<Node> = self.find(&dkey).map(|n| n.children.clone()).unwrap_or_default();
                let Some(n) = self.find_mut(&dkey) else { return };
                n.children = list
                    .iter()
                    .map(|s| {
                        let k = Tree::schema_key(db, &s.name);
                        if let Some(prev) = old.iter().find(|o| o.key == k) {
                            return prev.clone();
                        }
                        let mut c = Node::new(k, s.name.clone(), NodeKind::Schema);
                        c.db = Some(db.to_string());
                        c.schema = Some(s.name.clone());
                        c.owner = Some(s.owner.clone());
                        if s.system {
                            c.detail = Some("system".into());
                        }
                        c
                    })
                    .collect();
                n.load = Load::Loaded;
            }
        }
    }

    pub fn set_schema_objects(&mut self, db: &str, schema: &str, result: Result<&[Object], String>) {
        let skey = Tree::schema_key(db, schema);
        let objs = match result {
            Err(m) => return self.fail(&skey, m),
            Ok(o) => o,
        };
        let open_before: Vec<(String, bool)> = {
            let mut v = vec![];
            fn collect(n: &Node, v: &mut Vec<(String, bool)>) {
                v.push((n.key.clone(), n.expanded));
                n.children.iter().for_each(|c| collect(c, v));
            }
            if let Some(n) = self.find(&skey) {
                collect(n, &mut v);
            }
            v
        };

        let mut groups: Vec<Node> = Vec::new();
        for g in SCHEMA_GROUP_ORDER {
            let items: Vec<&Object> = objs
                .iter()
                .filter(|o| group_for(o.kind) == Some(g) && o.partition_of.is_none())
                .collect();
            if items.is_empty() {
                continue;
            }
            let mut gn = Node::new(format!("{skey}/grp:{}", g.label()), g.label(), NodeKind::Group(g));
            gn.detail = Some(items.len().to_string());
            gn.load = Load::Loaded;
            gn.db = Some(db.to_string());
            let gkey = gn.key.clone();
            gn.children = items.iter().map(|o| self.object_node(db, &gkey, o, objs)).collect();
            groups.push(gn);
        }
        let Some(n) = self.find_mut(&skey) else { return };
        n.children = groups;
        n.load = Load::Loaded;
        // Keep open/closed state across a refresh.
        fn restore(n: &mut Node, was: &[(String, bool)]) {
            if let Some((_, e)) = was.iter().find(|(k, _)| *k == n.key) {
                n.expanded = *e;
            }
            n.children.iter_mut().for_each(|c| restore(c, was));
        }
        restore(n, &open_before);
    }

    fn object_node(&self, db: &str, parent_key: &str, o: &Object, all: &[Object]) -> Node {
        let mut n = Node::new(Tree::obj_key(parent_key, o.oid), o.display_name(), NodeKind::Object(o.kind));
        n.db = Some(db.to_string());
        n.schema = Some(o.schema.clone());
        n.oid = Some(o.oid);
        n.size = o.size_bytes;
        n.rows = o.rows_estimate;
        if matches!(o.kind, ObjectKind::PartitionedTable) {
            n.detail = Some("partitioned".into());
        } else if !matches!(o.kind, ObjectKind::Table | ObjectKind::View | ObjectKind::Function | ObjectKind::Procedure | ObjectKind::Sequence) {
            n.detail = Some(o.kind.label().into());
        }
        let parts: Vec<&Object> = all.iter().filter(|p| p.partition_of.as_ref().is_some_and(|(oid, _)| *oid == o.oid)).collect();
        if !parts.is_empty() {
            let mut pg = Node::new(format!("{}/grp:Partitions", n.key), "Partitions", NodeKind::Group(GroupKind::Partitions));
            pg.detail = Some(parts.len().to_string());
            pg.load = Load::Loaded;
            let pkey = pg.key.clone();
            pg.children = parts.iter().map(|p| self.object_node(db, &pkey, p, all)).collect();
            n.children.push(pg);
        }
        n
    }

    /// Open every ancestor of an already-loaded object and select it. Used by
    /// quick open. Returns false when the object is not in the tree.
    pub fn reveal_object(&mut self, db: &str, oid: u32) -> bool {
        match self.key_of_oid(db, oid) {
            Some(k) => {
                self.reveal(&k);
                true
            }
            None => false,
        }
    }

    pub fn set_table_details(&mut self, db: &str, oid: u32, result: Result<&TableDetails, String>) {
        let Some(key) = self.key_of_oid(db, oid) else { return };
        let d = match result {
            Err(m) => return self.fail(&key, m),
            Ok(d) => d,
        };
        let mut groups: Vec<Node> = Vec::new();
        let mut add = |g: GroupKind, leaves: Vec<(String, Option<String>)>| {
            if leaves.is_empty() {
                return;
            }
            let gkey = format!("{key}/grp:{}", g.label());
            let mut gn = Node::new(gkey.clone(), g.label(), NodeKind::Group(g));
            gn.detail = Some(leaves.len().to_string());
            gn.load = Load::Loaded;
            gn.children = leaves
                .into_iter()
                .enumerate()
                .map(|(i, (l, det))| {
                    let mut c = Node::new(format!("{gkey}/{i}"), l, NodeKind::Leaf);
                    c.detail = det;
                    c
                })
                .collect();
            groups.push(gn);
        };
        add(
            GroupKind::Columns,
            d.columns
                .iter()
                .map(|c| {
                    let mut t = c.data_type.clone();
                    if c.not_null {
                        t.push_str(" not null");
                    }
                    if c.identity.is_some() {
                        t.push_str(" identity");
                    }
                    (c.name.clone(), Some(t))
                })
                .collect(),
        );
        add(GroupKind::Keys, d.keys.iter().map(|k| (k.name.clone(), Some(k.definition.clone()))).collect());
        add(GroupKind::Indexes, d.indexes.iter().map(|i| (i.name.clone(), Some(i.definition.clone()))).collect());
        add(GroupKind::Constraints, d.constraints.iter().map(|c| (c.name.clone(), Some(c.definition.clone()))).collect());
        add(GroupKind::Triggers, d.triggers.iter().map(|t| (t.name.clone(), Some(t.definition.clone()))).collect());
        add(GroupKind::Policies, d.policies.iter().map(|p| (p.name.clone(), p.using.clone())).collect());

        let n = self.find_mut(&key).unwrap();
        // Keep the partitions group that the schema read created.
        let partitions: Vec<Node> = n.children.iter().filter(|c| c.kind == NodeKind::Group(GroupKind::Partitions)).cloned().collect();
        let old_open: Vec<(String, bool)> = n.children.iter().map(|c| (c.key.clone(), c.expanded)).collect();
        groups.extend(partitions);
        for g in &mut groups {
            if let Some((_, e)) = old_open.iter().find(|(k, _)| *k == g.key) {
                g.expanded = *e;
            }
        }
        n.children = groups;
        n.load = Load::Loaded;
    }

    fn key_of_oid(&self, db: &str, oid: u32) -> Option<String> {
        fn go(n: &Node, db: &str, oid: u32) -> Option<String> {
            if n.oid == Some(oid) && n.db.as_deref() == Some(db) && matches!(n.kind, NodeKind::Object(_)) {
                return Some(n.key.clone());
            }
            n.children.iter().find_map(|c| go(c, db, oid))
        }
        go(&self.root, db, oid)
    }

    /// Open every ancestor of `key` and select it. Walks the tree rather than
    /// splitting the key, so names containing `/` are safe.
    pub fn reveal(&mut self, key: &str) {
        fn path(n: &Node, key: &str, out: &mut Vec<String>) -> bool {
            if n.key == key {
                return true;
            }
            for c in &n.children {
                if path(c, key, out) {
                    out.push(n.key.clone());
                    return true;
                }
            }
            false
        }
        let mut ancestors = Vec::new();
        if path(&self.root, key, &mut ancestors) {
            for a in ancestors {
                if let Some(n) = self.find_mut(&a) {
                    n.expanded = true;
                }
            }
            self.select(key);
        }
    }

    /// Object-level node info for the detail pane.
    /// For a leaf in a table's index, constraint, key, trigger or policy list:
    /// the database, the table's oid, the kind of list and the item's name.
    pub fn leaf_ddl(&self, key: &str) -> Option<(String, u32, GroupKind, String)> {
        let leaf = self.find(key)?;
        if leaf.kind != NodeKind::Leaf {
            return None;
        }
        let (gkey, _) = key.rsplit_once('/')?;
        let group = self.find(gkey)?;
        let NodeKind::Group(g) = group.kind else { return None };
        let (tkey, _) = gkey.rsplit_once("/grp:")?;
        let table = self.find(tkey)?;
        Some((table.db.clone()?, table.oid?, g, leaf.label.clone()))
    }

    pub fn selected_node(&self) -> Option<&Node> {
        self.selected.as_deref().and_then(|k| self.find(k))
    }
}

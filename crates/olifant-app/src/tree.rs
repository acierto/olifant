//! The schema tree as plain data: what is shown, what is loading, what failed,
//! and which catalog read a click needs. No UI toolkit here, so it is tested
//! without a window.

use olifant_catalog::{DatabaseInfo, DbExtras, Object, ObjectKind, SchemaInfo, ServerObjects, TableDetails};
use std::collections::HashSet;

/// A catalog read the tree needs the engine to perform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Databases { refresh: bool },
    ServerObjects { refresh: bool },
    /// Connections, uptime and sessions (server overview).
    Activity,
    /// Extensions, largest tables and counts of one database.
    DbExtras { db: String, refresh: bool },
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
    Column,
    Role,
    Extension,
    /// An italic hint line such as "empty" or "not connected". Not selectable.
    Note,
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
    /// A primary-key column.
    pub pk: bool,
    /// The object's own name and argument list (functions), without schema.
    pub name: Option<String>,
    pub args: Option<String>,
    pub comment: Option<String>,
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
            pk: false,
            name: None,
            args: None,
            comment: None,
        }
    }

    /// Whether the node has a chevron.
    fn expandable(&self) -> bool {
        match self.kind {
            NodeKind::Column | NodeKind::Role | NodeKind::Extension | NodeKind::Note => false,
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
    /// A primary-key column.
    pub pk: bool,
}

/// "12 kB", "3.4 MB": the size shown next to a table in the Explorer.
pub fn short_size(b: i64) -> String {
    let b = b.max(0) as f64;
    match b {
        b if b < 1024.0 => format!("{b:.0} B"),
        b if b < 1024.0 * 1024.0 => format!("{:.0} kB", b / 1024.0),
        b if b < 1024.0 * 1024.0 * 1024.0 => format!("{:.1} MB", b / 1024.0 / 1024.0),
        b => format!("{:.1} GB", b / 1024.0 / 1024.0 / 1024.0),
    }
}

pub struct Tree {
    root: Node,
    pub selected: Option<String>,
    pub show_system: bool,
    current_db: String,
    /// Databases this window holds a connection to (the profile's own, and those the user connected).
    connected: HashSet<String>,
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
        for g in [GroupKind::Databases, GroupKind::Roles] {
            let mut n = Node::new(format!("server/{}", g.label()), g.label(), NodeKind::Group(g));
            n.expanded = g == GroupKind::Databases;
            root.children.push(n);
        }
        let connected = HashSet::from([current_db.to_string()]);
        Tree { root, selected: None, show_system: false, current_db: current_db.to_string(), connected }
    }

    /// On connect: the database and role lists, the server's live facts, and the schema
    /// names and extensions of the connected database. No schema's objects are read.
    pub fn initial_requests(&mut self) -> Vec<Request> {
        for key in ["server/Databases", "server/Roles"] {
            if let Some(n) = self.find_mut(key) {
                n.load = Load::Loading;
            }
        }
        let db = self.current_db.clone();
        if let Some(n) = self.find_mut(&Tree::db_key(&db)) {
            n.load = Load::Loading;
        }
        vec![
            Request::Databases { refresh: false },
            Request::ServerObjects { refresh: false },
            Request::Activity,
            Request::Schemas { db: db.clone(), refresh: false },
            Request::DbExtras { db, refresh: false },
        ]
    }

    pub fn current_db(&self) -> &str {
        &self.current_db
    }

    /// Whether the window holds a connection to `db`.
    pub fn is_connected(&self, db: &str) -> bool {
        self.connected.contains(db)
    }

    /// Open a connection to another database of the server (the user chose Connect).
    pub fn connect_database(&mut self, db: &str) -> Vec<Request> {
        if !self.connected.insert(db.to_string()) {
            return vec![];
        }
        let key = Tree::db_key(db);
        if let Some(n) = self.find_mut(&key) {
            n.detail = Some("connected".into());
            n.load = Load::Loading;
            n.expanded = true;
        }
        vec![Request::Schemas { db: db.to_string(), refresh: false }, Request::DbExtras { db: db.to_string(), refresh: false }]
    }

    /// Let go of the connection to `db` (the user chose Disconnect). The profile's own
    /// database stays: the server-level lists are read through it.
    pub fn disconnect_database(&mut self, db: &str) -> bool {
        if db == self.current_db || !self.connected.remove(db) {
            return false;
        }
        let key = Tree::db_key(db);
        if self.selected.as_deref().is_some_and(|s| s.starts_with(&format!("{key}/"))) {
            self.selected = Some(key.clone());
        }
        if let Some(n) = self.find_mut(&key) {
            n.detail = None;
            n.children.clear();
            n.load = Load::Idle;
            n.expanded = false;
        }
        true
    }

    /// Whether `db` is the one the connection profile names.
    pub fn is_main_database(&self, db: &str) -> bool {
        db == self.current_db
    }

    /// Open the connection to `db` again and read its schemas anew.
    pub fn reconnect_database(&mut self, db: &str) -> Vec<Request> {
        if db == self.current_db {
            let key = Tree::db_key(db);
            self.mark_loading(&key);
            return vec![Request::Schemas { db: db.to_string(), refresh: true }, Request::DbExtras { db: db.to_string(), refresh: true }];
        }
        self.disconnect_database(db);
        self.connect_database(db)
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
        fn row(n: &Node, depth: usize, label: String, kind: NodeKind) -> Row {
            Row {
                key: n.key.clone(),
                depth,
                label,
                detail: n.detail.clone(),
                kind,
                expandable: n.expandable(),
                expanded: n.expanded,
                load: n.load.clone(),
                pk: n.pk,
            }
        }
        fn walk(t: &Tree, n: &Node, depth: usize, out: &mut Vec<Row>) {
            out.push(row(n, depth, n.label.clone(), n.kind));
            if !n.expanded {
                return;
            }
            for c in &n.children {
                walk(t, c, depth + 1, out);
            }
            // A line that says why there is nothing to show.
            let note = match n.kind {
                NodeKind::Database if !t.connected.contains(n.db.as_deref().unwrap_or("")) => Some("not connected"),
                NodeKind::Schema | NodeKind::Group(_) | NodeKind::Database | NodeKind::Object(_)
                    if n.children.is_empty() && n.load == Load::Loaded =>
                {
                    Some("empty")
                }
                _ => None,
            };
            if let Some(text) = note {
                out.push(Row {
                    key: format!("{}/note", n.key),
                    depth: depth + 1,
                    label: text.into(),
                    detail: None,
                    kind: NodeKind::Note,
                    expandable: false,
                    expanded: false,
                    load: Load::Loaded,
                    pk: false,
                });
            }
        }
        let mut out = Vec::new();
        walk(self, &self.root, 0, &mut out);
        out
    }

    // ---- interaction ------------------------------------------------------

    /// The reads a node's first expansion needs.
    fn lazy_requests(&self, key: &str, refresh: bool) -> Vec<Request> {
        let Some(n) = self.find(key) else { return vec![] };
        let db = n.db.clone().unwrap_or_else(|| self.current_db.clone());
        match n.kind {
            NodeKind::Group(GroupKind::Databases) => vec![Request::Databases { refresh }],
            NodeKind::Group(GroupKind::Roles) => vec![Request::ServerObjects { refresh }],
            NodeKind::Database if self.connected.contains(&db) => {
                vec![Request::Schemas { db: db.clone(), refresh }, Request::DbExtras { db, refresh }]
            }
            NodeKind::Schema => match n.schema.clone() {
                Some(schema) => vec![Request::Schema { db, schema, refresh }],
                None => vec![],
            },
            NodeKind::Object(k) if k.has_details() => match n.oid {
                Some(oid) => vec![Request::Table { db, oid, refresh }],
                None => vec![],
            },
            _ => vec![],
        }
    }

    fn mark_loading(&mut self, key: &str) {
        if let Some(n) = self.find_mut(key) {
            n.load = Load::Loading;
        }
    }

    /// Open or close a node (chevron). Opening a node that was never loaded asks for it.
    pub fn toggle(&mut self, key: &str) -> Vec<Request> {
        let Some(n) = self.find(key) else { return vec![] };
        if !n.expandable() {
            return vec![];
        }
        if n.expanded {
            self.find_mut(key).unwrap().expanded = false;
            return vec![];
        }
        self.expand(key)
    }

    /// Make sure a node is open, loading it when it never was.
    pub fn expand(&mut self, key: &str) -> Vec<Request> {
        let Some(n) = self.find(key) else { return vec![] };
        if !n.expandable() {
            return vec![];
        }
        let reqs = if n.load == Load::Idle { self.lazy_requests(key, false) } else { vec![] };
        let n = self.find_mut(key).unwrap();
        n.expanded = true;
        if !reqs.is_empty() {
            n.load = Load::Loading;
        }
        reqs
    }

    pub fn collapse(&mut self, key: &str) {
        if let Some(n) = self.find_mut(key) {
            n.expanded = false;
        }
    }

    /// Ask for the selected node's contents without opening it, so its overview can show them.
    pub fn load_selected(&mut self) -> Vec<Request> {
        let Some(key) = self.selected.clone() else { return vec![] };
        let Some(n) = self.find(&key) else { return vec![] };
        if n.kind == NodeKind::Server {
            return vec![Request::Activity];
        }
        // A database overview lists schema sizes, which need each schema's objects.
        if n.kind == NodeKind::Database {
            let connected = self.connected.contains(n.db.as_deref().unwrap_or(""));
            if !connected {
                return vec![];
            }
            if n.load == Load::Loaded {
                let pending: Vec<String> =
                    n.children.iter().filter(|c| c.kind == NodeKind::Schema && c.load == Load::Idle).map(|c| c.key.clone()).collect();
                let mut out = vec![];
                for k in pending {
                    let r = self.lazy_requests(&k, false);
                    if !r.is_empty() {
                        self.mark_loading(&k);
                        out.extend(r);
                    }
                }
                return out;
            }
        }
        if !n.expandable() || n.load != Load::Idle {
            return vec![];
        }
        let reqs = self.lazy_requests(&key, false);
        if !reqs.is_empty() {
            self.mark_loading(&key);
        }
        reqs
    }

    /// Re-read a node from the server, replacing its cached contents.
    pub fn refresh(&mut self, key: &str) -> Vec<Request> {
        let reqs = if key == "server" {
            let mut v = vec![Request::Databases { refresh: true }, Request::ServerObjects { refresh: true }, Request::Activity];
            for db in self.connected.clone() {
                v.push(Request::Schemas { db: db.clone(), refresh: true });
                v.push(Request::DbExtras { db, refresh: true });
            }
            v
        } else {
            self.lazy_requests(key, true)
        };
        if !reqs.is_empty() {
            self.mark_loading(key);
        }
        reqs
    }

    /// Turn system schemas on or off; asks for the schema names again.
    pub fn set_show_system(&mut self, on: bool) -> Vec<Request> {
        self.show_system = on;
        self.connected.iter().map(|db| Request::Schemas { db: db.clone(), refresh: false }).collect()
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

    fn selectable(rows: &[Row], i: usize) -> bool {
        rows[i].kind != NodeKind::Note
    }

    pub fn move_down(&mut self) {
        let rows = self.rows();
        let mut next = match self.selected_index(&rows) {
            Some(i) => (i + 1).min(rows.len() - 1),
            None => 0,
        };
        while next + 1 < rows.len() && !Self::selectable(&rows, next) {
            next += 1;
        }
        self.selected = Some(rows[next].key.clone());
    }

    pub fn move_up(&mut self) {
        let rows = self.rows();
        let mut next = match self.selected_index(&rows) {
            Some(i) => i.saturating_sub(1),
            None => 0,
        };
        while next > 0 && !Self::selectable(&rows, next) {
            next -= 1;
        }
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
        if row.expanded && rows.get(i + 1).is_some_and(|n| n.depth > row.depth && n.kind != NodeKind::Note) {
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
            self.collapse(&k);
            return;
        }
        if let Some(p) = rows[..i].iter().rev().find(|r| r.depth < row.depth) {
            self.selected = Some(p.key.clone());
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
                let connected = self.connected.clone();
                let old: Vec<Node> = self.find(key).map(|n| n.children.clone()).unwrap_or_default();
                let n = self.find_mut(key).unwrap();
                n.children = list
                    .iter()
                    .map(|d| {
                        let k = Tree::db_key(&d.name);
                        // Keep what was already loaded under a database across a refresh.
                        let mut c = match old.iter().find(|o| o.key == k) {
                            Some(prev) => prev.clone(),
                            None => {
                                let mut c = Node::new(k, d.name.clone(), NodeKind::Database);
                                c.db = Some(d.name.clone());
                                c
                            }
                        };
                        c.owner = Some(d.owner.clone());
                        c.size = Some(d.size_bytes);
                        c.detail = connected.contains(&d.name).then(|| "connected".to_string());
                        c
                    })
                    .collect();
                n.load = Load::Loaded;
                n.detail = Some(list.len().to_string());
            }
        }
    }

    pub fn set_server_objects(&mut self, result: Result<&ServerObjects, String>) {
        let key = "server/Roles";
        match result {
            Err(m) => self.fail(key, m),
            Ok(so) => {
                let n = self.find_mut(key).unwrap();
                n.children = so
                    .roles
                    .iter()
                    .map(|r| {
                        let mut c = Node::new(format!("{key}/{}", r.name), r.name.clone(), NodeKind::Role);
                        c.owner = None;
                        c
                    })
                    .collect();
                n.load = Load::Loaded;
                n.detail = Some(n.children.len().to_string());
            }
        }
    }

    /// Extensions of a database: the group sits after the schemas, only when there are any.
    pub fn set_db_extras(&mut self, db: &str, result: Result<&DbExtras, String>) {
        let dkey = Tree::db_key(db);
        let Ok(x) = result else { return };
        let gkey = format!("{dkey}/grp:Extensions");
        let Some(n) = self.find_mut(&dkey) else { return };
        let was_open = n.children.iter().find(|c| c.key == gkey).map(|c| c.expanded).unwrap_or(false);
        n.children.retain(|c| c.key != gkey);
        if x.extensions.is_empty() {
            return;
        }
        let mut g = Node::new(gkey.clone(), "Extensions", NodeKind::Group(GroupKind::Extensions));
        g.db = Some(db.to_string());
        g.load = Load::Loaded;
        g.expanded = was_open;
        g.detail = Some(x.extensions.len().to_string());
        g.children = x
            .extensions
            .iter()
            .map(|e| {
                let mut c = Node::new(format!("{dkey}/ext:{}", e.name), e.name.clone(), NodeKind::Extension);
                c.db = Some(db.to_string());
                c.detail = Some(e.version.clone());
                c
            })
            .collect();
        n.children.push(g);
    }

    pub fn set_schemas(&mut self, db: &str, result: Result<&[SchemaInfo], String>) {
        let dkey = Tree::db_key(db);
        match result {
            Err(m) => self.fail(&dkey, m),
            Ok(list) => {
                let old: Vec<Node> = self.find(&dkey).map(|n| n.children.clone()).unwrap_or_default();
                let Some(n) = self.find_mut(&dkey) else { return };
                let mut children: Vec<Node> = list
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
                // The Extensions group follows the schemas.
                children.extend(old.into_iter().filter(|o| o.kind == NodeKind::Group(GroupKind::Extensions)));
                n.children = children;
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
            let items: Vec<&Object> = objs.iter().filter(|o| group_for(o.kind) == Some(g) && o.partition_of.is_none()).collect();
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
        n.name = Some(o.name.clone());
        n.args = o.args.clone();
        n.comment = o.comment.clone();
        n.size = o.size_bytes;
        n.rows = o.rows_estimate;
        if matches!(o.kind, ObjectKind::PartitionedTable) {
            n.detail = Some("partitioned".into());
        } else if let Some(b) = o.size_bytes.filter(|b| *b > 0) {
            n.detail = Some(short_size(b));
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

    /// Columns go straight under their table, each with its type; key columns are marked.
    pub fn set_table_details(&mut self, db: &str, oid: u32, result: Result<&TableDetails, String>) {
        let Some(key) = self.key_of_oid(db, oid) else { return };
        let d = match result {
            Err(m) => return self.fail(&key, m),
            Ok(d) => d,
        };
        let pk_cols: HashSet<String> = d
            .keys
            .iter()
            .filter(|k| k.kind == olifant_catalog::KeyKind::Primary)
            .flat_map(|k| key_columns(&k.definition))
            .collect();
        let columns: Vec<Node> = d
            .columns
            .iter()
            .map(|c| {
                let mut n = Node::new(format!("{key}/col:{}", c.name), c.name.clone(), NodeKind::Column);
                n.db = Some(db.to_string());
                n.detail = Some(c.data_type.clone());
                n.pk = pk_cols.contains(&c.name);
                n
            })
            .collect();
        let n = self.find_mut(&key).unwrap();
        // Keep the partitions group that the schema read created.
        let partitions: Vec<Node> = n.children.iter().filter(|c| c.kind == NodeKind::Group(GroupKind::Partitions)).cloned().collect();
        n.children = columns;
        n.children.extend(partitions);
        n.load = Load::Loaded;
    }

    pub fn key_of_oid(&self, db: &str, oid: u32) -> Option<String> {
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

    /// Loaded columns whose name contains `q` (case-insensitive): table key, table label, column.
    pub fn search_columns(&self, q: &str, limit: usize) -> Vec<(String, String, String)> {
        let q = q.to_lowercase();
        let mut out = vec![];
        fn go(n: &Node, q: &str, out: &mut Vec<(String, String, String)>, limit: usize) {
            if out.len() >= limit {
                return;
            }
            for c in &n.children {
                if c.kind == NodeKind::Column && c.label.to_lowercase().contains(q) {
                    out.push((n.key.clone(), n.label.clone(), c.label.clone()));
                }
                go(c, q, out, limit);
            }
        }
        if !q.is_empty() {
            go(&self.root, &q, &mut out, limit);
        }
        out
    }

    /// The key of a loaded object by schema and name.
    pub fn find_object(&self, db: &str, schema: &str, name: &str) -> Option<String> {
        fn go(n: &Node, db: &str, schema: &str, name: &str) -> Option<String> {
            if matches!(n.kind, NodeKind::Object(_)) && n.db.as_deref() == Some(db) && n.schema.as_deref() == Some(schema) && n.name.as_deref() == Some(name) {
                return Some(n.key.clone());
            }
            n.children.iter().find_map(|c| go(c, db, schema, name))
        }
        go(&self.root, db, schema, name)
    }

    pub fn selected_node(&self) -> Option<&Node> {
        self.selected.as_deref().and_then(|k| self.find(k))
    }

    /// The key of the table or view a column row belongs to.
    pub fn parent_key(&self, key: &str) -> Option<String> {
        fn go(n: &Node, key: &str) -> Option<String> {
            if n.children.iter().any(|c| c.key == key) {
                return Some(n.key.clone());
            }
            n.children.iter().find_map(|c| go(c, key))
        }
        go(&self.root, key)
    }

    /// Object count inside a schema, for the Drop dialog and overview.
    pub fn object_count(&self, schema_key: &str) -> Option<usize> {
        fn count(n: &Node) -> usize {
            n.children.iter().map(|g| if matches!(g.kind, NodeKind::Group(GroupKind::Partitions)) { 0 } else { g.children.len() }).sum()
        }
        let n = self.find(schema_key)?;
        (n.load == Load::Loaded).then(|| count(n))
    }
}

/// Column names inside the parentheses of a key definition such as `PRIMARY KEY (id, org_id)`.
fn key_columns(definition: &str) -> Vec<String> {
    let Some(open) = definition.find('(') else { return vec![] };
    let Some(close) = definition.rfind(')') else { return vec![] };
    definition[open + 1..close].split(',').map(|c| c.trim().trim_matches('"').to_string()).filter(|c| !c.is_empty()).collect()
}

//! Overview pages for the server, a database and a schema
//! (spec: "Overview pages"). One layout: header, four tiles, then tables inside cards.

use super::ui::{self, Variant};
use super::*;
use crate::tree::{GroupKind, Node, NodeKind};
use olifant_catalog::ObjectKind;

pub(super) struct Col {
    label: &'static str,
    /// Fixed width; 0 shares the spare width.
    w: f32,
    right: bool,
}

pub(super) const fn col(label: &'static str, w: f32, right: bool) -> Col {
    Col { label, w, right }
}

/// One table row: cells plus the tree key a click opens and the menu acts on.
pub(super) struct TRow {
    pub key: Option<String>,
    pub cells: Vec<AnyElement>,
    /// What each cell sorts by. Empty: the table is not sortable.
    pub sort: Vec<Sk>,
}

/// A value a column sorts by: text without regard to case, or a number.
#[derive(Clone, PartialEq, PartialOrd)]
pub(super) enum Sk {
    Text(String),
    Num(i64),
}

pub(super) fn st(s: impl AsRef<str>) -> Sk {
    Sk::Text(s.as_ref().to_lowercase())
}

pub(super) fn sn(n: i64) -> Sk {
    Sk::Num(n)
}

fn walk_objects<'a>(schema: &'a Node, out: &mut Vec<&'a Node>) {
    for g in &schema.children {
        if matches!(g.kind, NodeKind::Group(_)) {
            for o in &g.children {
                if matches!(o.kind, NodeKind::Object(_)) {
                    out.push(o);
                }
            }
        }
    }
}

fn kind_text(k: ObjectKind) -> &'static str {
    match k {
        ObjectKind::PartitionedTable => "table, partitioned",
        ObjectKind::EnumType | ObjectKind::CompositeType | ObjectKind::RangeType => "type",
        ObjectKind::DomainType => "domain",
        k => k.label(),
    }
}

fn is_routine(k: ObjectKind) -> bool {
    matches!(k, ObjectKind::Function | ObjectKind::Procedure)
}

fn is_table(k: ObjectKind) -> bool {
    matches!(k, ObjectKind::Table | ObjectKind::PartitionedTable)
}

fn is_view(k: ObjectKind) -> bool {
    matches!(k, ObjectKind::View | ObjectKind::MaterializedView)
}

/// `2026-12-18 14:03 UTC`.
fn when(t: i64) -> String {
    super::console_tab::format_time(t.max(0) as u64)
}

/// "4 min ago".
fn ago(t: i64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    super::console_tab::age_text((now - t).max(0) as u64)
}

fn age(secs: i64) -> String {
    let (d, h, m) = (secs / 86400, secs % 86400 / 3600, secs % 3600 / 60);
    if d > 0 {
        format!("{d} d {h} h")
    } else if h > 0 {
        format!("{h} h {m} min")
    } else {
        format!("{m} min")
    }
}

fn kind_icon(p: &theme::Palette, k: ObjectKind) -> (&'static str, Rgba) {
    match k {
        ObjectKind::Table | ObjectKind::PartitionedTable | ObjectKind::ForeignTable => ("table", p.c_table),
        ObjectKind::View | ObjectKind::MaterializedView => ("view", p.c_view),
        ObjectKind::Sequence => ("seq", p.c_seq),
        ObjectKind::Function | ObjectKind::Procedure => ("fn", p.c_fn),
        _ => ("type", p.c_type),
    }
}

impl AppView {
    /// Name cell: kind icon, then the name at weight 500.
    fn name_cell(&self, icon: &str, color: Rgba, name: &str, extra: Option<AnyElement>) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(crate::assets::icon(icon, 14.).text_color(color))
            .child(div().min_w_0().overflow_hidden().text_ellipsis().font_weight(FontWeight::MEDIUM).whitespace_nowrap().child(name.to_string()))
            .children(extra)
            .into_any_element()
    }

    pub(super) fn text_cell(&self, t: impl Into<String>, mono: bool, color: Option<Rgba>) -> AnyElement {
        let p = self.pal;
        div()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_color(color.unwrap_or(p.t2))
            .when(mono, |d| d.font_family(theme::MONO).text_size(px(12.5)))
            .child(t.into())
            .into_any_element()
    }

    fn size_cell(&self, bytes: i64, max: i64) -> AnyElement {
        let p = self.pal;
        div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(10.))
            .child(div().w(px(64.)).flex_none().flex().justify_end().text_color(p.t2).font_family(theme::MONO).text_size(px(12.)).child(fmt_bytes(bytes)))
            .child(ui::bar(&p, if max > 0 { bytes as f32 / max as f32 } else { 0. }, 90., None))
            .into_any_element()
    }

    /// A section: title with count over a table in a card.
    pub(super) fn section(&self, title: &str, count: usize, cols: Vec<Col>, rows: Vec<TRow>, empty: &str, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        // Columns the user dragged keep their width; the first (flexible) column takes what is left.
        let tid = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            title.hash(&mut h);
            h.finish()
        };
        let widths: Vec<f32> = cols.iter().enumerate().map(|(i, c)| if c.w > 0. { self.ov_w.get(&(tid, i)).copied().unwrap_or(c.w) } else { 0. }).collect();
        let sortable = rows.first().is_some_and(|r| !r.sort.is_empty());
        let sorted_by = self.ov_sort.get(&tid).copied();
        let mut rows = rows;
        if let Some((c, asc)) = sorted_by.filter(|_| sortable) {
            rows.sort_by(|a, b| {
                let o = a.sort.get(c).and_then(|x| x.partial_cmp(b.sort.get(c)?)).unwrap_or(std::cmp::Ordering::Equal);
                if asc { o } else { o.reverse() }
            });
        }
        let mut head = div().h(px(30.)).flex().items_center().px(px(12.)).bg(p.panel).border_b_1().border_color(p.line).font_weight(FontWeight::MEDIUM);
        for (i, c) in cols.iter().enumerate() {
            let mark = match sorted_by {
                Some((sc, asc)) if sc == i && sortable => Some(if asc { "↑" } else { "↓" }),
                _ => None,
            };
            let label = div()
                .flex()
                .items_center()
                .gap(px(4.))
                .whitespace_nowrap()
                .when(c.right, |d| d.justify_end())
                .child(c.label)
                .when_some(mark, |d, m| d.child(div().text_color(p.accent).child(m)));
            let mut cell = div()
                .id((SharedString::from(format!("ovh-{title}")), i))
                .relative()
                .h_full()
                .px(px(12.))
                .flex()
                .items_center()
                .when(c.right, |d| d.justify_end())
                .child(label)
                .when(sortable, |d| {
                    d.cursor_pointer().hover(|d| d.bg(p.raised)).on_click(cx.listener(move |this, _, _, cx| {
                        let next = match this.ov_sort.get(&tid) {
                            Some((sc, true)) if *sc == i => Some((i, false)),
                            Some((sc, false)) if *sc == i => None,
                            _ => Some((i, true)),
                        };
                        match next {
                            Some(n) => this.ov_sort.insert(tid, n),
                            None => this.ov_sort.remove(&tid),
                        };
                        cx.notify();
                    }))
                });
            // A divider on the left edge of every column but the first, and its grip.
            if i > 0 {
                cell = cell.child(div().absolute().left_0().top(px(7.)).bottom(px(7.)).w(px(1.)).bg(p.line));
            }
            head = head.child(if c.w > 0. {
                cell.w(px(widths[i] + 24.)).flex_none().child(self.col_handle((SharedString::from(format!("ovg-{title}")), i), Split::OvCol(tid, i), widths[i], true, cx))
            } else {
                cell.flex_1().min_w_0()
            });
        }
        let mut body = div().flex().flex_col();
        if rows.is_empty() {
            body = body.child(div().h(px(40.)).px(px(24.)).flex().items_center().text_color(p.t3).child(empty.to_string()));
        }
        for (ix, r) in rows.into_iter().enumerate() {
            let mut row = div()
                .id((SharedString::from(format!("ovr-{title}")), ix))
                .h(px(28.))
                .flex()
                .items_center()
                .px(px(12.))
                .border_b_1()
                .border_color(p.line2)
                .hover(|d| d.bg(p.panel));
            for (i, (c, cell)) in cols.iter().zip(r.cells).enumerate() {
                let w = div().px(px(12.)).overflow_hidden().whitespace_nowrap().text_ellipsis().when(c.right, |d| d.flex().justify_end()).child(cell);
                row = row.child(if c.w > 0. { w.w(px(widths[i] + 24.)).flex_none() } else { w.flex_1().min_w_0() });
            }
            if let Some(k) = r.key {
                let (k1, k2) = (k.clone(), k);
                row = row
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| this.open_node(&k1, false, window, cx)))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| this.open_menu(&k2, ev.position, cx)));
            }
            body = body.child(row);
        }
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(ui::section_label(&p, &format!("{title} · {count}")))
            .child(ui::card(&p).child(head).child(body))
    }

    fn page_header(&self, icon: &str, color: Rgba, name: &str, pill: &str, connected: bool, facts: String, actions: Vec<AnyElement>) -> Div {
        let p = self.pal;
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(ui::badge(&p, icon, color))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child(name.to_string()))
                            .child(ui::pill_neutral(&p, pill))
                            .when(connected, |d| d.child(div().text_color(p.green).font_weight(FontWeight::MEDIUM).child("connected"))),
                    )
                    .child(div().text_color(p.t2).whitespace_nowrap().overflow_hidden().child(facts)),
            )
            .children(actions)
    }

    pub(crate) fn render_overview(&mut self, key: &str, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        
        div().size_full().bg(p.panel).child(
            div()
                .id("overview-scroll")
                .size_full()
                .overflow_y_scroll().restrict_scroll_to_axis()
                .px(px(20.))
                .py(px(18.))
                .flex()
                .flex_col()
                .gap(px(18.))
                .child(match self.overview_body(key, cx) {
                    Some(b) => b,
                    None => div().text_color(p.t3).child("This item no longer exists."),
                }),
        )
    }

    fn overview_body(&mut self, key: &str, cx: &mut Context<Self>) -> Option<Div> {
        if key == super::multi_db::SELECTION_KEY {
            return Some(self.selection_page(cx));
        }
        let Screen::Connected(c) = &self.screen else { return None };
        let n = c.tree.find(key)?.clone();
        match n.kind {
            NodeKind::Server => Some(self.server_page(&n, cx)),
            NodeKind::Database => Some(self.database_page(&n, cx)),
            NodeKind::Schema => Some(self.schema_page(&n, cx)),
            _ => None,
        }
    }

    // ---- server ---------------------------------------------------------------------

    fn server_page(&mut self, n: &Node, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let Screen::Connected(c) = &self.screen else { return div() };
        let version = c.version.split_whitespace().next().unwrap_or_default().to_string();
        let addr = match &c.profile.mode {
            olifant_connect::ConnectionMode::Direct(d) => format!("{}:{}", d.host, d.port),
            olifant_connect::ConnectionMode::CloudSql(s) => s.connection_name(),
        };
        let signed = c.activity.as_ref().map(|a| a.signed_in_as.clone()).unwrap_or_else(|| c.profile.user.clone());
        let dbs = c.databases.clone();
        let roles = c.roles.clone();
        let act = c.activity.clone();
        let current = c.tree.current_db().to_string();
        let total: i64 = dbs.iter().map(|d| d.size_bytes).sum();
        let max = dbs.iter().map(|d| d.size_bytes).max().unwrap_or(0);
        let supers = roles.iter().filter(|r| r.superuser).count();
        let conns: i64 = dbs.iter().map(|d| d.connections).sum();
        let (maxc, started) = act.as_ref().map(|a| (a.max_connections, a.started_at)).unwrap_or((0, 0));
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        let loaded = |b: bool, v: String| if b { v } else { "–".to_string() };

        let tiles = div()
            .flex()
            .gap(px(12.))
            .child(ui::tile(&p, p.c_db, "Databases", &loaded(!dbs.is_empty(), dbs.len().to_string()), &if dbs.is_empty() { String::new() } else { format!("{} in total", fmt_bytes(total)) }, None))
            .child(ui::tile(
                &p,
                p.c_schema,
                "Connections",
                &loaded(act.is_some(), format!("{conns} of {maxc}")),
                &format!("max_connections is {maxc}"),
                (maxc > 0).then_some(conns as f32 / maxc as f32),
            ))
            .child(ui::tile(&p, p.c_fn, "Uptime", &loaded(started > 0, age(now - started)), &if started > 0 { format!("since {}", super::console_tab::format_time(started as u64)) } else { String::new() }, None))
            .child(ui::tile(&p, p.c_type, "Roles", &loaded(!roles.is_empty(), roles.len().to_string()), &format!("{supers} superuser{}", if supers == 1 { "" } else { "s" }), None));

        let db_rows: Vec<TRow> = dbs
            .iter()
            .map(|d| TRow {
                key: Some(Tree::db_key(&d.name)),
                cells: vec![
                    self.name_cell("db", p.c_db, &d.name, (d.name == current).then(|| div().text_color(p.green).text_size(px(12.)).child("connected").into_any_element())),
                    self.text_cell(d.owner.clone(), false, None),
                    self.text_cell(d.encoding.clone(), false, None),
                    self.text_cell(d.created_at.map(when).unwrap_or_default(), false, None),
                    self.text_cell(d.last_active.map(ago).unwrap_or_default(), false, None),
                    self.text_cell(d.connections.to_string(), false, None),
                    self.size_cell(d.size_bytes, max),
                ],
                sort: vec![st(&d.name), st(&d.owner), st(&d.encoding), sn(d.created_at.unwrap_or(-1)), sn(d.last_active.unwrap_or(-1)), sn(d.connections), sn(d.size_bytes)],
            })
            .collect();
        let role_rows: Vec<TRow> = roles
            .iter()
            .map(|r| {
                let mut attrs = vec![];
                if r.superuser {
                    attrs.push("superuser");
                }
                if r.can_login {
                    attrs.push("login");
                }
                if r.create_db {
                    attrs.push("create db");
                }
                TRow {
                    key: Some(format!("server/Roles/{}", r.name)),
                    cells: vec![
                        self.name_cell("role", p.c_type, &r.name, None),
                        self.text_cell(attrs.join(", "), false, None),
                        self.text_cell(if r.member_of.is_empty() { "–".into() } else { r.member_of.join(", ") }, false, None),
                    ],
                    sort: vec![st(&r.name), st(attrs.join(", ")), st(r.member_of.join(", "))],
                }
            })
            .collect();
        let sessions = act.as_ref().map(|a| a.sessions.clone()).unwrap_or_default();
        let session_rows: Vec<TRow> = sessions
            .iter()
            .map(|s| TRow {
                key: None,
                cells: vec![
                    self.text_cell(s.pid.to_string(), true, Some(p.text)),
                    self.text_cell(s.user.clone(), false, None),
                    self.text_cell(s.database.clone(), false, None),
                    self.text_cell(s.state.clone(), false, Some(if s.state == "active" { p.green } else { p.t3 })),
                    self.text_cell(s.query.replace('\n', " "), true, None),
                ],
                sort: vec![sn(s.pid as i64), st(&s.user), st(&s.database), st(&s.state), st(&s.query)],
            })
            .collect();
        let new_console = ui::button(&p, "ov-console", Some("term"), "New console", Variant::Outline, false)
            .bg(p.bg)
            .on_click(cx.listener(|this, _, window, cx| this.open_console_tab(None, window, cx)))
            .into_any_element();
        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(self.page_header("server", self.conn_color(), &n.label, "server", true, format!("PostgreSQL {version} · {addr} · signed in as {signed}"), vec![new_console]))
            .child(tiles)
            .child(self.section("Databases", dbs.len(), vec![col("Name", 0., false), col("Owner", 150., false), col("Encoding", 80., false), col("Created", 160., false), col("Last active", 110., false), col("Connections", 90., true), col("Size", 170., true)], db_rows, "No databases.", cx))
            .child(self.section("Roles", roles.len(), vec![col("Name", 0., false), col("Attributes", 220., false), col("Member of", 200., false)], role_rows, "No roles.", cx))
            .child(self.section("Sessions", sessions.len(), vec![col("PID", 60., false), col("User", 110., false), col("Database", 110., false), col("State", 130., false), col("Last query", 0., false)], session_rows, "No sessions.", cx))
    }

    // ---- database -------------------------------------------------------------------

    fn database_page(&mut self, n: &Node, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let Screen::Connected(c) = &self.screen else { return div() };
        let db = n.db.clone().unwrap_or_default();
        let connected = c.tree.is_connected(&db);
        let info = c.databases.iter().find(|d| d.name == db).cloned();
        let extras = c.extras.get(&db).cloned();
        let profile_name = c.profile.name.clone();
        let size = info.as_ref().map(|d| fmt_bytes(d.size_bytes)).unwrap_or_else(|| "–".into());
        let conns = info.as_ref().map(|d| d.connections).unwrap_or(0);
        let mut facts = format!("Owner {} · {} · on {}", info.as_ref().map(|d| d.owner.as_str()).unwrap_or("–"), info.as_ref().map(|d| d.encoding.as_str()).unwrap_or("–"), profile_name);
        let (created, active) = info.as_ref().map(|d| (d.created_at, d.last_active)).unwrap_or((None, None));
        if let Some(t) = created {
            facts.push_str(&format!(" · created {}", when(t)));
        }
        if let Some(t) = active {
            facts.push_str(&format!(" · last active {}", ago(t)));
        }
        let new_console = ui::button(&p, "ov-console", Some("term"), "New console", Variant::Outline, false)
            .bg(p.bg)
            .on_click(cx.listener(|this, _, window, cx| this.open_console_tab(None, window, cx)))
            .into_any_element();
        let header = self.page_header("db", p.c_db, &db, "database", connected, facts, if connected { vec![new_console] } else { vec![] });
        if !connected {
            let dbn = db.clone();
            return div()
                .flex()
                .flex_col()
                .gap(px(18.))
                .child(header)
                .child(
                    div()
                        .flex()
                        .gap(px(12.))
                        .child(ui::tile(&p, p.c_db, "Size", &size, "Including system catalogs", None))
                        .child(ui::tile(&p, p.c_schema, "Connections", &conns.to_string(), "To this database", None)),
                )
                .child(
                    ui::banner(&p)
                        .child(div().flex_1().child(format!("Postgres needs a separate connection for each database. Connect to browse {db}.")))
                        .child(ui::button(&p, "ov-connect", None, "Connect", Variant::Primary, false).on_click(cx.listener(move |this, _, _, cx| {
                            this.run_act_connect(&dbn, cx);
                        }))),
                );
        }
        let schemas: Vec<Node> = n.children.iter().filter(|c| c.kind == NodeKind::Schema).cloned().collect();
        let mut max = 0i64;
        let mut rows = vec![];
        let mut empty = 0;
        let (mut tables_total, mut loaded_all) = (0usize, true);
        for s in &schemas {
            let mut objs = vec![];
            walk_objects(s, &mut objs);
            if s.load != Load::Loaded {
                loaded_all = false;
            }
            let stat = extras.as_ref().and_then(|x| x.schemas.iter().find(|t| t.name == s.label));
            let size: i64 = if s.load == Load::Loaded { objs.iter().filter_map(|o| o.size).sum() } else { stat.map(|t| t.size_bytes).unwrap_or(0) };
            max = max.max(size);
            if (s.load == Load::Loaded && objs.is_empty()) || (s.load != Load::Loaded && extras.is_some() && stat.is_none_or(|t| t.tables + t.views + t.routines == 0)) {
                empty += 1;
            }
            let kinds = |f: fn(ObjectKind) -> bool| objs.iter().filter(|o| matches!(o.kind, NodeKind::Object(k) if f(k))).count();
            let (t, v, r) = if s.load == Load::Loaded {
                (kinds(is_table), kinds(is_view), kinds(is_routine))
            } else {
                stat.map(|t| (t.tables as usize, t.views as usize, t.routines as usize)).unwrap_or((0, 0, 0))
            };
            tables_total += t;
            let known = s.load == Load::Loaded || extras.is_some();
            let num = |x: usize| if known { x.to_string() } else { String::new() };
            rows.push((s.clone(), t, v, r, size, known, num(t), num(v), num(r)));
        }
        let srows: Vec<TRow> = rows
            .iter()
            .map(|(s, _, _, _, size, known, t, v, r)| TRow {
                key: Some(s.key.clone()),
                cells: vec![
                    self.name_cell("schema", p.c_schema, &s.label, None),
                    self.text_cell(s.owner.clone().unwrap_or_default(), false, None),
                    self.text_cell(t.clone(), false, None),
                    self.text_cell(v.clone(), false, None),
                    self.text_cell(r.clone(), false, None),
                    if *known && *size > 0 { self.size_cell(*size, max) } else { self.text_cell("", false, None) },
                ],
                sort: vec![st(&s.label), st(s.owner.clone().unwrap_or_default()), sn(t.parse().unwrap_or(-1)), sn(v.parse().unwrap_or(-1)), sn(r.parse().unwrap_or(-1)), sn(if *known { *size } else { -1 })],
            })
            .collect();
        let largest = extras.as_ref().map(|x| x.largest.clone()).unwrap_or_default();
        let lmax = largest.iter().map(|t| t.size_bytes).max().unwrap_or(0);
        let lrows: Vec<TRow> = largest
            .iter()
            .map(|t| TRow {
                key: self.tree_key_of(&db, &t.schema, &t.name),
                cells: vec![
                    self.name_cell("table", p.c_table, &format!("{}.{}", t.schema, t.name), None),
                    self.text_cell(t.rows.to_string(), false, None),
                    self.size_cell(t.size_bytes, lmax),
                ],
                sort: vec![st(format!("{}.{}", t.schema, t.name)), sn(t.rows), sn(t.size_bytes)],
            })
            .collect();
        let exts = extras.as_ref().map(|x| x.extensions.clone()).unwrap_or_default();
        let erows: Vec<TRow> = exts
            .iter()
            .map(|e| TRow {
                key: Some(format!("{}/ext:{}", n.key, e.name)),
                cells: vec![self.name_cell("ext", p.c_seq, &e.name, None), self.text_cell(e.version.clone(), true, None), self.text_cell(e.schema.clone(), false, None), self.text_cell(e.description.clone(), false, None)],
                sort: vec![st(&e.name), st(&e.version), st(&e.schema), st(&e.description)],
            })
            .collect();
        let tiles = div()
            .flex()
            .gap(px(12.))
            .child(ui::tile(&p, p.c_db, "Size", &size, "Including system catalogs", None))
            .child(ui::tile(&p, p.c_schema, "Schemas", &schemas.len().to_string(), &if loaded_all || extras.is_some() { format!("{empty} empty") } else { String::new() }, None))
            .child(ui::tile(
                &p,
                p.c_table,
                "Tables",
                &extras.as_ref().map(|x| x.table_count.to_string()).unwrap_or_else(|| tables_total.to_string()),
                &extras.as_ref().map(|x| format!("{} rows in total", x.total_rows)).unwrap_or_default(),
                None,
            ))
            .child(ui::tile(&p, p.c_fn, "Connections", &conns.to_string(), "To this database", None));
        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(header)
            .child(tiles)
            .child(self.section("Schemas", schemas.len(), vec![col("Name", 0., false), col("Owner", 190., false), col("Tables", 60., true), col("Views", 60., true), col("Routines", 70., true), col("Size", 170., true)], srows, "No schemas.", cx))
            .child(self.section("Largest tables", largest.len(), vec![col("Name", 0., false), col("Rows", 100., true), col("Size", 170., true)], lrows, "No tables yet.", cx))
            .child(self.section("Extensions", exts.len(), vec![col("Name", 0., false), col("Version", 80., false), col("Schema", 110., false), col("What it adds", 380., false)], erows, "No extensions.", cx))
    }

    fn tree_key_of(&self, db: &str, schema: &str, name: &str) -> Option<String> {
        match &self.screen {
            Screen::Connected(c) => c.tree.find_object(db, schema, name),
            _ => None,
        }
    }

    pub(crate) fn run_act_connect(&mut self, db: &str, cx: &mut Context<Self>) {
        let reqs = match self.connected_mut() {
            Some(c) => c.tree.connect_database(db),
            None => vec![],
        };
        self.dispatch(reqs);
        self.set_status(format!("Connected to {db}"));
        cx.notify();
    }

    // ---- schema ---------------------------------------------------------------------

    fn schema_page(&mut self, n: &Node, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let Screen::Connected(c) = &self.screen else { return div() };
        let db = n.db.clone().unwrap_or_default();
        let schema = n.schema.clone().unwrap_or_default();
        let conn_name = c.profile.name.clone();
        let _ = conn_name;
        let mut objs = vec![];
        walk_objects(n, &mut objs);
        let loaded = n.load == Load::Loaded;
        let facts = format!("In database {db} · owner {}", n.owner.clone().unwrap_or_else(|| "–".into()));
        let q = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
        let here = format!("set search_path to {};\n", q(&schema));
        let console_here = ui::button(&p, "ov-console", Some("term"), "New console here", Variant::Outline, false)
            .bg(p.bg)
            .on_click(cx.listener(move |this, _, window, cx| this.open_console_tab(Some(here.clone()), window, cx)))
            .into_any_element();
        let header = self.page_header("schema", p.c_schema, &schema, "schema", false, facts, vec![console_here]);
        if loaded && objs.is_empty() {
            let sql = format!("create table {}.example (\n    id bigint generated always as identity primary key\n);\n", q(&schema));
            return div().flex().flex_col().gap(px(18.)).child(header).child(
                ui::card(&p)
                    .py(px(40.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .child(crate::assets::icon("schema", 28.).text_color(p.c_schema))
                    .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(format!("{schema} has no objects yet")))
                    .child(div().text_color(p.t2).child("Create a table, or run your migration in a console."))
                    .child(div().mt(px(6.)).child(ui::button(&p, "ov-create", None, "Create a table", Variant::Outline, false).on_click(cx.listener(move |this, _, window, cx| this.open_console_tab(Some(sql.clone()), window, cx))))),
            );
        }
        let num = |f: fn(ObjectKind) -> bool| objs.iter().filter(|o| matches!(o.kind, NodeKind::Object(k) if f(k))).count();
        let (tables, views, routines) = (num(is_table), num(is_view), num(is_routine));
        let table_rows: i64 = objs.iter().filter(|o| matches!(o.kind, NodeKind::Object(k) if is_table(k))).filter_map(|o| o.rows).sum();
        let total: i64 = objs.iter().filter_map(|o| o.size).sum();
        let v = |s: String| if loaded { s } else { "–".to_string() };
        let tiles = div()
            .flex()
            .gap(px(12.))
            .child(ui::tile(&p, p.c_table, "Tables", &v(tables.to_string()), &format!("{table_rows} rows in total"), None))
            .child(ui::tile(&p, p.c_view, "Views", &v(views.to_string()), "Including materialized", None))
            .child(ui::tile(&p, p.c_fn, "Routines", &v(routines.to_string()), "Functions and procedures", None))
            .child(ui::tile(&p, p.c_seq, "Size", &v(fmt_bytes(total)), "Tables and indexes", None));

        // Kind filter: only kinds that exist; hidden when there is a single kind.
        let kinds: [(GroupKind, &str, fn(ObjectKind) -> bool); 6] = [
            (GroupKind::Tables, "Tables", is_table),
            (GroupKind::Views, "Views", is_view),
            (GroupKind::ForeignTables, "Foreign tables", |k| k == ObjectKind::ForeignTable),
            (GroupKind::Functions, "Routines", is_routine),
            (GroupKind::Sequences, "Sequences", |k| k == ObjectKind::Sequence),
            (GroupKind::Types, "Types", |k| matches!(k, ObjectKind::EnumType | ObjectKind::CompositeType | ObjectKind::RangeType | ObjectKind::DomainType)),
        ];
        let present: Vec<(GroupKind, &str, fn(ObjectKind) -> bool, usize)> = kinds.iter().map(|(g, l, f)| (*g, *l, *f, num(*f))).filter(|(_, _, _, c)| *c > 0).collect();
        let active = self.ov_filter.clone().filter(|(k, g)| *k == n.key && present.iter().any(|x| x.0 == *g));
        let filter_fn = active.as_ref().and_then(|(_, g)| present.iter().find(|x| x.0 == *g).map(|x| x.2));
        let shown: Vec<&Node> = objs.iter().copied().filter(|o| match (filter_fn, o.kind) {
            (Some(f), NodeKind::Object(k)) => f(k),
            _ => true,
        }).collect();
        let max = shown.iter().filter_map(|o| o.size).max().unwrap_or(0);
        let rows: Vec<TRow> = shown
            .iter()
            .map(|o| {
                let NodeKind::Object(k) = o.kind else { unreachable!() };
                let (icon, color) = kind_icon(&p, k);
                let rows_txt = if is_table(k) || k == ObjectKind::MaterializedView { o.rows.map(|r| format!("~{r}")).unwrap_or_default() } else { String::new() };
                let detail = match k {
                    ObjectKind::Function | ObjectKind::Procedure => o.args.clone().map(|a| format!("({a})")).unwrap_or_default(),
                    ObjectKind::EnumType => "enum".to_string(),
                    ObjectKind::DomainType => "domain".to_string(),
                    ObjectKind::CompositeType => "composite".to_string(),
                    _ => {
                        let cols = o.children.iter().filter(|c| c.kind == NodeKind::Column).count();
                        let c = if cols > 0 { format!("{cols} columns") } else { String::new() };
                        match &o.comment {
                            Some(t) if !c.is_empty() => format!("{c} · {t}"),
                            Some(t) => t.clone(),
                            None => c,
                        }
                    }
                };
                TRow {
                    key: Some(o.key.clone()),
                    cells: vec![
                        self.name_cell(icon, color, o.name.as_deref().unwrap_or(&o.label), None),
                        self.text_cell(kind_text(k), false, None),
                        self.text_cell(rows_txt, false, None),
                        match o.size {
                            Some(s) => self.size_cell(s, max),
                            None => self.text_cell("", false, None),
                        },
                        self.text_cell(detail.clone(), false, Some(p.t3)),
                    ],
                    sort: vec![st(o.name.as_deref().unwrap_or(&o.label)), st(kind_text(k)), sn(o.rows.unwrap_or(-1)), sn(o.size.unwrap_or(-1)), st(&detail)],
                }
            })
            .collect();
        let title = match &active {
            Some((_, g)) => present.iter().find(|x| x.0 == *g).map(|x| x.1).unwrap_or("Objects"),
            None => "Objects",
        };
        let mut page = div().flex().flex_col().gap(px(18.)).child(header).child(tiles);
        if present.len() > 1 {
            let mut seg = ui::seg_track(&p);
            let key = n.key.clone();
            let all_on = active.is_none();
            let k0 = key.clone();
            seg = seg.child(ui::seg_option(&p, "ovf-all", &format!("All {}", objs.len()), all_on).on_click(cx.listener(move |this, _, _, cx| {
                let _ = &k0;
                this.ov_filter = None;
                cx.notify();
            })));
            for (i, (g, label, _, count)) in present.iter().enumerate() {
                let (g, key) = (*g, key.clone());
                let on = active.as_ref().is_some_and(|(_, ag)| *ag == g);
                seg = seg.child(ui::seg_option(&p, ("ovf", i), &format!("{label} {count}"), on).on_click(cx.listener(move |this, _, _, cx| {
                    this.ov_filter = Some((key.clone(), g));
                    cx.notify();
                })));
            }
            page = page.child(div().flex().child(seg));
        }
        page.child(self.section(title, shown.len(), vec![col("Name", 0., false), col("Kind", 130., false), col("Rows", 80., true), col("Size", 170., true), col("Details", 260., false)], rows, "Nothing here.", cx))
    }
}

impl AppView {
    /// The page for databases selected together: their statistics side by side, and the drop.
    fn selection_page(&mut self, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let names = self.multi_names();
        let Screen::Connected(c) = &self.screen else { return div() };
        let dbs: Vec<olifant_catalog::DatabaseInfo> = names.iter().filter_map(|n| c.databases.iter().find(|d| &d.name == n).cloned()).collect();
        if dbs.is_empty() {
            return div().text_color(p.t3).child("Nothing selected. Cmd-click or shift-click databases in the Explorer.");
        }
        let n = dbs.len();
        let total: i64 = dbs.iter().map(|d| d.size_bytes).sum();
        let max = dbs.iter().map(|d| d.size_bytes).max().unwrap_or(0);
        let conns: i64 = dbs.iter().map(|d| d.connections).sum();
        let oldest = dbs.iter().filter_map(|d| d.created_at).min();
        let newest = dbs.iter().filter_map(|d| d.created_at).max();
        let dash = || "–".to_string();
        let tiles = div()
            .flex()
            .gap(px(12.))
            .child(ui::tile(&p, p.c_db, "Selected", &n.to_string(), "databases", None))
            .child(ui::tile(&p, p.c_schema, "Total size", &fmt_bytes(total), "Including system catalogs", None))
            .child(ui::tile(&p, p.c_fn, "Connections", &conns.to_string(), "Open on them now", None))
            .child(ui::tile(&p, p.c_type, "Oldest", &oldest.map(ago).unwrap_or_else(dash), &newest.map(|t| format!("newest {}", ago(t))).unwrap_or_default(), None));
        let rows: Vec<TRow> = dbs
            .iter()
            .map(|d| TRow {
                key: Some(Tree::db_key(&d.name)),
                cells: vec![
                    self.name_cell("db", p.c_db, &d.name, None),
                    self.text_cell(d.owner.clone(), false, None),
                    self.text_cell(d.created_at.map(when).unwrap_or_default(), false, None),
                    self.text_cell(d.last_active.map(ago).unwrap_or_default(), false, None),
                    self.text_cell(d.connections.to_string(), false, None),
                    self.size_cell(d.size_bytes, max),
                ],
                sort: vec![st(&d.name), st(&d.owner), sn(d.created_at.unwrap_or(-1)), sn(d.last_active.unwrap_or(-1)), sn(d.connections), sn(d.size_bytes)],
            })
            .collect();
        let drop = ui::button(&p, "sel-drop", None, &format!("Drop {n} databases…"), Variant::Danger, false)
            .on_click(cx.listener(|this, _, window, cx| this.begin_drop_many(window, cx)))
            .into_any_element();
        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(self.page_header("db", p.c_db, &format!("{n} databases"), "selected", false, format!("Total {}", fmt_bytes(total)), vec![drop]))
            .child(tiles)
            .child(self.section(
                "Selected databases",
                n,
                vec![col("Name", 0., false), col("Owner", 150., false), col("Created", 160., false), col("Last active", 110., false), col("Connections", 90., true), col("Size", 170., true)],
                rows,
                "Nothing selected.",
                cx,
            ))
    }
}

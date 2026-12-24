//! The connected window: title bar, Explorer, tab area and status bar
//! (spec: "App shell", "Explorer tree"), plus opening tabs from tree clicks and menus.

use super::menus::{Act, kind_word};
use super::multi::PanelRow;
use super::tabs::{OverviewTab, TabKind};
use super::ui;
use super::*;
use crate::tree::{GroupKind, NodeKind};
use olifant_catalog::ddl::DdlTarget;
use olifant_catalog::ObjectKind;

impl AppView {
    /// After connecting: reopen the tab the start page's Jump back in asked for.
    pub(crate) fn open_server_or_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.pending_tab.take() else { return };
        match item.kind.as_str() {
            "table" => {
                let (schema, table) = item.name.split_once('.').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((String::new(), item.name.clone()));
                let kind = [ObjectKind::Table, ObjectKind::PartitionedTable, ObjectKind::View, ObjectKind::MaterializedView, ObjectKind::ForeignTable]
                    .into_iter()
                    .find(|k| Some(k.label()) == item.obj_kind.as_deref())
                    .unwrap_or(ObjectKind::Table);
                if let Some(oid) = item.oid {
                    self.open_table_tab(item.database.clone(), schema, table, oid, kind, window, cx);
                }
            }
            _ => self.open_console_tab(item.sql.clone(), window, cx),
        }
    }

    pub(crate) fn set_status(&mut self, text: impl Into<String>) {
        if let Screen::Connected(c) = &mut self.screen {
            c.status = text.into();
        }
    }

    /// The connection colour that tints the window edge and status bar.
    pub(crate) fn conn_color(&self) -> Rgba {
        let p = self.pal;
        match &self.screen {
            Screen::Connected(c) => p.conn[(c.profile.color as usize).min(11)],
            Screen::Connecting { profile, .. } | Screen::Password { profile } => p.conn[(profile.color as usize).min(11)],
            _ => p.line,
        }
    }

    // ---- opening things ----------------------------------------------------------

    /// The tree key whose tab is the active one (highlighted across the panel).
    fn active_key(&self) -> Option<String> {
        let Screen::Connected(c) = &self.screen else { return None };
        let id = c.active_tab?;
        let t = c.tabs.iter().find(|t| t.id == id)?;
        match &t.kind {
            TabKind::Overview(o) => Some(o.key.clone()),
            TabKind::Table(x) => c.tree.key_of_oid(&x.db, x.oid),
            TabKind::Ddl(d) => match &d.target {
                DdlTarget::Object { oid, .. } => c.tree.key_of_oid(&d.db, *oid),
                _ => None,
            },
            _ => None,
        }
    }

    pub(crate) fn open_overview(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let title = match &self.screen {
            Screen::Connected(c) => c.tree.find(key).map(|n| n.label.clone()),
            _ => None,
        };
        let Some(title) = title else { return };
        if let Screen::Connected(c) = &mut self.screen {
            c.tree.select(key);
        }
        let existing = self.tabs().iter().find(|t| matches!(&t.kind, TabKind::Overview(o) if o.key == key)).map(|t| t.id);
        match existing {
            Some(id) => self.activate_tab(Some(id), window, cx),
            None => {
                self.add_tab(TabKind::Overview(OverviewTab { key: key.to_string(), title }), cx);
            }
        }
        self.load_selection(cx);
    }

    /// What a menu's Open (and a row click) shows for a tree item. `ddl` asks for the DDL view.
    pub(crate) fn open_node(&mut self, key: &str, ddl: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Screen::Connected(c) = &mut self.screen else { return };
        let Some(n) = c.tree.find(key).cloned() else { return };
        c.tree.select(key);
        match n.kind {
            NodeKind::Server | NodeKind::Database | NodeKind::Schema => {
                let reqs = match self.connected_mut() {
                    Some(c) => c.tree.expand(key),
                    None => vec![],
                };
                self.dispatch(reqs);
                self.open_overview(key, window, cx);
            }
            NodeKind::Role => self.open_overview("server", window, cx),
            NodeKind::Extension => {
                if let Some(db) = n.db.clone() {
                    self.open_overview(&Tree::db_key(&db), window, cx);
                }
            }
            NodeKind::Column => {
                if let Some(parent) = self.connected_mut().and_then(|c| c.tree.parent_key(key)) {
                    self.open_node(&parent, false, window, cx);
                    self.set_table_view(&parent, super::table_tab::TableView::Structure, cx);
                }
            }
            NodeKind::Object(k) if k.has_details() => {
                let (db, schema, name, oid) = (n.db.clone().unwrap_or_default(), n.schema.clone().unwrap_or_default(), n.name.clone().unwrap_or_default(), n.oid.unwrap_or(0));
                let reqs = match self.connected_mut() {
                    Some(c) => c.tree.expand(key),
                    None => vec![],
                };
                self.dispatch(reqs);
                self.open_table_tab(db, schema, name, oid, k, window, cx);
                if ddl {
                    self.set_table_view(key, super::table_tab::TableView::Ddl, cx);
                }
            }
            NodeKind::Object(k) => {
                let (db, oid) = (n.db.clone().unwrap_or_default(), n.oid.unwrap_or(0));
                self.open_ddl_tab(n.label.clone(), db, DdlTarget::Object { oid, kind: k }, window, cx);
            }
            NodeKind::Group(_) | NodeKind::Note => {}
        }
        cx.notify();
    }

    /// A click on an Explorer row (spec "Clicking"): open its tab and expand; clicking again while
    /// its tab is active collapses it.
    pub(crate) fn click_row(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Screen::Connected(c) = &self.screen else { return };
        let Some(n) = c.tree.find(key).cloned() else { return };
        let active = self.active_key();
        match n.kind {
            NodeKind::Group(_) => {
                let reqs = self.connected_mut().map(|c| c.tree.toggle(key)).unwrap_or_default();
                if let Some(c) = self.connected_mut() {
                    c.tree.select(key);
                }
                self.dispatch(reqs);
            }
            NodeKind::Server | NodeKind::Database | NodeKind::Schema | NodeKind::Object(_) if active.as_deref() == Some(key) && n.expanded => {
                if let Some(c) = self.connected_mut() {
                    c.tree.collapse(key);
                }
            }
            _ => self.open_node(key, false, window, cx),
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// The window continues on `db` (or the same database when `None`) after the server dropped or
    /// renamed the one in use, or after a failed run left the session closed.
    pub(crate) fn reconnect_current(&mut self, db: Option<String>, cx: &mut Context<Self>) {
        let Screen::Connected(c) = &self.screen else { return };
        let mut profile = c.profile.clone();
        let password = c.password.clone();
        let old = c.session;
        if let Some(db) = db {
            profile.database = db;
        }
        self.screen = Screen::Home;
        self.handle.disconnect(old);
        self.connect_profile(profile, password, cx);
    }

    pub(crate) fn edit_open_connection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = match &self.screen {
            Screen::Connected(c) => c.profile.id.clone(),
            _ => return,
        };
        self.open_connections_dialog(Some(id), window, cx);
    }

    /// After a rename or drop: close the tabs of dropped items and relabel those of renamed ones.
    pub(crate) fn apply_admin_to_tabs(&mut self, job: &super::dialogs::AdminJob, window: &mut Window, cx: &mut Context<Self>) {
        use olifant_catalog::admin::Target;
        let Screen::Connected(c) = &self.screen else { return };
        let key = job.key.clone();
        let current = c.tree.current_db().to_string();
        let node_oid = c.tree.find(&key).and_then(|n| n.oid);
        let table_key_of = |db: &str, oid: u32| c.tree.key_of_oid(db, oid);
        let mut close: Vec<u64> = vec![];
        for t in &c.tabs {
            let hit = match (&t.kind, &job.target) {
                (TabKind::Overview(o), _) => o.key == key || o.key.starts_with(&format!("{key}/")),
                (TabKind::Table(x), Target::Relation { .. }) => Some(x.oid) == node_oid,
                (TabKind::Table(x), Target::Schema { name }) => &x.schema == name,
                (TabKind::Table(x), Target::Database { name }) => &x.db == name,
                (TabKind::Table(x), Target::Column { .. }) => table_key_of(&x.db, x.oid).is_some_and(|k| c.tree.parent_key(&key).as_deref() == Some(k.as_str())),
                (TabKind::Ddl(d), Target::Relation { .. } | Target::Routine { .. }) => matches!(&d.target, DdlTarget::Object { oid, .. } if Some(*oid) == node_oid),
                (TabKind::Ddl(d), Target::Schema { .. }) => d.db == current && c.tree.find(&key).is_none(),
                _ => false,
            };
            // A rename keeps a table's tab; its names are updated below instead of closing it.
            let keep_renamed = job.new_name.is_some() && matches!(t.kind, TabKind::Table(_)) && !matches!(job.target, Target::Column { .. });
            if hit && !keep_renamed {
                close.push(t.id);
            }
        }
        if let (Some(new), Screen::Connected(c)) = (&job.new_name, &mut self.screen) {
            for t in &mut c.tabs {
                if let TabKind::Table(x) = &mut t.kind {
                    match &job.target {
                        Target::Relation { .. } if Some(x.oid) == node_oid => x.table = new.clone(),
                        Target::Schema { name } if &x.schema == name => x.schema = new.clone(),
                        _ => {}
                    }
                }
            }
        }
        for id in close {
            self.close_tab(id, window, cx);
        }
    }

    // ---- rendering -----------------------------------------------------------------

    pub(crate) fn render_title_bar(&mut self, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let (name, db) = match &self.screen {
            Screen::Connected(c) => (c.profile.name.clone(), c.tree.current_db().to_string()),
            _ => (String::new(), String::new()),
        };
        let (production, read_only) = self.profile().map(|p| (p.production, p.read_only)).unwrap_or((false, false));
        let dot = self.conn_color();
        // The strip at the top is red on a production connection, whatever the connection colour.
        let strip = if production { p.red } else { dot };
        div()
            .flex_none()
            .flex()
            .flex_col()
            .bg(p.panel)
            .border_b_1()
            .border_color(p.line)
            .child(div().h(px(3.)).bg(strip))
            .child(
                div()
                    .h(px(41.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(crate::assets::logo(24.))
                    .child(
                        div()
                            .id("switcher")
                            .h(px(28.))
                            .px(px(9.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(p.line)
                            .bg(p.bg)
                            .cursor_pointer()
                            .hover(|d| d.bg(p.raised))
                            .child(div().size(px(8.)).rounded_full().bg(dot))
                            .child(div().font_weight(FontWeight::MEDIUM).child(name))
                            .child(div().text_color(p.t3).child(db))
                            .when(production, |d| d.child(ui::production_tag(&p)))
                            .when(read_only, |d| d.child(ui::read_only_tag(&p)))
                            .child(crate::assets::icon("chev-d", 12.).text_color(p.t3))
                            .on_click(cx.listener(|this, _, window, cx| this.open_connections_dialog(None, window, cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("search-btn")
                            .w_full()
                            .max_w(px(440.))
                            .h(px(28.))
                            .px(px(9.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(p.line)
                            .bg(p.bg)
                            .cursor_pointer()
                            .child(crate::assets::icon("search", 14.).text_color(p.t3))
                            .child(div().flex_1().text_color(p.t3).child("Search tables, columns and commands"))
                            .child(ui::kbd(&p, "⌘K"))
                            .on_click(cx.listener(|this, _, window, cx| this.open_palette(window, cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        ui::button(&p, "theme", Some(if p.dark { "sun" } else { "moon" }), if p.dark { "Light" } else { "Dark" }, ui::Variant::Ghost, false)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_theme(window, cx);
                                cx.notify();
                            })),
                    ),
            )
    }

    /// A saved connection that is not open: click to connect. A failed attempt shows a "!" with the full message.
    fn render_conn_row(&mut self, ix: usize, profile: &Profile, error: Option<String>, connecting: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.pal;
        let color = p.conn[(profile.color as usize).min(11)];
        let (p_click, p_chev) = (profile.clone(), profile.clone());
        let k_menu = format!("conn:{}", profile.id);
        let k_dots = k_menu.clone();
        let group: SharedString = format!("conn-row{ix}").into();
        let title = format!("Could not connect to {}", profile.name);
        div()
            .id(("conn", ix))
            .group(group.clone())
            .h(px(26.))
            .mx(px(8.))
            .pl(px(4.))
            .pr(px(6.))
            .rounded(px(5.))
            .flex()
            .items_center()
            .gap(px(5.))
            .cursor_pointer()
            .hover(|d| d.bg(p.raised))
            .child(
                div()
                    .id(("conn-chev", ix))
                    .w(px(14.))
                    .h_full()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(crate::assets::icon("chev-r", 12.).text_color(p.t3))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.connect_profile(p_chev.clone(), None, cx);
                    })),
            )
            .child(crate::assets::icon("server", 14.).text_color(p.t3))
            .child(div().min_w_0().overflow_hidden().whitespace_nowrap().font_weight(FontWeight::SEMIBOLD).text_color(p.t2).child(profile.name.clone()))
            .child(div().size(px(6.)).flex_none().rounded_full().bg(color))
            .child(div().flex_1())
            .when(connecting, |d| d.child(div().text_color(p.t3).text_xs().child("connecting…")))
            .when_some(error.filter(|_| !connecting), |d, m| {
                d.child(
                    div()
                        .id(("conn-err", ix))
                        .flex_none()
                        .size(px(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(crate::assets::icon("warn", 15.).text_color(p.red))
                        .tooltip(move |_, cx| ui::ErrorTip::view(p, &title, &m, cx)),
                )
            })
            .child(
                div()
                    .id(("conn-dots", ix))
                    .flex_none()
                    .size(px(22.))
                    .rounded(px(5.))
                    .flex()
                    .items_center()
                    .justify_center()
                    // Hidden, not removed: see the rows of the tree.
                    .invisible()
                    .group_hover(group, |d| d.visible())
                    .hover(|d| d.bg(p.line))
                    .child(crate::assets::icon("more", 14.).text_color(p.t2))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        let pos = ev.position();
                        this.open_menu(&k_dots, point(pos.x - px(200.), pos.y + px(12.)), cx);
                    })),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.connect_profile(p_click.clone(), None, cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    this.open_menu(&k_menu, ev.position, cx);
                }),
            )
            .into_any_element()
    }

    fn render_explorer(&mut self, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let n = self.panel_rows().len();
        let scroll = self.tree_scroll.clone();
        let head = div()
            .h(px(36.))
            .flex_none()
            .px(px(8.))
            .flex()
            .items_center()
            .child(div().pl(px(6.)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(p.t2).child("EXPLORER"))
            .child(div().flex_1())
            .child(
                ui::icon_button(&p, "refresh", "refresh", None).on_click(cx.listener(|this, _, _, cx| {
                    let reqs = this.connected_mut().map(|c| c.tree.refresh("server")).unwrap_or_default();
                    this.dispatch(reqs);
                    this.set_status("Refreshed");
                    cx.notify();
                })),
            )
            .child(ui::icon_button(&p, "new-connection", "server", None).on_click(cx.listener(|this, _, window, cx| this.open_connections_dialog(None, window, cx))))
            .child(ui::icon_button(&p, "new-console", "plus", None).on_click(cx.listener(|this, _, window, cx| this.open_console_tab(None, window, cx))));
        let list = uniform_list(
            "tree",
            n,
            cx.processor(move |this: &mut Self, range: std::ops::Range<usize>, _w, cx| {
                let p = this.pal;
                let rows = this.panel_rows();
                let act_sid = this.session_id();
                let multi = this.multi.clone();
                let active = this.active_key().or_else(|| this.connected_selected());
                let menu_key = match &this.overlay {
                    Some(Overlay::Menu(m)) => Some(m.key.clone()),
                    _ => None,
                };
                range
                    .filter_map(|ix| rows.get(ix).map(|r| (ix, r)))
                    .map(|(ix, pr)| {
                        let (owner, color, r) = match pr {
                            PanelRow::Node { owner, color, row } => (*owner, *color, row.clone()),
                            PanelRow::Conn { profile, error, connecting } => return this.render_conn_row(ix, profile, error.clone(), *connecting, cx),
                        };
                        let conn = p.conn[(color as usize).min(11)];
                        let key = r.key.clone();
                        let is_sel = act_sid == Some(owner) && active.as_deref() == Some(r.key.as_str()) && r.kind != NodeKind::Note;
                        let menu_open = menu_key.as_deref() == Some(r.key.as_str());
                        let (icon, icon_color) = match r.kind {
                            NodeKind::Server => (Some("server"), conn),
                            NodeKind::Database => (Some("db"), p.c_db),
                            NodeKind::Schema => (Some("schema"), p.c_schema),
                            NodeKind::Role => (Some("role"), p.c_type),
                            NodeKind::Extension => (Some("ext"), p.c_seq),
                            NodeKind::Column if r.pk => (Some("key"), p.c_schema),
                            NodeKind::Object(k) => match k {
                                ObjectKind::Table | ObjectKind::PartitionedTable | ObjectKind::ForeignTable => (Some("table"), p.c_table),
                                ObjectKind::View | ObjectKind::MaterializedView => (Some("view"), p.c_view),
                                ObjectKind::Sequence => (Some("seq"), p.c_seq),
                                ObjectKind::Function | ObjectKind::Procedure => (Some("fn"), p.c_fn),
                                _ => (Some("type"), p.c_type),
                            },
                            _ => (None, p.t2),
                        };
                        let is_db = r.kind == NodeKind::Database;
                        let is_note = r.kind == NodeKind::Note;
                        let is_group = matches!(r.kind, NodeKind::Group(_));
                        let is_server = r.kind == NodeKind::Server;
                        let is_col = r.kind == NodeKind::Column;
                        let label_color = match r.kind {
                            NodeKind::Group(_) => p.t2,
                            NodeKind::Note => p.t3,
                            _ => p.text,
                        };
                        let status = match &r.load {
                            Load::Loading => Some(("loading…".to_string(), p.t3)),
                            _ => None,
                        };
                        let failed = match &r.load {
                            Load::Failed(m) => Some(m.clone()),
                            _ => None,
                        };
                        let group_name: SharedString = format!("row{ix}").into();
                        let detail_color = if is_col { r.detail.as_deref().map(|t| ui::type_color(&p, t)).unwrap_or(p.t3) } else { p.t3 };
                        let hoverable = !is_note;
                        let k_menu = key.clone();
                        let k_dots = key.clone();
                        let k_click = key.clone();
                        let k_chev = key.clone();
                        div()
                            .id(ix)
                            .group(group_name.clone())
                            .relative()
                            .h(px(26.))
                            .mx(px(8.))
                            .pl(px(4. + 12. * r.depth as f32))
                            .pr(px(6.))
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .border_1()
                            .border_color(if menu_open { p.accent } else { rgba(0x00000000) })
                            .when(!is_note, |d| d.cursor_pointer())
                            .when(is_sel || (act_sid == Some(owner) && r.kind == NodeKind::Database && multi.contains(&r.key)), |d| d.bg(p.sel))
                            .when(hoverable && !is_sel, |d| d.hover(|d| d.bg(p.raised)))
                            .child(
                                div()
                                    .id(("chev", ix))
                                    .w(px(14.))
                                    .h_full()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(r.expandable, |d| {
                                        d.child(crate::assets::icon(if r.expanded { "chev-d" } else { "chev-r" }, 12.).text_color(p.t3)).on_click(cx.listener(
                                            move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.activate_session(owner, cx);
                                                let reqs = this.connected_mut().map(|c| c.tree.toggle(&k_chev)).unwrap_or_default();
                                                this.dispatch(reqs);
                                                cx.notify();
                                            },
                                        ))
                                    }),
                            )
                            .when_some(icon, |d, name| d.child(crate::assets::icon(name, 14.).text_color(icon_color)))
                            .child(match (&this.rename, r.kind) {
                                (Some(state), NodeKind::Server) if act_sid == Some(owner) => div()
                                    .w(px(190.))
                                    .flex_none()
                                    .h(px(24.))
                                    .overflow_hidden()
                                    .flex()
                                    .items_center()
                                    .px(px(4.))
                                    .rounded(px(4.))
                                    .border_1()
                                    .border_color(p.accent)
                                    .bg(p.bg)
                                    .child(Input::new(state).appearance(false).cleanable(false))
                                    .into_any_element(),
                                _ => div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_color(label_color)
                                    .when(is_note, |d| d.italic())
                                    .when(is_server, |d| d.font_weight(FontWeight::SEMIBOLD))
                                    .when(is_col, |d| d.font_family(theme::MONO).text_size(px(12.)))
                                    .child(r.label.clone())
                                    .into_any_element(),
                            })
                            .child(div().flex_1())
                            .when_some(r.detail.clone(), |d, t| {
                                d.child(
                                    div()
                                        .flex_none()
                                        .text_color(detail_color)
                                        .text_size(px(11.))
                                        .whitespace_nowrap()
                                        .when(is_col, |d| d.font_family(theme::MONO))
                                        .child(t),
                                )
                            })
                            .when_some(status, |d, (t, c)| d.child(div().text_color(c).text_xs().child(t)))
                            .when_some(failed, |d, m| {
                                let title = format!("Could not load {}", r.label);
                                d.child(
                                    div()
                                        .id(("err", ix))
                                        .flex_none()
                                        .size(px(18.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(crate::assets::icon("warn", 15.).text_color(p.red))
                                        .tooltip(move |_, cx| ui::ErrorTip::view(p, &title, &m, cx)),
                                )
                            })
                            .when(!is_note && !is_group || is_group, |d| {
                                d.child(
                                    div()
                                        .id(("dots", ix))
                                        .flex_none()
                                        .size(px(22.))
                                        .rounded(px(5.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        // Hidden, not removed: a display change between layout and paint
                                        // would draw the icon without laying it out, which aborts the app.
                                        .invisible()
                                        .group_hover(group_name.clone(), |d| d.visible())
                                        .hover(|d| d.bg(p.line))
                                        .child(crate::assets::icon("more", 14.).text_color(p.t2))
                                        .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                                            cx.stop_propagation();
                                            this.activate_session(owner, cx);
                                            let pos = ev.position();
                                            this.open_menu(&k_dots, point(pos.x - px(200.), pos.y + px(12.)), cx);
                                        })),
                                )
                            })
                            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                                if is_note {
                                    return;
                                }
                                this.activate_session(owner, cx);
                                if is_server && ev.click_count() >= 2 {
                                    this.begin_rename(window, cx);
                                    return;
                                }
                                if this.rename.is_some() {
                                    return;
                                }
                                let m = ev.modifiers();
                                if is_db && (m.shift || m.secondary(cx)) {
                                    this.multi_click(&k_click, m.shift, window, cx);
                                    return;
                                }
                                this.multi.clear();
                                this.multi_anchor = None;
                                this.click_row(&k_click, window, cx);
                            }))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                    this.activate_session(owner, cx);
                                    if !this.multi.contains(&k_menu) {
                                        this.multi.clear();
                                    }
                                    this.open_menu(&k_menu, ev.position, cx);
                                }),
                            )
                            .into_any_element()
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&scroll)
        .size_full();
        div()
            .w(px(self.tree_w))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(p.panel)
            .child(head)
            .child(div().flex_1().min_h_0().child(list))
    }

    fn render_status_bar(&self) -> Div {
        let p = self.pal;
        let Screen::Connected(c) = &self.screen else { return div() };
        let version = c.version.split_whitespace().next().unwrap_or_default().to_string();
        let addr = match &c.profile.mode {
            olifant_connect::ConnectionMode::Direct(d) => format!("{}:{}", d.host, d.port),
            olifant_connect::ConnectionMode::CloudSql(s) => s.connection_name(),
        };
        let tint = ui::mix(p.panel, self.conn_color(), 0.14);
        let production = c.profile.production;
        let (count, txn) = self.status_right();
        div()
            .h(px(26.))
            .flex_none()
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(14.))
            .bg(tint)
            .border_t_1()
            .border_color(p.line)
            .text_size(px(12.))
            .text_color(p.t2)
            // A solid red block at the left end, the full height of the bar.
            .when(production, |d| {
                d.child(
                    div()
                        .h_full()
                        .flex_none()
                        .ml(px(-12.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .bg(p.red)
                        .text_color(p.accent_fg)
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(crate::assets::icon("shield", 12.).text_color(p.accent_fg))
                        .child("Production"),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().size(px(7.)).rounded_full().bg(self.conn_color()))
                    .child(format!("PostgreSQL {version}")),
            )
            .child(div().text_color(p.t3).child(addr))
            .child(div().child(if c.status.is_empty() { "Ready".to_string() } else { c.status.clone() }))
            .child(div().flex_1())
            .when_some(count, |d, t| d.child(div().child(t)))
            .child(div().text_color(if txn.1 { p.amber } else { p.t2 }).child(txn.0))
    }

    /// The count for the current tab, and the transaction state text (true when a transaction is open).
    fn status_right(&self) -> (Option<String>, (String, bool)) {
        let Screen::Connected(c) = &self.screen else { return (None, ("Auto-commit".into(), false)) };
        let tab = c.active_tab.and_then(|id| c.tabs.iter().find(|t| t.id == id));
        let mut count = None;
        let mut txn = ("Auto-commit".to_string(), false);
        if let Some(t) = tab {
            if let Some(l) = t.link() {
                count = l.grids.get(l.active.unwrap_or(0)).map(|g| g.count_label());
                if l.txn_state() != olifant_engine::TxnState::None {
                    txn = ("Transaction open".into(), true);
                } else if l.manual {
                    txn = ("Manual commit".into(), false);
                }
            }
            if let TabKind::Overview(o) = &t.kind
                && let Some(n) = c.tree.find(&o.key)
            {
                let k = n.children.len();
                count = Some(match n.kind {
                    NodeKind::Schema => format!("{} objects", self.schema_object_total(&o.key)),
                    _ => format!("{k} nodes"),
                });
            }
        }
        (count, txn)
    }

    fn schema_object_total(&self, key: &str) -> usize {
        match &self.screen {
            Screen::Connected(c) => c.tree.object_count(key).unwrap_or(0),
            _ => 0,
        }
    }

    fn render_nothing_open(&self, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        div()
            .size_full()
            .bg(p.panel)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child("Nothing open"))
            .child(div().text_color(p.t2).child("Pick a table in the Explorer, or start a console."))
            .child(
                div()
                    .mt(px(8.))
                    .flex()
                    .gap(px(8.))
                    .child(ui::button(&p, "no-console", Some("term"), "New console", ui::Variant::Primary, false).on_click(cx.listener(|this, _, window, cx| this.open_console_tab(None, window, cx))))
                    .child(ui::button(&p, "no-search", Some("search"), "Search", ui::Variant::Outline, false).on_click(cx.listener(|this, _, window, cx| this.open_palette(window, cx)))),
            )
    }

    pub(crate) fn render_connected(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let title = self.render_title_bar(cx);
        let explorer = self.render_explorer(cx);
        let tab_bar = self.render_tab_bar(cx);
        let tab_body = self.render_active_tab(window, cx);
        let status = self.render_status_bar();
        let nothing = self.render_nothing_open(cx);
        let overlay: Option<AnyElement> = match &self.overlay {
            Some(Overlay::Menu(m)) => {
                let m = m.clone();
                Some(self.render_menu(&m, window, cx))
            }
            Some(Overlay::Rename(_)) => Some(self.render_rename_dialog(cx)),
            Some(Overlay::Drop(_)) => Some(self.render_drop_dialog(cx)),
            Some(Overlay::DropMany(_)) => Some(self.render_drop_many_dialog(cx)),
            Some(Overlay::DeleteConn { .. }) => Some(self.render_delete_conn_dialog(cx)),
            Some(Overlay::Palette(_)) => Some(self.render_palette(cx)),
            Some(Overlay::Connections(_)) => Some(self.render_connections_dialog(window, cx)),
            None => self.render_run_confirm(cx),
        };
        let _ = (p, kind_word, Act::NewConsole, GroupKind::Tables);
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .child(title)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(explorer)
                    .child(self.splitter("split-tree", Split::Tree, true, cx))
                    .child(
                        div().flex_1().h_full().min_w_0().flex().flex_col().child(tab_bar).child(match tab_body {
                            Some(b) => div().flex_1().min_h_0().child(b).into_any_element(),
                            None => div().flex_1().min_h_0().child(nothing).into_any_element(),
                        }),
                    ),
            )
            .child(status)
            .children(overlay)
    }
}

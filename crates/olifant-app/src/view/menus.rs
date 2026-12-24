//! Right-click menus (spec: "Right-click menus, Rename and Drop" -> "Menu look and behavior" and
//! "Menu contents"). One menu model serves Explorer rows, their three-dot button and the rows of
//! the overview tables.

use super::ui;
use super::*;
use crate::tree::{GroupKind, NodeKind};
use olifant_catalog::admin::{self, RelationKind, Target};

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Act {
    /// Open the item's tab like a click does.
    Open(String),
    NewConsole,
    NewConsoleHere(String),
    Refresh(String),
    EditConnection,
    RenameConnection,
    Disconnect,
    ConnectDb(String),
    DisconnectDb(String),
    ReconnectDb(String),
    Copy(String),
    Rename(String),
    Drop(String),
    DropMany,
    ConnectProfile(String),
    EditProfile(String),
    DuplicateProfile(String),
    DeleteProfile(String),
    CopyMany,
    Query(String),
    ShowDdl(String),
    CloseTab(u64),
    CloseOthers(u64),
    CloseRight(u64),
    CloseLeft(u64),
    CloseAll,
}

#[derive(Clone)]
pub(crate) struct Item {
    pub label: String,
    pub icon: Option<&'static str>,
    pub shortcut: Option<&'static str>,
    pub danger: bool,
    /// A short reason shown on the right; the item cannot be chosen.
    pub disabled: Option<&'static str>,
    pub act: Act,
    /// A separator is drawn above this item.
    pub group_start: bool,
}

fn item(label: &str, act: Act) -> Item {
    Item { label: label.into(), icon: None, shortcut: None, danger: false, disabled: None, act, group_start: false }
}

#[derive(Clone)]
pub(crate) struct MenuState {
    pub pos: Point<Pixels>,
    /// The tree key the menu acts on (outlined in the Explorer while open).
    pub key: String,
    pub name: String,
    pub kind: String,
    pub items: Vec<Item>,
    pub hl: Option<usize>,
}

impl MenuState {
    fn selectable(&self, i: usize) -> bool {
        self.items[i].disabled.is_none()
    }

    pub fn step(&mut self, down: bool) {
        let n = self.items.len();
        if n == 0 {
            return;
        }
        let mut i = match (self.hl, down) {
            (None, true) => n - 1,
            (None, false) => 0,
            (Some(i), _) => i,
        };
        for _ in 0..n {
            i = if down { (i + 1) % n } else { (i + n - 1) % n };
            if self.selectable(i) {
                self.hl = Some(i);
                return;
            }
        }
    }
}

/// The kind word of a tree row, as shown under the menu title and in dialogs.
pub(crate) fn kind_word(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Server => "server",
        NodeKind::Database => "database",
        NodeKind::Schema => "schema",
        NodeKind::Object(k) => match k {
            olifant_catalog::ObjectKind::EnumType | olifant_catalog::ObjectKind::CompositeType | olifant_catalog::ObjectKind::RangeType => "type",
            k => k.label(),
        },
        NodeKind::Column => "column",
        NodeKind::Role => "role",
        NodeKind::Extension => "extension",
        NodeKind::Group(_) => "group",
        NodeKind::Note => "",
    }
}

impl AppView {
    /// The statement target a tree node stands for, when Rename or Drop apply to it.
    pub(crate) fn target_for(&self, key: &str) -> Option<Target> {
        let Screen::Connected(c) = &self.screen else { return None };
        let n = c.tree.find(key)?;
        Some(match n.kind {
            NodeKind::Database => Target::Database { name: n.db.clone()? },
            NodeKind::Schema => Target::Schema { name: n.schema.clone()? },
            NodeKind::Role => Target::Role { name: n.label.clone() },
            NodeKind::Extension => Target::Extension { name: n.label.clone() },
            NodeKind::Column => {
                let parent = c.tree.find(&c.tree.parent_key(key)?)?;
                Target::Column { schema: parent.schema.clone()?, table: parent.name.clone()?, name: n.label.clone() }
            }
            NodeKind::Object(k) => {
                use olifant_catalog::ObjectKind as K;
                let (schema, name) = (n.schema.clone()?, n.name.clone()?);
                let kind = match k {
                    K::Table | K::PartitionedTable => RelationKind::Table,
                    K::View => RelationKind::View,
                    K::MaterializedView => RelationKind::MaterializedView,
                    K::ForeignTable => RelationKind::ForeignTable,
                    K::Sequence => RelationKind::Sequence,
                    K::DomainType => RelationKind::Domain,
                    K::EnumType | K::CompositeType | K::RangeType => RelationKind::Type,
                    K::Function | K::Procedure => {
                        return Some(Target::Routine { procedure: k == K::Procedure, schema, name, args: n.args.clone().unwrap_or_default() });
                    }
                };
                Target::Relation { kind, schema, name }
            }
            _ => return None,
        })
    }

    /// `schema.name` with quoting, for Copy.
    fn qualified_name(&self, key: &str) -> String {
        match self.target_for(key) {
            Some(Target::Relation { schema, name, .. } | Target::Routine { schema, name, .. }) => {
                format!("{}.{}", admin::ident(&schema), admin::ident(&name))
            }
            Some(t) => admin::ident(t.name()),
            None => String::new(),
        }
    }

    pub(crate) fn build_menu(&self, key: &str, pos: Point<Pixels>) -> Option<MenuState> {
        // A saved connection that is not open.
        if let Some(id) = key.strip_prefix("conn:") {
            let prof = self.store.list().iter().find(|p| p.id == id)?;
            let mut del = item("Delete connection…", Act::DeleteProfile(id.into()));
            del.danger = true;
            del.group_start = true;
            let mut dup = item("Duplicate", Act::DuplicateProfile(id.into()));
            dup.group_start = false;
            let items = vec![item("Connect", Act::ConnectProfile(id.into())), {
                let mut e = item("Edit connection…", Act::EditProfile(id.into()));
                e.group_start = true;
                e
            }, dup, del];
            return Some(MenuState { pos, key: key.into(), name: prof.name.clone(), kind: "connection".into(), items, hl: Some(0) });
        }
        let Screen::Connected(c) = &self.screen else { return None };
        let n = c.tree.find(key)?;
        let signed_in = c.profile.user.clone();
        let kind = n.kind;
        let mut items: Vec<Item> = vec![];
        let start = |mut it: Item, items: &mut Vec<Item>| {
            it.group_start = true;
            items.push(it);
        };
        let danger = |label: String, act: Act, items: &mut Vec<Item>, reason: Option<&'static str>| {
            let mut it = item(&label, act);
            it.danger = true;
            it.disabled = reason;
            it.group_start = true;
            items.push(it);
        };
        let copy_name = || n.label.clone();
        if kind == NodeKind::Database && self.multi.len() > 1 && self.multi.iter().any(|k| k == key) {
            let n = self.multi.len();
            items.push(item(&format!("Copy {n} names"), Act::CopyMany));
            danger(format!("Drop {n} databases…"), Act::DropMany, &mut items, None);
            return Some(MenuState { pos, key: key.into(), name: format!("{n} databases"), kind: "selection".into(), items, hl: Some(0) });
        }
        match kind {
            NodeKind::Server => {
                items.push(item("Open overview", Act::Open(key.into())));
                items.push(item("New console", Act::NewConsole));
                items.push(item("Refresh", Act::Refresh(key.into())));
                start(item("Edit connection…", Act::EditConnection), &mut items);
                let mut rc = item("Rename connection", Act::RenameConnection);
                rc.shortcut = Some("F2");
                items.push(rc);
                items.push(item("Duplicate", Act::DuplicateProfile(c.profile.id.clone())));
                items.push(item("Disconnect", Act::Disconnect));
                danger("Delete connection…".into(), Act::DeleteProfile(c.profile.id.clone()), &mut items, None);
            }
            NodeKind::Database => {
                let db = n.db.clone().unwrap_or_default();
                items.push(item("Open overview", Act::Open(key.into())));
                if c.tree.is_connected(&db) {
                    items.push(item("New console", Act::NewConsole));
                    items.push(item("Reconnect", Act::ReconnectDb(db.clone())));
                    let mut d = item("Disconnect", Act::DisconnectDb(db.clone()));
                    d.disabled = c.tree.is_main_database(&db).then_some("main database");
                    items.push(d);
                } else {
                    items.push(item("Connect", Act::ConnectDb(db)));
                }
                start(item("Copy name", Act::Copy(copy_name())), &mut items);
                items.push(item("Rename…", Act::Rename(key.into())));
                danger("Drop database…".into(), Act::Drop(key.into()), &mut items, None);
            }
            NodeKind::Schema => {
                items.push(item("Open overview", Act::Open(key.into())));
                items.push(item("New console here", Act::NewConsoleHere(n.schema.clone().unwrap_or_default())));
                start(item("Copy name", Act::Copy(copy_name())), &mut items);
                items.push(item("Rename…", Act::Rename(key.into())));
                danger("Drop schema…".into(), Act::Drop(key.into()), &mut items, None);
            }
            NodeKind::Object(k) => {
                let word = kind_word(kind);
                items.push(item("Open", Act::Open(key.into())));
                if k.has_details() {
                    items.push(item("Query in console", Act::Query(key.into())));
                    items.push(item("Show DDL", Act::ShowDdl(key.into())));
                }
                start(item("Copy qualified name", Act::Copy(self.qualified_name(key))), &mut items);
                items.push(item("Rename…", Act::Rename(key.into())));
                danger(format!("Drop {word}…"), Act::Drop(key.into()), &mut items, None);
            }
            NodeKind::Column => {
                items.push(item("Copy name", Act::Copy(copy_name())));
                items.push(item("Rename…", Act::Rename(key.into())));
                danger("Drop column…".into(), Act::Drop(key.into()), &mut items, None);
            }
            NodeKind::Role => {
                let me = n.label == signed_in;
                items.push(item("Copy name", Act::Copy(copy_name())));
                let mut r = item("Rename…", Act::Rename(key.into()));
                r.disabled = me.then_some("signed in");
                items.push(r);
                danger("Drop role…".into(), Act::Drop(key.into()), &mut items, me.then_some("signed in"));
            }
            NodeKind::Extension => {
                items.push(item("Copy name", Act::Copy(copy_name())));
                danger("Drop extension…".into(), Act::Drop(key.into()), &mut items, None);
            }
            NodeKind::Group(g) => {
                let _ = g;
                items.push(item("Refresh", Act::Refresh(key.into())));
            }
            NodeKind::Note => return None,
        }
        // Shortcut hints.
        for it in &mut items {
            if matches!(it.act, Act::Rename(_)) {
                it.shortcut = Some("F2");
            }
        }
        let first = items.iter().position(|i| i.disabled.is_none());
        let _ = GroupKind::Tables;
        Some(MenuState { pos, key: key.into(), name: n.label.clone(), kind: kind_word(kind).into(), items, hl: first })
    }

    /// The tab menu: close this one, the others, those to the right or left, or all of them.
    pub(crate) fn open_tab_menu(&mut self, id: u64, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let tabs = self.tabs();
        let Some(ix) = tabs.iter().position(|t| t.id == id) else { return };
        let title = tabs[ix].title();
        let (n, right, left) = (tabs.len(), tabs.len() - ix - 1, ix);
        let off = |it: Item, bad: bool| Item { disabled: bad.then_some("none"), ..it };
        let mut close = item("Close", Act::CloseTab(id));
        close.shortcut = Some("⌘W");
        close.icon = Some("x");
        let mut all = item("Close all", Act::CloseAll);
        all.group_start = true;
        let mut others = item("Close others", Act::CloseOthers(id));
        others.group_start = true;
        let items = vec![
            close,
            off(others, n < 2),
            off(item("Close tabs to the right", Act::CloseRight(id)), right == 0),
            off(item("Close tabs to the left", Act::CloseLeft(id)), left == 0),
            all,
        ];
        let first = items.iter().position(|i| i.disabled.is_none());
        self.overlay = Some(Overlay::Menu(MenuState { pos, key: String::new(), name: title, kind: "tab".into(), items, hl: first }));
        cx.notify();
    }

    /// Close every tab `keep` rejects. Tabs with unsaved work stay, and the status line says so.
    pub(crate) fn close_tabs_where(&mut self, keep: impl Fn(usize, u64) -> bool, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<(u64, bool)> = self.tabs().iter().enumerate().filter(|(ix, t)| !keep(*ix, t.id)).map(|(_, t)| (t.id, t.has_unsaved())).collect();
        let kept = ids.iter().filter(|(_, u)| *u).count();
        for (id, unsaved) in ids {
            if !unsaved {
                self.close_tab(id, window, cx);
            }
        }
        if kept > 0 {
            self.set_status(format!("{kept} tab{} kept: unsaved changes", if kept == 1 { "" } else { "s" }));
        }
    }

    pub(crate) fn open_menu(&mut self, key: &str, pos: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some(m) = self.build_menu(key, pos) {
            self.overlay = Some(Overlay::Menu(m));
            cx.notify();
        }
    }

    pub(crate) fn menu_choose(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Menu(m)) = &self.overlay else { return };
        let Some(it) = m.items.get(ix).cloned() else { return };
        if it.disabled.is_some() {
            return;
        }
        self.overlay = None;
        window.focus(&self.focus, cx);
        self.run_act(it.act, window, cx);
        cx.notify();
    }

    pub(crate) fn run_act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        match act {
            Act::Open(key) => self.open_node(&key, false, window, cx),
            Act::NewConsole => self.open_console_tab(None, window, cx),
            Act::NewConsoleHere(schema) => {
                let sql = format!("set search_path to {};\n", admin::ident(&schema));
                self.open_console_tab(Some(sql), window, cx)
            }
            Act::Refresh(key) => {
                let reqs = match self.connected_mut() {
                    Some(c) => c.tree.refresh(&key),
                    None => vec![],
                };
                self.dispatch(reqs);
                self.set_status("Refreshed");
            }
            Act::EditConnection => self.edit_open_connection(window, cx),
            Act::RenameConnection => self.begin_rename(window, cx),
            Act::ConnectProfile(id) => {
                if let Some(p) = self.store.list().iter().find(|p| p.id == id).cloned() {
                    self.connect_profile(p, None, cx);
                }
            }
            Act::EditProfile(id) => self.open_connections_dialog(Some(id), window, cx),
            Act::DuplicateProfile(id) => match self.store.duplicate(&id) {
                Ok(p) => self.set_status(format!("Duplicated as {}", p.name)),
                Err(e) => self.banner = Some(e.to_string()),
            },
            Act::DeleteProfile(id) => {
                let Some(name) = self.store.list().iter().find(|p| p.id == id).map(|p| p.name.clone()) else { return };
                let live = self.is_connected(&id);
                self.overlay = Some(Overlay::DeleteConn { id, name, live });
            }
            Act::Disconnect => self.disconnect(cx),
            Act::ConnectDb(db) => {
                let reqs = match self.connected_mut() {
                    Some(c) => c.tree.connect_database(&db),
                    None => vec![],
                };
                self.dispatch(reqs);
                self.set_status(format!("Connected to {db}"));
            }
            Act::DisconnectDb(db) => {
                let done = self.connected_mut().is_some_and(|c| c.tree.disconnect_database(&db));
                if done {
                    if let Screen::Connected(c) = &self.screen {
                        self.handle.close_database(c.session, &db);
                    }
                    self.set_status(format!("Disconnected from {db}"));
                }
            }
            Act::ReconnectDb(db) => {
                if let Screen::Connected(c) = &self.screen {
                    self.handle.close_database(c.session, &db);
                }
                let reqs = self.connected_mut().map(|c| c.tree.reconnect_database(&db)).unwrap_or_default();
                self.dispatch(reqs);
                self.set_status(format!("Reconnected to {db}"));
            }
            Act::CloseTab(id) => self.close_tab(id, window, cx),
            Act::CloseOthers(id) => self.close_tabs_where(|_, t| t == id, window, cx),
            Act::CloseAll => self.close_tabs_where(|_, _| false, window, cx),
            Act::CloseRight(id) => {
                let at = self.tabs().iter().position(|t| t.id == id).unwrap_or(usize::MAX);
                self.close_tabs_where(move |ix, _| ix <= at, window, cx)
            }
            Act::CloseLeft(id) => {
                let at = self.tabs().iter().position(|t| t.id == id).unwrap_or(0);
                self.close_tabs_where(move |ix, _| ix >= at, window, cx)
            }
            Act::Copy(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                self.set_status(format!("Copied {text}"));
            }
            Act::Rename(key) => self.begin_rename_dialog(&key, window, cx),
            Act::Drop(key) => self.begin_drop_dialog(&key, window, cx),
            Act::DropMany => self.begin_drop_many(window, cx),
            Act::CopyMany => {
                let names = self.multi_names().join("\n");
                cx.write_to_clipboard(ClipboardItem::new_string(names));
                self.set_status(format!("Copied {} names", self.multi.len()));
            }
            Act::Query(key) => {
                let sql = self.target_for(&key).map(|t| match t {
                    Target::Relation { schema, name, .. } => {
                        format!("select * from {}.{} limit 100;\n", admin::ident(&schema), admin::ident(&name))
                    }
                    _ => String::new(),
                });
                if let Some(sql) = sql.filter(|s| !s.is_empty()) {
                    self.open_console_tab(Some(sql), window, cx);
                }
            }
            Act::ShowDdl(key) => self.open_node(&key, true, window, cx),
        }
    }

    /// The menu panel, clamped to the window.
    pub(crate) fn render_menu(&self, m: &MenuState, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.pal;
        let size = window.viewport_size();
        let h = 34. + m.items.len() as f32 * 28. + m.items.iter().filter(|i| i.group_start).count() as f32 * 9.;
        let w = 232.;
        let x = f32::from(m.pos.x).min(f32::from(size.width) - w - 8.).max(4.);
        let y = f32::from(m.pos.y).min(f32::from(size.height) - h - 8.).max(4.);
        let mut panel = div()
            .id("menu")
            .absolute()
            .left(px(x))
            .top(px(y))
            .min_w(px(216.))
            .w(px(w))
            .p(px(5.))
            .rounded(px(9.))
            .border_1()
            .border_color(p.line)
            .bg(p.bg)
            .shadow(ui::menu_shadow(&p))
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                this.overlay = None;
                window.focus(&this.focus, cx);
                cx.notify();
            }))
            .child(
                div()
                    .px(px(8.))
                    .pt(px(4.))
                    .pb(px(6.))
                    .mb(px(4.))
                    .flex()
                    .items_baseline()
                    .gap(px(8.))
                    .border_b_1()
                    .border_color(p.line2)
                    .child(div().font_family(theme::MONO).font_weight(FontWeight::MEDIUM).overflow_hidden().whitespace_nowrap().child(m.name.clone()))
                    .child(div().flex_none().text_size(px(11.)).text_color(p.t3).child(m.kind.clone())),
            );
        for (ix, it) in m.items.iter().enumerate() {
            if it.group_start && ix > 0 {
                panel = panel.child(div().h(px(1.)).my(px(4.)).bg(p.line2));
            }
            let on = m.hl == Some(ix);
            let disabled = it.disabled.is_some();
            let fg = if disabled {
                p.t3
            } else if it.danger {
                p.red
            } else {
                p.text
            };
            panel = panel.child(
                div()
                    .id(("menu-item", ix))
                    .h(px(28.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(6.))
                    .text_color(fg)
                    .when(on && !disabled, |d| d.bg(p.sel))
                    .when(!disabled, |d| d.cursor_pointer().hover(|d| d.bg(p.sel)))
                    .when(disabled, |d| d.cursor_not_allowed())
                    .child(div().flex_1().child(it.label.clone()))
                    .when_some(it.disabled, |d, r| d.child(div().text_size(px(11.)).text_color(p.t3).child(r)))
                    .when_some(it.shortcut, |d, s| d.child(div().text_size(px(11.)).text_color(p.t3).child(s)))
                    .on_click(cx.listener(move |this, _, window, cx| this.menu_choose(ix, window, cx))),
            );
        }
        panel.into_any_element()
    }
}

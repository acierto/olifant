//! Tabs of a connection: consoles, table views, DDL and plans. This file
//! holds the tab model, the tab bar, and routing of engine events to tabs.

use super::console_tab::ConsoleTab;
use super::ddl_tab::DdlTab;
use super::link::Link;
use super::plan_tab::PlanTab;
use super::table_tab::TableTab;
use super::*;
use crate::tree::NodeKind;
use olifant_catalog::ddl::DdlTarget;
use olifant_catalog::ObjectKind;
use olifant_engine::console::ConsoleEvent;

pub(super) struct OverviewTab {
    pub key: String,
    pub title: String,
}

pub(super) enum TabKind {
    Overview(OverviewTab),
    Console(ConsoleTab),
    Table(Box<TableTab>),
    Ddl(DdlTab),
    Plan(Box<PlanTab>),
}

pub(super) struct Tab {
    pub id: u64,
    pub kind: TabKind,
}

impl Tab {
    pub fn title(&self) -> String {
        match &self.kind {
            TabKind::Overview(o) => o.title.clone(),
            TabKind::Console(c) => c.title.clone(),
            TabKind::Table(t) => format!("{}.{}", t.schema, t.table),
            TabKind::Ddl(d) => d.title.clone(),
            TabKind::Plan(p) => p.title.clone(),
        }
    }

    pub fn link(&self) -> Option<&Link> {
        match &self.kind {
            TabKind::Console(c) => Some(&c.link),
            TabKind::Table(t) => Some(&t.link),
            _ => None,
        }
    }

    pub fn link_mut(&mut self) -> Option<&mut Link> {
        match &mut self.kind {
            TabKind::Console(c) => Some(&mut c.link),
            TabKind::Table(t) => Some(&mut t.link),
            _ => None,
        }
    }

    /// Unsaved work that closing the tab would lose.
    pub fn has_unsaved(&self) -> bool {
        match &self.kind {
            TabKind::Table(t) => !t.changes.is_empty(),
            TabKind::Console(c) => c.link.txn_state() != olifant_engine::TxnState::None,
            _ => false,
        }
    }
}

pub(super) fn console_of(ev: &ConsoleEvent) -> Option<ConsoleId> {
    use ConsoleEvent::*;
    match ev {
        Opened { console, .. }
        | Closed { console }
        | ConfirmRequired { console, .. }
        | Refused { console, .. }
        | RunStarted { console, .. }
        | StatementStarted { console, .. }
        | Columns { console, .. }
        | Rows { console, .. }
        | StatementFinished { console, .. }
        | RunFinished { console, .. }
        | ResultClosed { console, .. }
        | Notice { console, .. }
        | Txn { console, .. }
        | StructureChanged { console }
        | Failed { console, .. }
        | TableModel { console, .. }
        | SubmitDone { console, .. } => Some(*console),
        OpenFailed { .. } | History { .. } => None,
    }
}

impl AppView {
    pub(super) fn tabs(&self) -> &[Tab] {
        match &self.screen {
            Screen::Connected(c) => &c.tabs,
            _ => &[],
        }
    }

    pub(super) fn tab_mut(&mut self, id: u64) -> Option<&mut Tab> {
        match &mut self.screen {
            Screen::Connected(c) => c.tabs.iter_mut().find(|t| t.id == id),
            _ => None,
        }
    }

    pub(super) fn tab(&self, id: u64) -> Option<&Tab> {
        self.tabs().iter().find(|t| t.id == id)
    }

    pub(super) fn active_tab_id(&self) -> Option<u64> {
        match &self.screen {
            Screen::Connected(c) => c.active_tab,
            _ => None,
        }
    }

    pub(super) fn session_id(&self) -> Option<SessionId> {
        match &self.screen {
            Screen::Connected(c) => Some(c.session),
            _ => None,
        }
    }

    pub(super) fn profile(&self) -> Option<&Profile> {
        match &self.screen {
            Screen::Connected(c) => Some(&c.profile),
            _ => None,
        }
    }

    /// Add a tab and show it.
    pub(super) fn add_tab(&mut self, kind: TabKind, cx: &mut Context<Self>) -> u64 {
        let Screen::Connected(c) = &mut self.screen else { return 0 };
        let item = match &kind {
            TabKind::Table(t) => Some(("table", format!("{}.{}", t.schema, t.table), None, Some((t.oid, t.kind.label().to_string())), t.db.clone())),
            TabKind::Console(t) => Some(("console", t.title.clone(), None, None, String::new())),
            TabKind::Plan(t) => Some(("plan", t.title.clone(), Some(t.sql.clone()), None, String::new())),
            _ => None,
        };
        if let Some((k, name, sql, oid, tdb)) = item {
            let (pid, pname) = (c.profile.id.clone(), c.profile.name.clone());
            let db = if tdb.is_empty() { c.tree.current_db().to_string() } else { tdb };
            self.recent_store.push(crate::recent::Item { profile_id: pid, profile_name: pname, kind: k.into(), name, database: db, sql, oid: oid.as_ref().map(|o| o.0), obj_kind: oid.map(|o| o.1), at: olifant_engine::history::now() });
            self.recent_store.save();
        }
        let Screen::Connected(c) = &mut self.screen else { return 0 };
        c.next_tab += 1;
        let id = c.next_tab;
        c.tabs.push(Tab { id, kind });
        c.active_tab = Some(id);
        cx.notify();
        id
    }

    pub(super) fn activate_tab(&mut self, id: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        if let Screen::Connected(c) = &mut self.screen {
            c.active_tab = id;
        }
        if let (Some(id), Screen::Connected(c)) = (id, &self.screen)
            && let Some(ix) = c.tabs.iter().position(|t| t.id == id)
        {
            self.tab_scroll.scroll_to_item(ix);
        }
        // Give the tab's main control the keyboard.
        match id.and_then(|i| self.tab(i)).map(|t| &t.kind) {
            Some(TabKind::Console(t)) => {
                let e = t.editor.clone();
                e.update(cx, |s, cx| s.focus(window, cx));
            }
            _ => window.focus(&self.focus, cx),
        }
        cx.notify();
    }

    pub(super) fn close_tab(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Screen::Connected(c) = &mut self.screen else { return };
        let Some(pos) = c.tabs.iter().position(|t| t.id == id) else { return };
        let tab = c.tabs.remove(pos);
        if let Some(console) = tab.link().and_then(|l| l.console) {
            self.handle.close_console(console);
        }
        if let Screen::Connected(c) = &mut self.screen
            && c.active_tab == Some(id)
        {
            c.active_tab = c.tabs.get(pos.saturating_sub(1)).map(|t| t.id).filter(|_| !c.tabs.is_empty());
        }
        let next = match &self.screen {
            Screen::Connected(c) => c.active_tab,
            _ => None,
        };
        self.activate_tab(next, window, cx);
    }

    // ---- engine events -------------------------------------------------------

    pub(super) fn on_console_event(&mut self, ev: ConsoleEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Tabs waiting for their console are matched by request id.
        if let ConsoleEvent::Opened { request, .. } | ConsoleEvent::OpenFailed { request, .. } = &ev {
            let r = *request;
            let id = self.tabs().iter().find(|t| t.link().is_some_and(|l| l.open_request == Some(r))).map(|t| t.id);
            if let Some(id) = id {
                self.route_to_tab(id, ev, window, cx);
            }
            return;
        }
        if let ConsoleEvent::History { entries, query } = &ev {
            for t in match &mut self.screen {
                Screen::Connected(c) => c.tabs.iter_mut(),
                _ => [].iter_mut(),
            } {
                if let TabKind::Console(c) = &mut t.kind
                    && c.history_open
                {
                    c.history = entries.clone();
                    c.history_for = query.clone();
                }
            }
            cx.notify();
            return;
        }
        let Some(console) = console_of(&ev) else { return };
        if let ConsoleEvent::StructureChanged { .. } = &ev {
            self.on_structure_changed(cx);
            return;
        }
        let id = self.tabs().iter().find(|t| t.link().is_some_and(|l| l.console == Some(console))).map(|t| t.id);
        if let Some(id) = id {
            self.route_to_tab(id, ev, window, cx);
        }
    }

    fn route_to_tab(&mut self, id: u64, ev: ConsoleEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(l) = self.tab_mut(id).and_then(|t| t.link_mut()) {
            l.apply(&ev);
        }
        let kind = match self.tab(id).map(|t| &t.kind) {
            Some(TabKind::Console(_)) => 0,
            Some(TabKind::Table(_)) => 1,
            _ => 2,
        };
        match kind {
            0 => self.console_event(id, &ev, window, cx),
            1 => self.table_event(id, ev, window, cx),
            _ => {}
        }
        cx.notify();
    }

    /// Something ran that changes structure: the tree and quick open are out of date.
    fn on_structure_changed(&mut self, cx: &mut Context<Self>) {
        let reqs = match &mut self.screen {
            Screen::Connected(c) => match c.tree.selected.clone() {
                Some(k) => c.tree.refresh(&k),
                None => vec![],
            },
            _ => vec![],
        };
        self.dispatch(reqs);
        cx.notify();
    }

    // ---- tab bar -------------------------------------------------------------

    pub(super) fn render_tab_bar(&self, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let (active, tree) = match &self.screen {
            Screen::Connected(c) => (c.active_tab, Some(&c.tree)),
            _ => (None, None),
        };
        let mut strip = div().id("tab-strip").flex().flex_1().min_w_0().h_full().overflow_x_scroll().track_scroll(&self.tab_scroll);
        for t in self.tabs() {
            let id = t.id;
            let on = active == Some(id);
            let running = t.link().is_some_and(|l| l.running.is_some());
            let (icon, color) = match &t.kind {
                TabKind::Overview(o) => match tree.and_then(|tr| tr.find(&o.key)).map(|n| n.kind) {
                    Some(NodeKind::Server) => ("server", self.conn_color()),
                    Some(NodeKind::Database) => ("db", p.c_db),
                    _ => ("schema", p.c_schema),
                },
                TabKind::Console(_) => ("term", p.c_fn),
                TabKind::Table(x) => match x.kind {
                    ObjectKind::View | ObjectKind::MaterializedView => ("view", p.c_table),
                    _ => ("table", p.c_table),
                },
                TabKind::Ddl(d) => match &d.target {
                    DdlTarget::Object { kind, .. } => match kind {
                        ObjectKind::Sequence => ("seq", p.c_seq),
                        ObjectKind::Function | ObjectKind::Procedure => ("fn", p.c_fn),
                        _ => ("type", p.c_type),
                    },
                    _ => ("schema", p.c_schema),
                },
                TabKind::Plan(_) => ("plan", p.c_view),
            };
            strip = strip.child(
                div()
                    .id(("tab", id as usize))
                    .relative()
                    .flex_none()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .pl(px(12.))
                    .pr(px(4.))
                    .max_w(px(260.))
                    .border_r_1()
                    .border_color(p.line)
                    .cursor_pointer()
                    .text_color(if on { p.text } else { p.t2 })
                    .when(on, |d| d.bg(p.bg).child(div().absolute().top_0().left_0().right_0().h(px(2.)).bg(color)))
                    .child(crate::assets::icon(icon, 14.).text_color(color))
                    .child(div().overflow_hidden().whitespace_nowrap().child(t.title()))
                    .when(t.has_unsaved(), |d| d.child(div().size(px(7.)).flex_none().rounded_full().bg(p.amber)))
                    .when(running, |d| d.child(crate::assets::icon("play", 10.).text_color(p.green)))
                    .child(
                        div()
                            .id(("tab-x", id as usize))
                            .size(px(20.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .hover(|d| d.bg(p.raised))
                            .child(crate::assets::icon("x", 11.).text_color(p.t3))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_tab(id, window, cx);
                            })),
                    )
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| this.open_tab_menu(id, ev.position, cx)))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        // A middle click closes the tab, as in browsers and IDEs.
                        if ev.is_middle_click() {
                            this.close_tab(id, window, cx);
                        } else {
                            this.activate_tab(Some(id), window, cx);
                        }
                    })),
            );
        }
        div()
            .flex()
            .items_center()
            .h(px(34.))
            .flex_none()
            .border_b_1()
            .border_color(p.line)
            .bg(p.panel)
            .child(strip)
            .child(ui::icon_button(&p, "tab-new", "plus", None).ml(px(4.)).on_click(cx.listener(|this, _, window, cx| this.open_console_tab(None, window, cx))))
            .child(ui::icon_button(&p, "tab-more", "chev-d", None).mr(px(4.)).on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                if let Some(id) = this.active_tab_id() {
                    let pos = ev.position();
                    this.open_tab_menu(id, point(pos.x - px(200.), pos.y + px(14.)), cx);
                }
            })))
    }

    /// The body of the active tab.
    pub(super) fn render_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = match &self.screen {
            Screen::Connected(c) => c.active_tab?,
            _ => return None,
        };
        let kind = match &self.tab(id)?.kind {
            TabKind::Overview(_) => 4,
            TabKind::Console(_) => 0,
            TabKind::Table(_) => 1,
            TabKind::Ddl(_) => 2,
            TabKind::Plan(_) => 3,
        };
        Some(match kind {
            0 => self.render_console_tab(id, window, cx).into_any_element(),
            1 => self.render_table_tab(id, window, cx).into_any_element(),
            2 => self.render_ddl_tab(id, cx).into_any_element(),
            4 => {
                let key = match &self.tab(id)?.kind {
                    TabKind::Overview(o) => o.key.clone(),
                    _ => String::new(),
                };
                self.render_overview(&key, cx).into_any_element()
            }
            _ => self.render_plan_tab(id, cx).into_any_element(),
        })
    }
}

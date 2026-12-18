//! Tabs of a connection: consoles, table views, DDL and plans. This file
//! holds the tab model, the tab bar, and routing of engine events to tabs.

use super::console_tab::ConsoleTab;
use super::ddl_tab::DdlTab;
use super::link::Link;
use super::plan_tab::PlanTab;
use super::table_tab::TableTab;
use super::*;
use olifant_engine::console::ConsoleEvent;

pub(super) enum TabKind {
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
            TabKind::Console(c) => c.title.clone(),
            TabKind::Table(t) => format!("{}.{}", t.schema, t.table),
            TabKind::Ddl(d) => format!("DDL · {}", d.title),
            TabKind::Plan(p) => p.title.clone(),
        }
    }

    pub fn glyph(&self) -> &'static str {
        match &self.kind {
            TabKind::Console(_) => "›_",
            TabKind::Table(_) => "▦",
            TabKind::Ddl(_) => "{ }",
            TabKind::Plan(_) => "⎇",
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
            _ => false,
        }
    }
}

fn console_of(ev: &ConsoleEvent) -> Option<ConsoleId> {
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
        let active = match &self.screen {
            Screen::Connected(c) => c.active_tab,
            _ => None,
        };
        let mut bar = div()
            .flex()
            .items_center()
            .h(px(34.))
            .border_b_1()
            .border_color(p.line)
            .bg(p.panel)
            .gap_1()
            .px_2();
        bar = bar.child(
            div()
                .id("tab-overview")
                .px_3()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .text_color(if active.is_none() { p.accent } else { p.t2 })
                .when(active.is_none(), |d| d.bg(p.sel))
                .child("Overview")
                .on_click(cx.listener(|this, _, window, cx| this.activate_tab(None, window, cx))),
        );
        for t in self.tabs() {
            let id = t.id;
            let on = active == Some(id);
            let running = t.link().is_some_and(|l| l.running.is_some());
            let txn = t.link().is_some_and(|l| l.txn_state() != olifant_engine::TxnState::None);
            bar = bar.child(
                div()
                    .id(("tab", id as usize))
                    .flex()
                    .items_center()
                    .gap_1()
                    .pl_2()
                    .pr_1()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .max_w(px(240.))
                    .text_color(if on { p.accent } else { p.t2 })
                    .when(on, |d| d.bg(p.sel))
                    .hover(|d| d.bg(p.raised))
                    .child(div().text_color(p.t3).text_xs().child(t.glyph()))
                    .child(div().overflow_hidden().whitespace_nowrap().child(t.title()))
                    .when(t.has_unsaved(), |d| d.child(div().text_color(p.amber).child("●")))
                    .when(txn, |d| d.child(div().text_color(p.amber).text_xs().child("TX")))
                    .when(running, |d| d.child(div().text_color(p.green).text_xs().child("▶")))
                    .child(
                        div()
                            .id(("tab-x", id as usize))
                            .px_1()
                            .rounded_sm()
                            .text_color(p.t3)
                            .hover(|d| d.bg(p.raised))
                            .child("×")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_tab(id, window, cx);
                            })),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| this.activate_tab(Some(id), window, cx))),
            );
        }
        bar.child(
            div()
                .id("tab-new")
                .px_2()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .text_color(p.t2)
                .hover(|d| d.bg(p.raised))
                .child("+ Console")
                .on_click(cx.listener(|this, _, window, cx| this.open_console_tab(None, window, cx))),
        )
    }

    /// The body of the active tab.
    pub(super) fn render_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = match &self.screen {
            Screen::Connected(c) => c.active_tab?,
            _ => return None,
        };
        let kind = match &self.tab(id)?.kind {
            TabKind::Console(_) => 0,
            TabKind::Table(_) => 1,
            TabKind::Ddl(_) => 2,
            TabKind::Plan(_) => 3,
        };
        Some(match kind {
            0 => self.render_console_tab(id, window, cx).into_any_element(),
            1 => self.render_table_tab(id, window, cx).into_any_element(),
            2 => self.render_ddl_tab(id, cx).into_any_element(),
            _ => self.render_plan_tab(id, cx).into_any_element(),
        })
    }
}

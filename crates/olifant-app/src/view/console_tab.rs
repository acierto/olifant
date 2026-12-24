//! Console tabs: a SQL editor over its own database connection, with results below.

use super::link::{Link, OutKind, StmtState};
use super::plan_tab::PlanTab;
use super::tabs::{Tab, TabKind};
use super::ui;
use super::*;
use gpui_kit::component::input::{Editor, EditorState, InputEvent, InputState};
use olifant_engine::classify::{self, Kind};
use olifant_engine::console::ConsoleEvent;
use olifant_engine::history::Entry;
use olifant_engine::split;
use olifant_engine::{Fetch, TxnState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RunMode {
    /// The selection if there is one, else the statement under the cursor.
    Current,
    All,
}

pub(super) struct ExplainReq {
    pub sql: String,
    pub analyze: bool,
    /// A plan tab to update in place instead of opening another.
    pub replace: Option<u64>,
}

pub(super) struct ExplainRun {
    pub replace: Option<u64>,
    pub run: RunId,
    pub sql: String,
    pub analyze: bool,
    /// How the statement was fenced so analyzing it leaves no trace.
    pub fence: Fence,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Fence {
    None,
    Transaction,
    Savepoint,
}

pub(super) struct ConsoleTab {
    pub title: String,
    pub editor: Entity<EditorState>,
    pub link: Link,
    pub history_open: bool,
    /// The Messages pane is showing (otherwise Result, unless History is).
    pub messages_open: bool,
    pub history_query: Entity<InputState>,
    pub history: Vec<Entry>,
    pub history_for: String,
    /// An analyze of a data-changing statement waits here for the user's yes.
    pub explain_confirm: Option<ExplainReq>,
    pub explain: Option<ExplainRun>,
}

impl AppView {
    pub(super) fn open_console_tab(&mut self, sql: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session_id() else { return };
        let n = self.tabs().iter().filter(|t| matches!(t.kind, TabKind::Console(_))).count() + 1;
        let editor = cx.new(|cx| {
            let mut s = EditorState::new(window, cx).language("sql");
            if let Some(sql) = &sql {
                s = s.default_value(sql.clone());
            }
            s
        });
        let history_query = cx.new(|cx| InputState::new(window, cx).placeholder("Search history"));
        let id_hint = self.tabs().len() as u64 + 1;
        cx.subscribe_in(&editor, window, move |this, _state, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { secondary: true, shift } = ev {
                let tab = this.tabs().iter().rev().find(|t| matches!(t.kind, TabKind::Console(_)) && this.is_active(t.id)).map(|t| t.id);
                if let Some(id) = tab {
                    this.run_console(id, if *shift { RunMode::All } else { RunMode::Current }, window, cx);
                }
            }
            let _ = id_hint;
        })
        .detach();
        cx.subscribe_in(&history_query, window, |this, state, ev: &InputEvent, _w, cx| {
            if matches!(ev, InputEvent::Change) {
                let q = state.read(cx).value().to_string();
                this.handle.search_history(&q, 200);
            }
        })
        .detach();
        let request = self.handle.open_console(session, None);
        let mut link = Link::default();
        link.open_request = Some(request);
        let id = self.add_tab(
            TabKind::Console(ConsoleTab {
                title: format!("Console {n}"),
                editor: editor.clone(),
                link,
                history_open: false,
                messages_open: false,
                history_query,
                history: vec![],
                history_for: String::new(),
                explain_confirm: None,
                explain: None,
            }),
            cx,
        );
        let _ = id;
        editor.update(cx, |s, cx| s.focus(window, cx));
    }

    pub(super) fn is_active(&self, id: u64) -> bool {
        matches!(&self.screen, Screen::Connected(c) if c.active_tab == Some(id))
    }

    fn console_mut(&mut self, id: u64) -> Option<&mut ConsoleTab> {
        match &mut self.tab_mut(id)?.kind {
            TabKind::Console(c) => Some(c),
            _ => None,
        }
    }

    pub(super) fn console_ref(&self, id: u64) -> Option<&ConsoleTab> {
        match &self.tab(id)?.kind {
            TabKind::Console(c) => Some(c),
            _ => None,
        }
    }

    // ---- running ---------------------------------------------------------------

    /// The statements a run would send, from the editor text and the mode.
    fn statements_to_run(&self, id: u64, mode: RunMode, cx: &App) -> Vec<String> {
        let Some(c) = self.console_ref(id) else { return vec![] };
        let e = c.editor.read(cx);
        let text = e.value().to_string();
        let all = split::split(&text);
        match mode {
            RunMode::All => all.iter().map(|s| s.sql.clone()).collect(),
            RunMode::Current => {
                let sel = e.selected_range();
                if sel.start != sel.end {
                    let picked = split::statements_in(&all, sel.start, sel.end);
                    if !picked.is_empty() {
                        return picked.iter().map(|s| s.sql.clone()).collect();
                    }
                    return vec![text[sel.clone()].trim().to_string()].into_iter().filter(|s| !s.is_empty()).collect();
                }
                split::statement_at(&all, e.cursor()).map(|s| vec![s.sql.clone()]).unwrap_or_default()
            }
        }
    }

    pub(super) fn run_console(&mut self, id: u64, mode: RunMode, _window: &mut Window, cx: &mut Context<Self>) {
        let stmts = self.statements_to_run(id, mode, cx);
        let read_only = self.profile().is_some_and(|p| p.read_only);
        let Some(c) = self.console_mut(id) else { return };
        let Some(console) = c.link.console else { return };
        if stmts.is_empty() {
            c.link.last_summary = "Nothing to run: the cursor is not in a statement.".into();
            cx.notify();
            return;
        }
        if c.link.running.is_some() {
            return;
        }
        if read_only && stmts.iter().any(|s| classify::classify(s).changes_database()) {
            self.set_status("Read-only connection: the statement was not sent.");
            cx.notify();
            return;
        }
        let Some(c) = self.console_mut(id) else { return };
        c.explain = None;
        c.explain_confirm = None;
        c.messages_open = false;
        c.history_open = false;
        c.link.last_run = stmts.clone();
        self.handle.run(console, stmts, false);
        cx.notify();
    }

    /// The chip at the right of the toolbar: what the connection's flags do to the next Run.
    fn guard_chip(&self, production: bool, read_only: bool, changes: bool) -> Div {
        let p = self.pal;
        let (text, strong, icon, fg) = if read_only {
            if changes { ("Read-only: this statement will not be sent", true, "lock", p.red) } else { ("Read-only session", false, "lock", p.t2) }
        } else if changes {
            ("Makes changes: asks before it runs", true, "shield", p.red)
        } else {
            debug_assert!(production);
            ("Asks before changes", false, "shield", p.red)
        };
        let mut fill = if read_only && !changes { p.raised } else { p.red };
        if !(read_only && !changes) {
            fill.a = if strong { 0.2 } else { 0.1 };
        }
        div()
            .h(px(22.))
            .px(px(8.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(5.))
            .rounded(px(5.))
            .bg(fill)
            .text_color(fg)
            .text_size(px(11.5))
            .font_weight(if strong { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
            .child(crate::assets::icon(icon, 12.).text_color(fg))
            .child(text)
    }

    /// "Run this on production?": the exact statement, where it runs, and what auto-commit means.
    /// Shown while the engine holds a changing statement back; Cancel is the default.
    pub(super) fn render_run_confirm(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.pal;
        let id = self.active_tab_id()?;
        let c = self.console_ref(id)?;
        c.link.confirm.as_ref()?;
        let manual = c.link.manual;
        let sql = c.link.last_run.join(";\n\n");
        let prof = self.profile()?.clone();
        let db = match &self.screen {
            Screen::Connected(s) => s.tree.current_db().to_string(),
            _ => String::new(),
        };
        let tint = p.conn[(prof.color as usize).min(11)];
        let sentence = if manual {
            "This statement makes changes. It runs inside your transaction, and nothing is final until you commit."
        } else {
            "This statement makes changes. Auto-commit is on, so they take effect at once."
        };
        let mut sqlbox = div().id("run-confirm-sql").max_h(px(9. * 20. + 20.)).overflow_y_scroll().restrict_scroll_to_axis().p(px(10.)).rounded(px(8.)).border_1().border_color(p.line).bg(p.panel);
        for l in ui::sql_lines(&p, &sql) {
            sqlbox = sqlbox.child(l);
        }
        let body = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .p(px(18.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .border_b_1()
                    .border_color(p.line)
                    .child(ui::mascot(&p, tint, 38., true))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child("Run this on production?"))
                            .child(div().text_color(p.t2).whitespace_nowrap().overflow_hidden().text_ellipsis().child(format!("{} · {}", prof.name, db))),
                    )
                    .child(ui::production_tag(&p)),
            )
            .child(div().p(px(18.)).flex().flex_col().gap(px(12.)).child(sqlbox).child(div().text_color(p.t2).child(sentence)))
            .child(
                div()
                    .px(px(18.))
                    .pb(px(18.))
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(ui::button(&p, "rc-cancel", None, "Cancel", ui::Variant::Ghost, false).on_click(cx.listener(move |this, _, _, cx| this.cancel_run_confirm(id, cx))))
                    .child(ui::button(&p, "rc-run", Some("play"), "Run on production", ui::Variant::Danger, false).on_click(cx.listener(move |this, _, _, cx| this.confirm_run(id, cx)))),
            );
        Some(ui::dialog(&p, 520., body).into_any_element())
    }

    pub(super) fn cancel_run_confirm(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(c) = self.console_mut(id) {
            c.link.confirm = None;
        }
        cx.notify();
    }

    pub(super) fn confirm_run(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(c) = self.console_mut(id) else { return };
        let Some(console) = c.link.console else { return };
        let stmts = c.link.last_run.clone();
        c.link.confirm = None;
        self.handle.run(console, stmts, true);
        cx.notify();
    }

    pub(super) fn cancel_console(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(console) = self.console_ref(id).and_then(|c| c.link.console) {
            self.handle.cancel(console);
        }
        cx.notify();
    }

    pub(super) fn explain_console(&mut self, id: u64, analyze: bool, _window: &mut Window, cx: &mut Context<Self>) {
        let stmts = self.statements_to_run(id, RunMode::Current, cx);
        let Some(sql) = stmts.into_iter().next() else {
            if let Some(c) = self.console_mut(id) {
                c.link.last_summary = "Put the cursor in the statement to explain.".into();
            }
            cx.notify();
            return;
        };
        let info = classify::classify(&sql);
        if matches!(info.kind, Kind::Transaction(_) | Kind::Unparsed) {
            if let Some(c) = self.console_mut(id) {
                c.link.last_summary = "This statement cannot be explained.".into();
            }
            cx.notify();
            return;
        }
        let req = ExplainReq { sql, analyze, replace: None };
        if analyze && info.changes_database() {
            if let Some(c) = self.console_mut(id) {
                c.explain_confirm = Some(req);
            }
            cx.notify();
        } else {
            self.run_explain(id, req, cx);
        }
    }

    pub(super) fn run_explain(&mut self, id: u64, req: ExplainReq, cx: &mut Context<Self>) {
        let Some(c) = self.console_mut(id) else { return };
        let Some(console) = c.link.console else { return };
        if c.link.running.is_some() {
            return;
        }
        c.explain_confirm = None;
        let changes = classify::classify(&req.sql).changes_database();
        let options = if req.analyze { "analyze, buffers, format json" } else { "format json" };
        let body = format!("explain ({options}) {}", req.sql);
        let (stmts, fence) = if req.analyze && changes {
            if c.link.txn_state() == TxnState::None {
                (vec!["begin".to_string(), body, "rollback".to_string()], Fence::Transaction)
            } else {
                (
                    vec!["savepoint olifant_explain".to_string(), body, "rollback to savepoint olifant_explain".to_string()],
                    Fence::Savepoint,
                )
            }
        } else {
            (vec![body], Fence::None)
        };
        c.link.last_run = stmts.clone();
        let run = self.handle.run(console, stmts, true);
        if let Some(c) = self.console_mut(id) {
            c.explain = Some(ExplainRun { replace: req.replace, run, sql: req.sql, analyze: req.analyze, fence });
        }
        cx.notify();
    }

    /// Events specific to console tabs, after the shared state was updated.
    pub(super) fn console_event(&mut self, id: u64, ev: &ConsoleEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let ConsoleEvent::RunFinished { run, .. } = ev {
            let Some(c) = self.console_mut(id) else { return };
            if c.link.grids.is_empty() && c.link.last_error.is_some() {
                c.messages_open = true;
            }
            let Some(ex) = c.explain.take_if(|e| e.run == *run) else { return };
            let console = c.link.console;
            // The plan is the one JSON cell of the explain statement's result.
            let json = c
                .link
                .grids
                .iter()
                .find_map(|g| g.rows.first().and_then(|r| r.first()).and_then(|v| v.display()));
            let failed = c.link.last_error.is_some();
            let txn_open = c.link.txn_state() != TxnState::None;
            // A failed analyze must not leave the fence open.
            if failed && let Some(console) = console {
                match ex.fence {
                    Fence::Transaction if txn_open => self.handle.rollback(console),
                    Fence::Savepoint => {
                        self.handle.run(console, vec!["rollback to savepoint olifant_explain".into()], true);
                    }
                    _ => {}
                }
            }
            if let Some(json) = json.filter(|_| !failed) {
                match PlanTab::new(&ex.sql, ex.analyze, &json) {
                    Ok(mut p) => {
                        let title = self.console_ref(id).map(|c| c.title.clone()).unwrap_or_default();
                        let database = match &self.screen {
                            Screen::Connected(c) => c.tree.current_db().to_string(),
                            _ => String::new(),
                        };
                        p.title = format!("Plan · {title}");
                        p.console_tab = id;
                        p.database = database;
                        match ex.replace.and_then(|pid| self.tab_mut(pid).map(|t| (pid, &mut t.kind))) {
                            Some((_, TabKind::Plan(old))) => {
                                p.view = old.view;
                                p.fixed = old.fixed;
                                **old = p;
                            }
                            _ => {
                                self.add_tab(TabKind::Plan(Box::new(p)), cx);
                            }
                        }
                    }
                    Err(e) => {
                        if let Some(c) = self.console_mut(id) {
                            c.link.info(format!("The plan could not be read: {e}"));
                        }
                    }
                }
            }
        }
        let _ = window;
    }

    // ---- history ------------------------------------------------------------------

    pub(super) fn toggle_history(&mut self, id: u64, cx: &mut Context<Self>) {
        let open = match self.console_mut(id) {
            Some(c) => {
                c.history_open = !c.history_open;
                c.history_open
            }
            None => return,
        };
        if open {
            self.handle.search_history("", 200);
        }
        cx.notify();
    }

    fn use_history_entry(&mut self, id: u64, sql: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.console_mut(id) else { return };
        c.history_open = false;
        let editor = c.editor.clone();
        editor.update(cx, |s, cx| {
            let existing = s.value().to_string();
            let joined = if existing.trim().is_empty() { sql.clone() } else { format!("{}\n\n{}", existing.trim_end(), sql) };
            s.set_value(joined, window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    // ---- rendering -------------------------------------------------------------------

    pub(super) fn render_console_tab(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let production = self.profile().is_some_and(|p| p.production);
        let read_only = self.profile().is_some_and(|p| p.read_only);
        let Some(c) = self.console_ref(id) else { return div() };
        let editor = c.editor.clone();
        let connected = c.link.is_open();
        let running = c.link.running.is_some();
        let manual = c.link.manual;
        let txn = c.link.txn_state();
        let open_error = c.link.open_error.clone();
        let history_open = c.history_open;
        let explain_confirm = c.explain_confirm.as_ref().map(|e| e.sql.clone());
        let summary = c.link.last_summary.clone();
        let active = c.link.active;
        let tab_labels: Vec<String> = c.link.grids.iter().map(|g| format!("Result {}", g.index + 1)).collect();
        let output_count = c.link.output.len();
        let count_label = active.and_then(|a| c.link.grids.get(a)).map(|g| g.count_label());
        let closed_note = active.and_then(|a| c.link.grids.get(a)).and_then(|g| g.closed).and_then(|r| match r {
            olifant_engine::CloseReason::IdleTimeout => Some("closed after sitting unused"),
            olifant_engine::CloseReason::TransactionEnded => Some("closed: its transaction ended"),
            _ => None,
        });
        let editor_h = self.editor_h;
        let _ = window;

        let lines = editor.read(cx).value().lines().count().max(1);
        // Does the statement the Run button would send make changes? Only worth parsing on a
        // connection that treats changes differently.
        let guarded = production || read_only;
        let changes = guarded && self.statements_to_run(id, RunMode::Current, cx).iter().any(|s| classify::classify(s).changes_database());
        let on_prod = production && !read_only && changes;
        let tb_btn = |this: &Self, key: &'static str, icon: Option<&str>, label: &str, style: GBtn, disabled: bool| {
            this.gbtn((key, id as usize), icon, label, style, disabled)
        };
        let run_label = if on_prod { "Run on production…" } else { "Run" };
        let run_style = if on_prod { GBtn::Danger } else { GBtn::Primary };
        let blocked = read_only && changes;
        let run = tb_btn(self, "run", Some("play"), run_label, run_style, !connected || running || blocked).child(
            div().text_size(px(11.)).opacity(0.8).child(ui::keys("⌘↵")),
        );
        let run = if !connected || running { run } else { run.on_click(cx.listener(move |this, _, window, cx| this.run_console(id, RunMode::Current, window, cx))) };
        let cancel = tb_btn(self, "cancel", None, "Cancel", GBtn::Ghost, !running);
        let cancel = if running { cancel.text_color(p.red).on_click(cx.listener(move |this, _, _, cx| this.cancel_console(id, cx))) } else { cancel };
        let explain = self.gbtn_c(("explain", id as usize), Some("plan"), Some(p.c_view), "Explain", GBtn::Ghost, !connected || running);
        let explain = if !connected || running { explain } else { explain.on_click(cx.listener(move |this, _, window, cx| this.explain_console(id, false, window, cx))) };
        let format = self.gbtn_c(("format", id as usize), Some("wand"), Some(p.c_type), "Format", GBtn::Ghost, !connected).on_click(cx.listener(move |this, _, window, cx| this.format_console(id, window, cx)));

        let toolbar = div()
            .h(px(40.))
            .flex_none()
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(6.))
            .border_b_1()
            .border_color(p.line)
            .child(run)
            .when(running, |d| d.child(cancel))
            .child(explain)
            .child(format)
            .child(div().w(px(1.)).h(px(18.)).mx(px(4.)).bg(p.line))
            .child(
                self.seg_box()
                    .child(self.seg_item(("auto", id as usize), "Auto-commit", !manual).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(console) = this.console_ref(id).and_then(|c| c.link.console) {
                            this.handle.set_manual(console, false);
                        }
                        cx.notify();
                    })))
                    .child(self.seg_item(("manual", id as usize), "Manual", manual).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(console) = this.console_ref(id).and_then(|c| c.link.console) {
                            this.handle.set_manual(console, true);
                        }
                        cx.notify();
                    }))),
            )
            .when(txn != TxnState::None, |d| {
                d.child(if txn == TxnState::Failed { ui::pill(&p, "Transaction failed", p.red, p.amber_bg) } else { ui::pill_amber(&p, "Transaction open") })
                    .child({
                        let b = self.gbtn(("commit", id as usize), Some("check"), "Commit", GBtn::Outline, txn == TxnState::Failed);
                        if txn == TxnState::Failed {
                            b
                        } else {
                            b.on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(console) = this.console_ref(id).and_then(|c| c.link.console) {
                                    this.handle.commit(console);
                                }
                                cx.notify();
                            }))
                        }
                    })
                    .child(self.gbtn(("rollback", id as usize), None, "Roll back", GBtn::Ghost, false).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(console) = this.console_ref(id).and_then(|c| c.link.console) {
                            this.handle.rollback(console);
                        }
                        cx.notify();
                    })))
            })
            .child(div().flex_1())
            .when(guarded, |d| d.child(self.guard_chip(production, read_only, changes)))
            .child(div().text_color(p.t3).child(format!("{lines} {}", if lines == 1 { "line" } else { "lines" })));

        let banner = |msg: String, ok_label: &'static str, ok: Box<dyn Fn(&mut Self, &mut Window, &mut Context<Self>)>, no: Box<dyn Fn(&mut Self, &mut Window, &mut Context<Self>)>, cx: &mut Context<Self>| {
            let ok = std::rc::Rc::new(ok);
            let no = std::rc::Rc::new(no);
            div()
                .px_3()
                .py_2()
                .flex()
                .items_center()
                .gap_3()
                .bg(p.amber_bg)
                .border_b_1()
                .border_color(p.line)
                .child(div().flex_1().min_w_0().text_color(p.amber).child(msg))
                .child(self.gbtn(("ban-ok", id as usize), None, ok_label, GBtn::Primary, false).on_click(cx.listener(move |this, _, w, cx| ok(this, w, cx))))
                .child(self.gbtn(("ban-no", id as usize), None, "Cancel", GBtn::Outline, false).on_click(cx.listener(move |this, _, w, cx| no(this, w, cx))))
        };

        let explain_banner = explain_confirm.map(|sql| {
            let line = sql.lines().next().unwrap_or("");
            let first = if line.chars().count() > 60 { format!("{}…", line.chars().take(60).collect::<String>()) } else { line.to_string() };
            let msg = format!(
                "Explain analyze really runs \"{first}\" and rolls it back. Anything it does outside the transaction stays: sequence values, notifications, calls to other systems. Run it?"
            );
            banner(
                msg,
                "Analyze",
                Box::new(move |this, _, cx| {
                    if let Some(req) = this.console_mut(id).and_then(|c| c.explain_confirm.take()) {
                        this.run_explain(id, req, cx);
                    }
                }),
                Box::new(move |this, _, cx| {
                    if let Some(c) = this.console_mut(id) {
                        c.explain_confirm = None;
                    }
                    cx.notify();
                }),
                cx,
            )
        });

        let fetch_more = active
            .and_then(|a| self.console_ref(id).and_then(|c| c.link.grids.get(a)))
            .filter(|g| !g.complete && g.closed.is_none())
            .and_then(|g| self.console_ref(id).and_then(|c| c.link.console).map(|console| (console, g.result)));
        // Results strip: Result, Messages and History on the left; summary, Copy and Export on the right.
        let messages_open = self.console_ref(id).is_some_and(|c| c.messages_open);
        let single = tab_labels.len() <= 1;
        let strip_btn = |key: (&'static str, usize), label: String, icon: Option<&str>, on: bool| {
            let b = self.gbtn(key, icon, &label, GBtn::Ghost, false);
            if on { b.bg(p.raised).text_color(p.text).font_weight(FontWeight::MEDIUM) } else { b }
        };
        let mut strip = div().h(px(38.)).flex_none().px(px(10.)).flex().items_center().gap(px(2.)).border_b_1().border_color(p.line).bg(p.panel);
        for (i, label) in tab_labels.into_iter().enumerate() {
            let label = if single { "Result".to_string() } else { label };
            strip = strip.child(strip_btn(("rtab", id as usize * 64 + i), label, None, active == Some(i) && !history_open && !messages_open).on_click(cx.listener(
                move |this, _, _, cx| {
                    if let Some(c) = this.console_mut(id) {
                        c.link.active = Some(i);
                        c.history_open = false;
                        c.messages_open = false;
                    }
                    cx.notify();
                },
            )));
        }
        let no_grids = active.is_none() && !messages_open && !history_open;
        if single && no_grids {
            strip = strip.child(strip_btn(("rtab-empty", id as usize), "Result".into(), None, true));
        } else if single && active.is_none() {
            strip = strip.child(strip_btn(("rtab-res", id as usize), "Result".into(), None, false).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(c) = this.console_mut(id) {
                    c.messages_open = false;
                    c.history_open = false;
                }
                cx.notify();
            })));
        }
        strip = strip
            .child(strip_btn(("rtab-out", id as usize), "Messages".into(), None, messages_open && !history_open).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(c) = this.console_mut(id) {
                    c.messages_open = true;
                    c.history_open = false;
                }
                cx.notify();
            })))
            .child(strip_btn(("rtab-hist", id as usize), "History".into(), Some("clock"), history_open).on_click(cx.listener(move |this, _, _, cx| this.toggle_history(id, cx))))
            .child(div().flex_1())
            .when_some(count_label, |d, l| d.child(div().text_size(px(12.)).text_color(p.t3).mr(px(8.)).child(format!("{l} · {}", summary.clone()))))
            .when(running, |d| d.child(div().text_color(p.green).mr(px(8.)).child("Running…")))
            .when_some(fetch_more, |d, (console, result)| {
                d.child(
                    div()
                        .id(("fetch-all", id as usize))
                        .mr(px(8.))
                        .cursor_pointer()
                        .text_color(p.accent)
                        .child("Fetch all rows")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.handle.fetch(console, result, Fetch::All);
                            cx.notify();
                        })),
                )
            })
            .child(ui::icon_button(&p, ("copy-result", id as usize), "copy", None).on_click(cx.listener(move |this, _, _, cx| this.copy_result(id, cx))))
            .child(ui::icon_button(&p, ("export-result", id as usize), "export", None).on_click(cx.listener(move |this, _, _, cx| this.export_result(id, cx))));

        let never_run = output_count == 0 && summary.is_empty() && !running;
        let results: AnyElement = if history_open {
            self.render_history(id, cx).into_any_element()
        } else if messages_open {
            self.render_output(id)
        } else if let (None, true) = (active, never_run) {
            let hint = |k: &str, t: &str| div().flex().items_center().gap(px(6.)).child(ui::kbd(&p, k)).child(div().text_color(p.t2).child(t.to_string()));
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .child(crate::assets::icon("term", 28.).text_color(p.t3))
                .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).child("Results appear here"))
                .child(
                    div()
                        .flex()
                        .gap(px(18.))
                        .mt(px(6.))
                        .child(hint("⌘↵", "Run statement"))
                        .child(hint("⌘E", "Explain"))
                        .child(hint("⌘K", "Search"))
                        .child(hint("⌘T", "New console")),
                )
                .into_any_element()
        } else if active.is_none() {
            div().size_full().flex().items_center().justify_center().text_color(p.t3).child("Statement ran. It returns no rows.").into_any_element()
        } else if let Some(gix) = active {
            let viewer = self.render_value_viewer(id, gix, cx);
            let note = closed_note.map(|n| div().px_3().py_1().text_xs().text_color(p.amber).bg(p.amber_bg).child(format!("This result was {n}. Run the statement again to see more rows.")));
            div()
                .size_full()
                .flex()
                .flex_col()
                .children(note)
                .child(div().flex_1().min_h_0().child(self.render_grid(id, gix, cx)))
                .children(viewer)
                .into_any_element()
        } else {
            self.render_output(id)
        };

        let body = if let Some(err) = open_error {
            div().p_6().text_color(p.red).child(format!("This console could not connect: {err}"))
        } else if !connected {
            div().p_6().text_color(p.t3).child("Connecting…")
        } else {
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(div().h(px(editor_h)).flex_none().child(Editor::new(&editor).h_full().bordered(false)))
                .child(self.splitter("split-editor", Split::Editor, false, cx))
                .child(strip)
                .child(div().flex_1().min_h_0().child(results))
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(toolbar)
            .children(explain_banner)
            .child(div().flex_1().min_h_0().child(body))
    }

    fn render_output(&self, id: u64) -> AnyElement {
        let p = self.pal;
        let Some(c) = self.console_ref(id) else { return div().into_any_element() };
        let mut list = div().id(("out", id as usize)).size_full().overflow_y_scroll().restrict_scroll_to_axis().p_2().flex().flex_col().gap_1();
        if c.link.output.is_empty() {
            return list
                .child(div().p_3().text_color(p.t3).child("Nothing run yet."))
                .into_any_element();
        }
        // Newest at the bottom, as in a terminal.
        for line in &c.link.output {
            let colour = match line.kind {
                OutKind::Ok => p.green,
                OutKind::Error => p.red,
                OutKind::Notice => p.purple,
                OutKind::Info => p.t3,
            };
            list = list.child(
                div()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .when(line.kind == OutKind::Error, |d| d.bg(p.amber_bg))
                    .child(div().text_color(if line.kind == OutKind::Ok { p.t2 } else { colour }).font_family(crate::theme::MONO).text_size(px(12.5)).child(line.text.clone()))
                    .when_some(line.detail.clone(), |d, t| d.child(div().text_xs().text_color(p.t2).font_family(crate::theme::MONO).child(t))),
            );
        }
        list.into_any_element()
    }

    fn render_history(&mut self, id: u64, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.pal;
        let Some(c) = self.console_ref(id) else { return div().id("hist-none") };
        let mut list = div().id(("hist", id as usize)).size_full().overflow_y_scroll().restrict_scroll_to_axis().flex().flex_col();
        if c.history.is_empty() {
            list = list.child(div().p_3().text_color(p.t3).child("Nothing in the history yet."));
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        for (i, e) in c.history.clone().into_iter().enumerate() {
            let sql = e.sql.clone();
            let first = e.sql.split_whitespace().collect::<Vec<_>>().join(" ");
            let detail = format!("{} · {} ms{}", age_text(now.saturating_sub(e.at)), e.duration_ms, e.rows.map(|r| format!(" · {r} {}", if r == 1 { "row" } else { "rows" })).unwrap_or_default());
            list = list.child(
                div()
                    .id(("hist-row", id as usize * 4096 + i))
                    .h(px(30.))
                    .flex_none()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .cursor_pointer()
                    .border_b_1()
                    .border_color(p.line2)
                    .hover(|d| d.bg(p.panel))
                    .child(div().size(px(7.)).flex_none().rounded_full().bg(if e.ok { p.green } else { p.red }))
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().font_family(crate::theme::MONO).text_size(px(12.5)).child(first))
                    .child(div().flex_none().text_size(px(12.)).text_color(p.t3).child(detail))
                    .on_click(cx.listener(move |this, _, window, cx| this.use_history_entry(id, sql.clone(), window, cx))),
            );
        }
        list
    }

    /// Replace the editor text with the formatted statements.
    pub(super) fn format_console(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.console_ref(id) else { return };
        let editor = c.editor.clone();
        let text = editor.read(cx).value().to_string();
        let formatted = crate::structure::format_sql(&text);
        if !formatted.is_empty() && formatted != text {
            editor.update(cx, |s, cx| s.set_value(formatted, window, cx));
        }
    }

    fn active_grid_text(&self, id: u64, sep: char) -> Option<(String, usize)> {
        let c = self.console_ref(id)?;
        let g = c.link.grids.get(c.link.active?)?;
        let quote = |t: &str| if sep == ',' && t.contains([',', '"', '\n']) { format!("\"{}\"", t.replace('"', "\"\"")) } else { t.to_string() };
        let mut out = g.columns.iter().map(|c| quote(&c.name)).collect::<Vec<_>>().join(&sep.to_string());
        for r in &g.rows {
            out.push('\n');
            out.push_str(&r.iter().map(|v| quote(&v.display().unwrap_or_default())).collect::<Vec<_>>().join(&sep.to_string()));
        }
        Some((out, g.rows.len()))
    }

    /// Copy the loaded rows of the shown result as tab-separated text.
    pub(super) fn copy_result(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some((text, n)) = self.active_grid_text(id, '\t') {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.set_status(format!("Copied {n} rows"));
        }
    }

    /// Save the loaded rows of the shown result as a CSV file.
    pub(super) fn export_result(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some((text, n)) = self.active_grid_text(id, ',') else { return };
        let dir = dirs_home();
        let rx = cx.prompt_for_new_path(&dir, Some("result.csv"));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(path))) = rx.await {
                let msg = match std::fs::write(&path, text) {
                    Ok(()) => format!("Exported {n} rows to {}", path.display()),
                    Err(e) => format!("Could not write {}: {e}", path.display()),
                };
                let _ = this.update(cx, |this, cx| { this.set_status(msg); cx.notify(); });
            }
        })
        .detach();
    }
}

fn dirs_home() -> std::path::PathBuf {
    std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from("/"))
}

/// "just now", "4 min ago", "3 h ago", "2 d ago".
pub(super) fn age_text(secs: u64) -> String {
    match secs {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", secs / 60),
        3600..=86_399 => format!("{} h ago", secs / 3600),
        _ => format!("{} d ago", secs / 86_400),
    }
}

/// `2026-12-18 14:03` in UTC; the history file stores seconds since the epoch.
pub(super) fn format_time(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02} UTC", rem / 3600, (rem % 3600) / 60)
}

#[allow(dead_code)]
fn _unused(_: &Tab, _: StmtState) {}

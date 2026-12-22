//! Several databases selected together in the Explorer: a page with their statistics, and one
//! dialog to drop them all.

use super::dialogs::AdminJob;
use super::tabs::OverviewTab;
use super::ui::Variant;
use super::*;
use crate::tree::NodeKind;
use olifant_catalog::admin::{self, Target};

/// The key of the overview tab that shows the databases selected together.
pub(super) const SELECTION_KEY: &str = "selection";

pub(crate) struct DropManyState {
    /// Every database to drop, in the order they were listed.
    pub names: Vec<String>,
    /// Those still to drop (the one in flight is already taken off).
    pub queue: Vec<String>,
    pub done: usize,
    /// Disconnect other sessions first (`with (force)`).
    pub force: bool,
    pub error: Option<String>,
    pub running: bool,
    /// Databases with open sessions among those selected.
    pub with_sessions: usize,
    /// The database this window is on was left out: Postgres cannot drop it from inside.
    pub left_out: Option<String>,
}

impl AppView {
    /// Names of the selected databases, in the order of the Explorer.
    pub(crate) fn multi_names(&self) -> Vec<String> {
        let Screen::Connected(c) = &self.screen else { return vec![] };
        self.multi.iter().filter_map(|k| c.tree.find(k).and_then(|n| n.db.clone())).collect()
    }

    /// Cmd/Ctrl-click adds or removes a database; shift-click selects the range from the last one.
    pub(crate) fn multi_click(&mut self, key: &str, shift: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Screen::Connected(c) = &self.screen else { return };
        let rows = c.tree.rows();
        let current = c.tree.selected.clone().filter(|k| rows.iter().any(|r| r.key == *k && r.kind == NodeKind::Database));
        let pos = |k: &str| rows.iter().position(|r| r.key == k);
        if shift {
            let anchor = self.multi_anchor.clone().or(current).unwrap_or_else(|| key.to_string());
            let (Some(a), Some(b)) = (pos(&anchor), pos(key)) else { return };
            let (lo, hi) = (a.min(b), a.max(b));
            self.multi = rows[lo..=hi].iter().filter(|r| r.kind == NodeKind::Database).map(|r| r.key.clone()).collect();
            self.multi_anchor = Some(anchor);
        } else {
            if self.multi.is_empty()
                && let Some(k) = current
            {
                self.multi.push(k);
            }
            match self.multi.iter().position(|k| k == key) {
                Some(i) => {
                    self.multi.remove(i);
                }
                None => self.multi.push(key.to_string()),
            }
            self.multi_anchor = Some(key.to_string());
        }
        if let Some(c) = self.connected_mut() {
            c.tree.select(key);
        }
        match self.multi.len() {
            0 => {}
            1 => {
                let k = self.multi.remove(0);
                self.multi_anchor = None;
                self.open_node(&k, false, window, cx);
            }
            _ => self.open_selection(window, cx),
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn open_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = format!("{} databases", self.multi.len());
        if let Screen::Connected(c) = &mut self.screen {
            for t in &mut c.tabs {
                if let TabKind::Overview(o) = &mut t.kind
                    && o.key == SELECTION_KEY
                {
                    o.title = title.clone();
                }
            }
        }
        let existing = self.tabs().iter().find(|t| matches!(&t.kind, TabKind::Overview(o) if o.key == SELECTION_KEY)).map(|t| t.id);
        match existing {
            Some(id) => self.activate_tab(Some(id), window, cx),
            None => {
                self.add_tab(TabKind::Overview(OverviewTab { key: SELECTION_KEY.into(), title }), cx);
            }
        }
    }

    // ---- dropping --------------------------------------------------------------------

    pub(crate) fn begin_drop_many(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let all = self.multi_names();
        let Screen::Connected(c) = &self.screen else { return };
        let current = c.tree.current_db().to_string();
        let names: Vec<String> = all.iter().filter(|n| **n != current).cloned().collect();
        if names.is_empty() {
            return;
        }
        let with_sessions = names.iter().filter(|n| c.databases.iter().any(|d| &d.name == *n && d.connections > 0)).count();
        self.overlay = Some(Overlay::DropMany(DropManyState {
            queue: vec![],
            names,
            done: 0,
            force: with_sessions > 0,
            error: None,
            running: false,
            with_sessions,
            left_out: all.contains(&current).then_some(current),
        }));
        cx.notify();
    }

    pub(crate) fn run_drop_many(&mut self, cx: &mut Context<Self>) {
        let Some(Overlay::DropMany(d)) = &mut self.overlay else { return };
        if d.running {
            return;
        }
        d.running = true;
        d.error = None;
        // Start over from what is left after an earlier failure.
        d.queue = d.names.clone();
        d.done = 0;
        self.drop_next(cx);
    }

    /// Drop the next database in the queue; each one is its own statement, run on the database the
    /// window is on (the dropped one's own connections are closed first).
    fn drop_next(&mut self, cx: &mut Context<Self>) {
        let (name, force, more) = match &mut self.overlay {
            Some(Overlay::DropMany(d)) if !d.queue.is_empty() => {
                let n = d.queue.remove(0);
                (n, d.force, !d.queue.is_empty())
            }
            _ => return,
        };
        let Screen::Connected(c) = &self.screen else { return };
        let (session, current) = (c.session, c.tree.current_db().to_string());
        let target = Target::Database { name: name.clone() };
        let sql = admin::drop_sql(&target, force);
        let request = self.handle.run_admin(session, &current, &sql, Some(&name));
        self.admin_job = Some(AdminJob { request, key: Tree::db_key(&name), target, new_name: None, in_use: false, continue_on: None, batch_more: more });
        cx.notify();
    }

    /// A drop in a batch finished. Returns true when the batch carries on or has ended, so the
    /// single-drop handling is skipped.
    pub(crate) fn drop_many_progress(&mut self, ok: Result<(), String>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(Overlay::DropMany(d)) = &mut self.overlay else { return false };
        match ok {
            Err(msg) => {
                let name = d.names.get(d.done).cloned().unwrap_or_default();
                d.error = Some(format!("Could not drop {name}: {msg}"));
                d.running = false;
                // Those already dropped are gone; start again from the rest next time.
                d.names.drain(..d.done);
                d.done = 0;
            }
            Ok(()) => {
                d.done += 1;
                if !d.queue.is_empty() {
                    self.drop_next(cx);
                    return true;
                }
                let n = d.done;
                self.overlay = None;
                self.multi.clear();
                self.multi_anchor = None;
                window.focus(&self.focus, cx);
                let id = self.tabs().iter().find(|t| matches!(&t.kind, TabKind::Overview(o) if o.key == SELECTION_KEY)).map(|t| t.id);
                if let Some(id) = id {
                    self.close_tab(id, window, cx);
                }
                self.set_status(format!("Dropped {n} database{}", if n == 1 { "" } else { "s" }));
            }
        }
        cx.notify();
        true
    }

    pub(crate) fn render_drop_many_dialog(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.pal;
        let Some(Overlay::DropMany(d)) = &self.overlay else { return div().into_any_element() };
        let n = d.names.len();
        let (running, done) = (d.running, d.done);
        let force = d.force;
        let shown = d.names.iter().take(8).cloned().collect::<Vec<_>>();
        let more = n.saturating_sub(shown.len());
        let body = div()
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(crate::assets::icon("warn", 18.).text_color(p.red))
                            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(format!("Drop {n} database{}?", if n == 1 { "" } else { "s" }))),
                    )
                    .child(div().mt(px(4.)).text_color(p.t2).child("This permanently deletes them and everything in them. It cannot be undone.")),
            )
            .child(
                div()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.panel)
                    .flex()
                    .flex_col()
                    .font_family(theme::MONO)
                    .children(shown.into_iter().map(|s| div().child(s)))
                    .when(more > 0, |x| x.child(div().text_color(p.t3).child(format!("and {more} more")))),
            )
            .when_some(d.left_out.clone(), |x, db| {
                x.child(ui::banner(&p).child(div().child(format!("{db} is left out: this window is using it, and Postgres cannot drop a database from inside it."))))
            })
            .when(d.with_sessions > 0, |x| {
                x.child(
                    div()
                        .id("dm-force")
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .cursor_pointer()
                        .child(
                            div()
                                .size(px(16.))
                                .rounded(px(4.))
                                .border_1()
                                .border_color(if force { p.accent } else { p.line })
                                .bg(if force { p.accent } else { p.bg })
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(force, |c| c.child(crate::assets::icon("check", 12.).text_color(p.accent_fg))),
                        )
                        .child(format!("Disconnect the sessions open on {} of them first", d.with_sessions))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(Overlay::DropMany(d)) = &mut this.overlay {
                                d.force = !d.force;
                            }
                            cx.notify();
                        })),
                )
            })
            .when_some(d.error.clone(), |x, e| x.child(div().text_size(px(12.)).text_color(p.red).child(e)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .when(running, |x| x.child(div().flex_1().text_color(p.t3).child(format!("Dropped {done} of {n}…"))))
                    .child(ui::button(&p, "dm-cancel", None, "Cancel", Variant::Outline, running).on_click(cx.listener(|this, _, window, cx| this.close_overlay(window, cx))))
                    .child(ui::button(&p, "dm-ok", None, "OK", Variant::Danger, running).on_click(cx.listener(|this, _, _, cx| this.run_drop_many(cx)))),
            );
        ui::dialog(&p, 500., body).into_any_element()
    }
}

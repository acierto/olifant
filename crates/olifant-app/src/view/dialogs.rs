//! Rename and Drop dialogs (spec: "Rename dialog", "Drop dialog", "The database the window is
//! using", "After the statement runs"). Each shows the exact statement before anything runs.

use super::ui::{self, Variant};
use super::*;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use olifant_catalog::admin::{self, DropRules, Target};

pub(crate) struct RenameState {
    pub key: String,
    pub target: Target,
    pub input: Entity<InputState>,
    pub error: Option<String>,
    pub running: bool,
    /// The window is on this database, so the statement goes through another one.
    pub in_use: bool,
}

pub(crate) struct DropState {
    pub key: String,
    pub target: Target,
    pub check: bool,
    pub typed: Entity<InputState>,
    pub rules: DropRules,
    pub error: Option<String>,
    pub running: bool,
    pub in_use: bool,
    pub open_connections: usize,
}

/// What an admin statement in flight will do when it finishes.
pub(crate) struct AdminJob {
    pub request: RequestId,
    pub key: String,
    pub target: Target,
    pub new_name: Option<String>,
    pub in_use: bool,
    /// For the database in use: the database the window continues on afterwards.
    pub continue_on: Option<String>,
    /// More databases of a batch drop follow: skip the refresh until the last one.
    pub batch_more: bool,
}

impl RenameState {
    fn new_name(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    pub(crate) fn sql(&self, cx: &App) -> Option<String> {
        admin::rename_sql(&self.target, &self.new_name(cx))
    }

    fn invalid(&self, cx: &App) -> bool {
        let n = self.new_name(cx);
        n.is_empty() || n == self.target.name() || admin::too_long(&n) || self.running
    }
}

impl DropState {
    pub(crate) fn sql(&self) -> String {
        admin::drop_sql(&self.target, self.check)
    }

    fn blocked(&self, cx: &App) -> bool {
        if self.running {
            return true;
        }
        if self.rules.checkbox_required && !self.check {
            return true;
        }
        self.rules.type_name && self.typed.read(cx).value().as_ref() != self.target.name()
    }
}

impl AppView {
    fn is_current_db(&self, t: &Target) -> bool {
        match (&self.screen, t) {
            (Screen::Connected(c), Target::Database { name }) => c.tree.current_db() == name,
            _ => false,
        }
    }

    pub(crate) fn begin_rename_dialog(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.target_for(key) else { return };
        if !target.can_rename() {
            return;
        }
        let name = target.name().to_string();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } => this.run_rename(window, cx),
            InputEvent::Change => {
                if let Some(Overlay::Rename(r)) = &mut this.overlay {
                    r.error = None;
                }
                cx.notify()
            }
            _ => {}
        })
        .detach();
        input.update(cx, |s, cx| s.focus(window, cx));
        cx.spawn_in(window, async move |_this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(120)).await;
            let _ = cx.update(|window, cx| window.dispatch_action(Box::new(gpui_kit::component::input::SelectAll), cx));
        })
        .detach();
        let in_use = self.is_current_db(&target);
        self.overlay = Some(Overlay::Rename(RenameState { key: key.into(), target, input, error: None, running: false, in_use }));
        cx.notify();
    }

    pub(crate) fn begin_drop_dialog(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.target_for(key) else { return };
        let (connections, objects) = match &self.screen {
            Screen::Connected(c) => {
                let conns = match &target {
                    Target::Database { name } => c.databases.iter().find(|d| &d.name == name).map(|d| d.connections as usize).unwrap_or(0),
                    _ => 0,
                };
                (conns, c.tree.object_count(key).unwrap_or(0))
            }
            _ => return,
        };
        let rules = admin::drop_rules(&target, connections, objects);
        let typed = cx.new(|cx| InputState::new(window, cx).placeholder(format!("Type {} to confirm", target.name())));
        cx.subscribe_in(&typed, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } => this.run_drop(window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        })
        .detach();
        if rules.type_name {
            typed.update(cx, |s, cx| s.focus(window, cx));
        }
        let in_use = self.is_current_db(&target);
        self.overlay = Some(Overlay::Drop(DropState {
            key: key.into(),
            target,
            check: connections > 0 || objects > 0,
            typed,
            rules,
            error: None,
            running: false,
            in_use,
            open_connections: connections,
        }));
        cx.notify();
    }

    pub(crate) fn run_rename(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Rename(r)) = &mut self.overlay else { return };
        if r.invalid(cx) {
            return;
        }
        let Some(sql) = r.sql(cx) else { return };
        r.running = true;
        let (key, target, in_use, new_name) = (r.key.clone(), r.target.clone(), r.in_use, r.new_name(cx));
        self.start_admin(key, target, Some(new_name), in_use, sql, cx);
    }

    pub(crate) fn run_drop(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Drop(d)) = &mut self.overlay else { return };
        if d.blocked(cx) {
            return;
        }
        d.running = true;
        let (key, target, in_use, sql) = (d.key.clone(), d.target.clone(), d.in_use, d.sql());
        self.start_admin(key, target, None, in_use, sql, cx);
    }

    fn start_admin(&mut self, key: String, target: Target, new_name: Option<String>, in_use: bool, sql: String, cx: &mut Context<Self>) {
        let Screen::Connected(c) = &self.screen else { return };
        let session = c.session;
        let current = c.tree.current_db().to_string();
        let target_db = match self.screen_node_db(&key) {
            Some(db) => db,
            None => current.clone(),
        };
        let mut continue_on = None;
        let request = if in_use {
            // Postgres refuses to touch the database a session is on: leave it, run the statement
            // on another database of the server, and continue afterwards.
            let via = c.databases.iter().map(|d| d.name.clone()).find(|n| *n != current).unwrap_or_else(|| "postgres".into());
            let profile = c.profile.clone();
            let password = c.password.clone();
            continue_on = Some(match &new_name {
                Some(n) => n.clone(),
                None => via.clone(),
            });
            self.handle.disconnect(session);
            self.handle.run_admin_oneoff(profile, password, &via, &sql)
        } else {
            let close = match &target {
                Target::Database { name } => Some(name.clone()),
                _ => None,
            };
            let via_db = if close.is_some() { current } else { target_db };
            self.handle.run_admin(session, &via_db, &sql, close.as_deref())
        };
        self.admin_job = Some(AdminJob { request, key, target, new_name, in_use, continue_on, batch_more: false });
        cx.notify();
    }

    fn screen_node_db(&self, key: &str) -> Option<String> {
        match &self.screen {
            Screen::Connected(c) => c.tree.find(key).and_then(|n| n.db.clone()),
            _ => None,
        }
    }

    /// The statement finished: show the server's error in the dialog, or apply the change everywhere.
    pub(crate) fn on_admin_done(&mut self, request: RequestId, sql: String, result: Result<u64, String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.plan_fix_done(request, &result, cx) {
            return;
        }
        let Some(job) = self.admin_job.take_if(|j| j.request == request) else { return };
        if matches!(self.overlay, Some(Overlay::DropMany(_))) {
            let ok = result.clone().map(|_| ());
            if ok.is_ok() {
                self.after_admin(job, &sql, *result.as_ref().unwrap_or(&0), window, cx);
            }
            self.drop_many_progress(ok, window, cx);
            return;
        }
        match result {
            Err(msg) => {
                match &mut self.overlay {
                    Some(Overlay::Rename(r)) => {
                        r.error = Some(msg);
                        r.running = false;
                    }
                    Some(Overlay::Drop(d)) => {
                        d.error = Some(msg);
                        d.running = false;
                    }
                    _ => {}
                }
                // A one-off run already left the session; bring the window back.
                if job.in_use {
                    self.reconnect_current(None, cx);
                }
            }
            Ok(ms) => {
                self.overlay = None;
                window.focus(&self.focus, cx);
                self.after_admin(job, &sql, ms, window, cx);
            }
        }
        cx.notify();
    }

    fn after_admin(&mut self, job: AdminJob, sql: &str, ms: u64, window: &mut Window, cx: &mut Context<Self>) {
        let word = job.target.kind_word();
        let status = match &job.new_name {
            Some(n) => format!("Renamed {word} to {n}"),
            None => format!("Dropped {word} {}", job.target.name()),
        };
        if let Screen::Connected(c) = &self.screen {
            let db = c.tree.current_db().to_string();
            self.handle.log_statement(&c.profile, &db, sql, ms, None, None);
        }
        // The database the window was using: continue on another one.
        if job.in_use {
            self.reconnect_current(job.continue_on.clone(), cx);
            if let Some(new) = &job.new_name {
                // The saved profile points at the old name.
                if let Some(mut p) = self.store.list().iter().find(|p| Some(&p.database) == Some(&job.target.name().to_string())).cloned() {
                    p.database = new.clone();
                    let _ = self.store.update(p, None);
                }
            }
            self.pending_status = Some(status);
            return;
        }
        self.apply_admin_to_tabs(&job, window, cx);
        if job.batch_more {
            return;
        }
        // Re-read what the change touched.
        let reqs = match &mut self.screen {
            Screen::Connected(c) => {
                let mut v = vec![];
                let anchor = match &job.target {
                    Target::Database { .. } => "server".to_string(),
                    Target::Role { .. } => "server/Roles".to_string(),
                    Target::Extension { .. } => c.tree.find(&job.key).and_then(|n| n.db.clone()).map(|d| Tree::db_key(&d)).unwrap_or_default(),
                    Target::Schema { .. } => c.tree.find(&job.key).and_then(|n| n.db.clone()).map(|d| Tree::db_key(&d)).unwrap_or_default(),
                    Target::Column { .. } => c.tree.parent_key(&job.key).unwrap_or_default(),
                    _ => {
                        // Objects: re-read their schema.
                        let mut k = c.tree.parent_key(&job.key);
                        while let Some(key) = k.clone() {
                            if c.tree.find(&key).is_some_and(|n| n.kind == crate::tree::NodeKind::Schema) {
                                break;
                            }
                            k = c.tree.parent_key(&key);
                        }
                        k.unwrap_or_default()
                    }
                };
                if !anchor.is_empty() {
                    v.extend(c.tree.refresh(&anchor));
                }
                if matches!(job.target, Target::Database { .. }) {
                    // The server refresh already includes the connected databases.
                }
                v.push(crate::tree::Request::Databases { refresh: true });
                v.push(crate::tree::Request::Activity);
                v
            }
            _ => vec![],
        };
        self.dispatch(reqs);
        self.set_status(status);
        // After a rename the item lives under a new key: open it once the tree has it.
        if job.new_name.is_some() {
            self.pending_open = Some((job.target.clone(), job.new_name.clone().unwrap_or_default()));
        }
        cx.notify();
    }

    // ---- rendering -------------------------------------------------------------------

    fn statement_box(&self, sql: &str) -> Div {
        let p = self.pal;
        div()
            .px(px(10.))
            .py(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.line)
            .bg(p.panel)
            .flex()
            .flex_col()
            .overflow_hidden()
            .children(ui::sql_lines(&p, sql))
    }

    pub(crate) fn render_rename_dialog(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.pal;
        let Some(Overlay::Rename(r)) = &self.overlay else { return div().into_any_element() };
        let sql = r.sql(cx).unwrap_or_default();
        let new_name = r.new_name(cx);
        let word = r.target.kind_word();
        let invalid = r.invalid(cx);
        let too_long = admin::too_long(&new_name);
        let quoted = !new_name.is_empty() && admin::needs_quoting(&new_name) && !too_long;
        let body = div()
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(format!("Rename {word}")))
                    .child(div().mt(px(2.)).text_color(p.t2).child(format!("Current name: {}", r.target.name()))),
            )
            .when(r.in_use, |d| {
                d.child(ui::banner(&p).child(div().child(format!(
                    "This window is using {}. Postgres cannot rename a database from inside it, so Olifant runs this through another database and reconnects.",
                    r.target.name()
                ))))
            })
            .child(ui::labelled(
                &p,
                "New name",
                ui::input_box(&p).font_family(theme::MONO).child(Input::new(&r.input).appearance(false).cleanable(false)),
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(ui::labelled(&p, "Statement that will run", self.statement_box(&sql)))
                    .when(quoted, |d| {
                        d.child(div().text_size(px(12.)).text_color(p.t3).child("This name will be quoted, because it has capitals, spaces or special characters."))
                    })
                    .when(too_long, |d| d.child(div().text_size(px(12.)).text_color(p.red).child("Postgres names can be at most 63 characters.")))
                    .when_some(r.error.clone(), |d, e| d.child(div().text_size(px(12.)).text_color(p.red).child(e))),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(ui::button(&p, "rn-cancel", None, "Cancel", Variant::Outline, false).on_click(cx.listener(|this, _, window, cx| this.close_overlay(window, cx))))
                    .child(ui::button(&p, "rn-ok", None, "Rename", Variant::Primary, invalid).on_click(cx.listener(|this, _, window, cx| this.run_rename(window, cx)))),
            );
        ui::dialog(&p, 500., body).into_any_element()
    }

    pub(crate) fn render_drop_dialog(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.pal;
        let Some(Overlay::Drop(d)) = &self.overlay else { return div().into_any_element() };
        let word = d.target.kind_word();
        let name = d.target.name().to_string();
        let sql = d.sql();
        let blocked = d.blocked(cx);
        let mut warn = format!("This permanently deletes the {word}.");
        if matches!(d.target, Target::Database { .. }) {
            warn = format!("This permanently deletes the {word} and everything in it.");
        }
        let tail = if matches!(d.target, Target::Column { .. }) { " and its data" } else { "" };
        let warn = format!("{}{tail} It cannot be undone.", warn.trim_end_matches('.'));
        let checkbox = d.rules.checkbox.clone();
        let checked = d.check;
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
                            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(format!("Drop {word} {name}?"))),
                    )
                    .child(div().mt(px(4.)).text_color(p.t2).child(warn)),
            )
            .when(d.in_use, |x| {
                x.child(ui::banner(&p).child(div().child(format!(
                    "This window is using {name}. Olifant closes its tabs for this database and runs the statement through another one."
                ))))
            })
            .when_some(checkbox, |x, label| {
                x.child(
                    div()
                        .id("drop-check")
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .cursor_pointer()
                        .child(
                            div()
                                .size(px(16.))
                                .rounded(px(4.))
                                .border_1()
                                .border_color(if checked { p.accent } else { p.line })
                                .bg(if checked { p.accent } else { p.bg })
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(checked, |c| c.child(crate::assets::icon("check", 12.).text_color(p.accent_fg))),
                        )
                        .child(label)
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(Overlay::Drop(d)) = &mut this.overlay {
                                d.check = !d.check;
                            }
                            cx.notify();
                        })),
                )
            })
            .when(d.rules.type_name, |x| {
                x.child(ui::labelled(
                    &p,
                    &format!("Type {name} to confirm"),
                    ui::input_box(&p).font_family(theme::MONO).child(Input::new(&d.typed).appearance(false).cleanable(false)),
                ))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(ui::labelled(&p, "Statement that will run", self.statement_box(&sql)))
                    .when_some(d.error.clone(), |x, e| x.child(div().text_size(px(12.)).text_color(p.red).child(e))),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(ui::button(&p, "dr-cancel", None, "Cancel", Variant::Outline, false).on_click(cx.listener(|this, _, window, cx| this.close_overlay(window, cx))))
                    .child(ui::button(&p, "dr-ok", None, "OK", Variant::Danger, blocked).on_click(cx.listener(|this, _, window, cx| this.run_drop(window, cx)))),
            );
        ui::dialog(&p, 500., body).into_any_element()
    }

    pub(crate) fn close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.overlay = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }
}

impl AppView {
    /// Remove a saved connection (never the database). An open one is closed first.
    pub(crate) fn confirm_delete_conn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::DeleteConn { id, name, .. }) = self.overlay.take() else { return };
        self.close_profile_connection(&id, cx);
        match self.store.delete(&id) {
            Ok(()) => self.set_status(format!("Deleted connection {name}")),
            Err(e) => self.banner = Some(e.to_string()),
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(crate) fn render_delete_conn_dialog(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.pal;
        let Some(Overlay::DeleteConn { name, live, .. }) = &self.overlay else { return div().into_any_element() };
        let (name, live) = (name.clone(), *live);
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
                            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(format!("Delete connection {name}?"))),
                    )
                    .child(div().mt(px(4.)).text_color(p.t2).child("This removes the saved connection from Olifant. The database itself is not touched.")),
            )
            .when(live, |x| x.child(ui::banner(&p).child(div().child("You are connected to it now. Olifant disconnects first."))))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(ui::button(&p, "dc-cancel", None, "Cancel", Variant::Outline, false).on_click(cx.listener(|this, _, window, cx| this.close_overlay(window, cx))))
                    .child(ui::button(&p, "dc-ok", None, "Delete connection", Variant::Danger, false).on_click(cx.listener(|this, _, window, cx| this.confirm_delete_conn(window, cx)))),
            );
        ui::dialog(&p, 500., body).into_any_element()
    }
}

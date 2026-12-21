//! Table view tabs: the rows of a table with a server-side filter and sort,
//! and editing with a guarded submit.

use super::link::Link;
use crate::structure::format_change;
use super::tabs::TabKind;
use super::ui::{self, Variant};
use super::*;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use olifant_catalog::ObjectKind;
use olifant_edit::{ChangeSet, NewValue, Order, TableModel, select_sql};
use olifant_engine::console::ConsoleEvent;
use olifant_engine::edit::Applied;
use olifant_engine::value::Value;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TableView {
    Data,
    Structure,
    Ddl,
}

pub(super) struct CellEdit {
    pub row: usize,
    pub col: usize,
    pub input: Entity<InputState>,
}

pub(super) struct TableTab {
    pub db: String,
    pub schema: String,
    pub table: String,
    pub oid: u32,
    pub kind: ObjectKind,
    pub link: Link,
    pub model: Option<Result<TableModel, String>>,
    pub model_request: Option<RequestId>,
    pub filter: Entity<InputState>,
    pub filter_error: Option<String>,
    pub order: Vec<(String, Order)>,
    pub changes: ChangeSet,
    pub edit: Option<CellEdit>,
    pub preview_open: bool,
    pub submit_request: Option<RequestId>,
    pub submit_error: Option<String>,
    pub confirm_submit: bool,
    pub message: Option<String>,
    pub view: TableView,
    pub ddl: Option<Result<String, String>>,
    pub ddl_request: Option<RequestId>,
}

impl TableTab {
    fn editable_model(&self, read_only_profile: bool) -> Result<&TableModel, String> {
        if read_only_profile {
            return Err("This connection is read-only.".into());
        }
        match &self.model {
            None => Err("Loading the table definition…".into()),
            Some(Err(e)) => Err(e.clone()),
            Some(Ok(m)) => match &m.read_only {
                Some(r) => Err(format!("Read-only: {r}.")),
                None => Ok(m),
            },
        }
    }
}

impl AppView {
    pub(super) fn open_table_tab(&mut self, db: String, schema: String, table: String, oid: u32, kind: ObjectKind, window: &mut Window, cx: &mut Context<Self>) {
        // One tab per table.
        let existing = self
            .tabs()
            .iter()
            .find(|t| matches!(&t.kind, TabKind::Table(x) if x.oid == oid && x.db == db))
            .map(|t| t.id);
        if let Some(id) = existing {
            self.activate_tab(Some(id), window, cx);
            return;
        }
        let Some(session) = self.session_id() else { return };
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter, e.g. total > 100 and status = 'paid'"));
        cx.subscribe_in(&filter, window, |this, _state, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                let tab = this.tabs().iter().find(|t| this.is_active(t.id) && matches!(t.kind, TabKind::Table(_))).map(|t| t.id);
                if let Some(id) = tab {
                    this.reload_table(id, window, cx);
                }
            }
        })
        .detach();
        let request = self.handle.open_console(session, Some(&db));
        let mut link = Link::default();
        link.open_request = Some(request);
        self.add_tab(
            TabKind::Table(Box::new(TableTab {
                db,
                schema,
                table,
                oid,
                kind,
                link,
                model: None,
                model_request: None,
                filter,
                filter_error: None,
                order: vec![],
                changes: ChangeSet::new(),
                edit: None,
                preview_open: false,
                submit_request: None,
                submit_error: None,
                confirm_submit: false,
                message: None,
                view: TableView::Data,
                ddl: None,
                ddl_request: None,
            })),
            cx,
        );
    }

    /// Switch the Data, Structure or DDL view of the tab for a tree item.
    pub(crate) fn set_table_view(&mut self, key: &str, view: TableView, cx: &mut Context<Self>) {
        let oid = match &self.screen {
            Screen::Connected(c) => c.tree.find(key).and_then(|n| n.oid),
            _ => None,
        };
        let Some(oid) = oid else { return };
        let id = self.tabs().iter().find(|t| matches!(&t.kind, TabKind::Table(x) if x.oid == oid)).map(|t| t.id);
        if let Some(id) = id {
            self.select_view(id, view, cx);
        }
    }

    pub(super) fn table_mut(&mut self, id: u64) -> Option<&mut TableTab> {
        match &mut self.tab_mut(id)?.kind {
            TabKind::Table(t) => Some(t),
            _ => None,
        }
    }

    pub(super) fn table_ref(&self, id: u64) -> Option<&TableTab> {
        match &self.tab(id)?.kind {
            TabKind::Table(t) => Some(t),
            _ => None,
        }
    }

    // ---- events ---------------------------------------------------------------------

    pub(super) fn table_event(&mut self, id: u64, ev: ConsoleEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            ConsoleEvent::Opened { console, .. } => {
                let handle = self.handle.clone();
                let Some(t) = self.table_mut(id) else { return };
                t.model_request = Some(handle.load_table_model_by_oid(console, t.oid));
                self.reload_table(id, window, cx);
            }
            ConsoleEvent::TableModel { request, result, .. } => {
                if let Some(t) = self.table_mut(id)
                    && t.model_request == Some(request)
                {
                    t.model_request = None;
                    t.model = Some(result);
                }
            }
            ConsoleEvent::SubmitDone { request, result, .. } => {
                let Some(t) = self.table_mut(id) else { return };
                if t.submit_request != Some(request) {
                    return;
                }
                t.submit_request = None;
                match result {
                    Ok(applied) => {
                        t.submit_error = None;
                        t.message = Some(format!("Saved {} change{}.", applied.len(), if applied.len() == 1 { "" } else { "s" }));
                        self.apply_submitted(id, applied);
                    }
                    Err(f) => {
                        t.submit_error = Some(match f.row {
                            Some(r) => format!("Nothing was saved. Row {}: {}", r + 1, f.message),
                            None => format!("Nothing was saved. {}", f.message),
                        });
                    }
                }
            }
            _ => {}
        }
    }

    /// Put the rows the server returned into the grid and clear the pending changes.
    fn apply_submitted(&mut self, id: u64, applied: Vec<Applied>) {
        let Some(t) = self.table_mut(id) else { return };
        let Some(g) = t.link.grids.first_mut() else { return };
        let mut removed: Vec<usize> = vec![];
        for a in applied {
            let values: Vec<Value> = a
                .values
                .iter()
                .zip(g.columns.iter())
                .map(|(v, c)| Value::from_text(&c.ty, v.as_deref()))
                .collect();
            match a.kind {
                olifant_edit::Kind::Update => {
                    if let Some(r) = g.rows.get_mut(a.row as usize) {
                        *r = values;
                    }
                }
                olifant_edit::Kind::Delete => removed.push(a.row as usize),
                olifant_edit::Kind::Insert => g.rows.push(values),
            }
        }
        removed.sort_unstable_by(|a, b| b.cmp(a));
        for r in removed {
            if r < g.rows.len() {
                g.rows.remove(r);
            }
        }
        g.selected = None;
        t.changes.revert_all();
        t.edit = None;
        t.preview_open = false;
        t.confirm_submit = false;
    }

    // ---- loading --------------------------------------------------------------------------

    pub(super) fn reload_table(&mut self, id: u64, _window: &mut Window, cx: &mut Context<Self>) {
        let filter = match self.table_ref(id) {
            Some(t) => t.filter.read(cx).value().to_string(),
            None => return,
        };
        let Some(t) = self.table_mut(id) else { return };
        let Some(console) = t.link.console else { return };
        if !t.changes.is_empty() {
            t.message = Some("Submit or revert the pending changes before loading again.".into());
            cx.notify();
            return;
        }
        match select_sql(&t.schema, &t.table, Some(&filter), &t.order) {
            Ok(sql) => {
                t.filter_error = None;
                t.message = None;
                t.edit = None;
                t.link.last_run = vec![sql.clone()];
                self.handle.run(console, vec![sql], true);
            }
            Err(e) => t.filter_error = Some(e.to_string()),
        }
        cx.notify();
    }

    pub(super) fn sort_by(&mut self, id: u64, col: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.table_mut(id) else { return };
        let Some(name) = t.link.grids.first().and_then(|g| g.columns.get(col)).map(|c| c.name.clone()) else { return };
        // Ascending, then descending, then unsorted.
        t.order = match t.order.iter().find(|(c, _)| *c == name).map(|(_, o)| *o) {
            None => vec![(name, Order::Asc)],
            Some(Order::Asc) => vec![(name, Order::Desc)],
            Some(Order::Desc) => vec![],
        };
        self.reload_table(id, window, cx);
    }

    // ---- editing ----------------------------------------------------------------------------

    pub(super) fn has_open_edit(&self, id: u64) -> bool {
        self.table_ref(id).is_some_and(|t| t.edit.is_some())
    }

    fn profile_read_only(&self) -> bool {
        self.profile().is_some_and(|p| p.read_only)
    }

    pub(super) fn begin_cell_edit(&mut self, id: u64, gix: usize, row: usize, col: usize, window: &mut Window, cx: &mut Context<Self>) {
        let read_only = self.profile_read_only();
        let current = self.cell_text(id, gix, row, col).unwrap_or_default();
        let Some(t) = self.table_mut(id) else { return };
        match t.editable_model(read_only) {
            Ok(m) => {
                if let Some(meta) = m.columns.get(col)
                    && let Some(reason) = meta.read_only_reason()
                {
                    t.message = Some(format!("Column \"{}\" is {reason}.", meta.name));
                    cx.notify();
                    return;
                }
            }
            Err(e) => {
                t.message = Some(e);
                cx.notify();
                return;
            }
        }
        let input = cx.new(|cx| InputState::new(window, cx).default_value(current));
        cx.subscribe_in(&input, window, move |this, _state, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.commit_cell_edit(id, window, cx);
            }
        })
        .detach();
        input.update(cx, |s, cx| s.focus(window, cx));
        t.edit = Some(CellEdit { row, col, input });
        cx.notify();
    }

    pub(super) fn cancel_cell_edit(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = self.table_mut(id) {
            t.edit = None;
        }
        window.focus(&self.grid_focus, cx);
        cx.notify();
    }

    pub(super) fn commit_cell_edit(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.table_mut(id).and_then(|t| t.edit.take()) else { return };
        let value = edit.input.read(cx).value().to_string();
        self.set_cell(id, edit.row, edit.col, NewValue::Text(value));
        window.focus(&self.grid_focus, cx);
        cx.notify();
    }

    fn original_row(&self, id: u64, row: usize) -> Option<Vec<Option<String>>> {
        let t = self.table_ref(id)?;
        let g = t.link.grids.first()?;
        Some(g.rows.get(row)?.iter().map(|v| v.display()).collect())
    }

    fn set_cell(&mut self, id: u64, row: usize, col: usize, value: NewValue) {
        let original = self.original_row(id, row);
        let read_only = self.profile_read_only();
        let Some(t) = self.table_mut(id) else { return };
        let loaded = t.link.grids.first().map(|g| g.rows.len()).unwrap_or(0);
        let model = match t.editable_model(read_only) {
            Ok(m) => m.clone(),
            Err(e) => {
                t.message = Some(e);
                return;
            }
        };
        let res = if row < loaded {
            match original {
                Some(o) => t.changes.edit(&model, row as u64, &o, col, value),
                None => return,
            }
        } else {
            t.changes.set_new_cell(&model, row - loaded, col, value)
        };
        t.message = res.err().map(|e| e.to_string());
        t.submit_error = None;
    }

    pub(super) fn set_selected_cell(&mut self, id: u64, value: NewValue, cx: &mut Context<Self>) {
        let sel = self.table_ref(id).and_then(|t| t.link.grids.first()).and_then(|g| g.selected);
        if let Some((r, c)) = sel {
            self.set_cell(id, r, c, value);
        }
        cx.notify();
    }

    pub(super) fn add_row(&mut self, id: u64, cx: &mut Context<Self>) {
        let read_only = self.profile_read_only();
        let Some(t) = self.table_mut(id) else { return };
        let model = match t.editable_model(read_only) {
            Ok(m) => m.clone(),
            Err(e) => {
                t.message = Some(e);
                cx.notify();
                return;
            }
        };
        match t.changes.add_row(&model) {
            Ok(n) => {
                let loaded = t.link.grids.first().map(|g| g.rows.len()).unwrap_or(0);
                if let Some(g) = t.link.grids.first_mut() {
                    g.selected = Some((loaded + n, 0));
                    g.scroll.scroll_to_item(loaded + n, ScrollStrategy::Nearest);
                }
            }
            Err(e) => t.message = Some(e.to_string()),
        }
        cx.notify();
    }

    /// Delete key in the grid: marks a loaded row for deletion, or drops a new row.
    pub(super) fn table_delete_key(&mut self, id: u64, _gix: usize, sel: Option<(usize, usize)>, cx: &mut Context<Self>) -> bool {
        if self.table_ref(id).is_none() {
            return false;
        }
        let Some((row, _)) = sel else { return true };
        self.delete_row(id, row, cx);
        true
    }

    pub(super) fn delete_row(&mut self, id: u64, row: usize, cx: &mut Context<Self>) {
        let original = self.original_row(id, row);
        let read_only = self.profile_read_only();
        let Some(t) = self.table_mut(id) else { return };
        let loaded = t.link.grids.first().map(|g| g.rows.len()).unwrap_or(0);
        let model = match t.editable_model(read_only) {
            Ok(m) => m.clone(),
            Err(e) => {
                t.message = Some(e);
                cx.notify();
                return;
            }
        };
        if row >= loaded {
            t.changes.remove_new_row(row - loaded);
        } else if t.changes.is_deleted(row as u64) {
            t.changes.undelete(row as u64);
        } else if let Some(o) = original {
            t.message = t.changes.delete(&model, row as u64, &o).err().map(|e| e.to_string());
        }
        cx.notify();
    }

    pub(super) fn revert_all(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(t) = self.table_mut(id) {
            t.changes.revert_all();
            t.edit = None;
            t.submit_error = None;
            t.confirm_submit = false;
            t.message = None;
        }
        cx.notify();
    }

    pub(super) fn submit_table(&mut self, id: u64, confirmed: bool, cx: &mut Context<Self>) {
        let production = self.profile().is_some_and(|p| p.production);
        let read_only = self.profile_read_only();
        let handle = self.handle.clone();
        let Some(t) = self.table_mut(id) else { return };
        let Some(console) = t.link.console else { return };
        let model = match t.editable_model(read_only) {
            Ok(m) => m.clone(),
            Err(e) => {
                t.message = Some(e);
                cx.notify();
                return;
            }
        };
        if production && !confirmed {
            t.confirm_submit = true;
            cx.notify();
            return;
        }
        match t.changes.statements(&model) {
            Ok(st) if !st.is_empty() => {
                t.confirm_submit = false;
                t.submit_error = None;
                t.message = Some("Saving…".into());
                t.submit_request = Some(handle.submit_changes(console, st));
            }
            Ok(_) => {}
            Err(e) => t.submit_error = Some(e.to_string()),
        }
        cx.notify();
    }

    pub(super) fn allow_match_all(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(t) = self.table_mut(id)
            && let Some(Ok(m)) = t.model.take()
        {
            t.model = Some(Ok(m.with_match_all()));
        }
        cx.notify();
    }

    // ---- rendering ----------------------------------------------------------------------------

    pub(super) fn render_table_tab(&mut self, id: u64, _window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let read_only_profile = self.profile_read_only();
        let production = self.profile().is_some_and(|p| p.production);
        let Some(t) = self.table_ref(id) else { return div() };
        let filter = t.filter.clone();
        let (edited, inserted, deleted) = t.changes.counts();
        let pending = edited + inserted + deleted;
        let editable = t.editable_model(read_only_profile).map(|_| ());
        let no_key = matches!(&t.model, Some(Ok(m)) if m.read_only.as_deref().is_some_and(|r| r.contains("no primary key")));
        let open_error = t.link.open_error.clone();
        let connected = t.link.is_open();
        let message = t.message.clone();
        let filter_error = t.filter_error.clone();
        let submit_error = t.submit_error.clone();
        let confirm = t.confirm_submit;
        let saving = t.submit_request.is_some();
        let preview_open = t.preview_open;
        let running = t.link.running.is_some();
        let has_grid = !t.link.grids.is_empty();
        let count_label = t.link.grids.first().map(|g| g.count_label());
        let incomplete = t.link.grids.first().is_some_and(|g| !g.complete && g.closed.is_none());
        let empty_rows = t.link.grids.first().is_some_and(|g| g.rows.is_empty()) && t.changes.insert_count() == 0;
        let (result, console) = (t.link.grids.first().map(|g| g.result), t.link.console);
        let errors_out = t.link.output.iter().rev().find(|o| o.kind == super::link::OutKind::Error).map(|o| o.text.clone());
        let preview_lines: Vec<String> = if preview_open {
            match t.model.as_ref().and_then(|m| m.as_ref().ok()) {
                Some(m) => t.changes.statements(m).map(|s| s.into_iter().map(|x| x.preview).collect()).unwrap_or_default(),
                None => vec![],
            }
        } else {
            vec![]
        };
        let kind_label = t.kind.label();

        let filter_active = !filter.read(cx).value().trim().is_empty();
        let view = t_view(self, id);
        let seg = ui::seg_track(&p)
            .child(ui::seg_option(&p, ("tv-data", id as usize), "Data", view == TableView::Data).on_click(cx.listener(move |this, _, _, cx| this.select_view(id, TableView::Data, cx))))
            .child(ui::seg_option(&p, ("tv-structure", id as usize), "Structure", view == TableView::Structure).on_click(cx.listener(move |this, _, _, cx| this.select_view(id, TableView::Structure, cx))))
            .child(ui::seg_option(&p, ("tv-ddl", id as usize), "DDL", view == TableView::Ddl).on_click(cx.listener(move |this, _, _, cx| this.select_view(id, TableView::Ddl, cx))));
        let mut toolbar = div().h(px(42.)).flex_none().px(px(10.)).flex().items_center().gap(px(6.)).border_b_1().border_color(p.line).child(seg);
        if view == TableView::Data {
            let can_edit = editable.is_ok();
            let filter_box = div()
                .flex_1()
                .min_w(px(160.))
                .h(px(28.))
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(9.))
                .rounded(px(7.))
                .border_1()
                .border_color(p.line)
                .bg(p.bg)
                .child(crate::assets::icon("filter", 13.).text_color(p.t3))
                .child(div().flex_1().min_w_0().child(Input::new(&filter).appearance(false).cleanable(false)))
                .when(!filter_active, |d| d.child(ui::kbd(&p, "Enter")))
                .when(filter_active, |d| {
                    d.child(
                        ui::icon_button(&p, ("clear-filter", id as usize), "x", Some(p.t3)).size(px(20.)).on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(t) = this.table_ref(id) {
                                let f = t.filter.clone();
                                f.update(cx, |s, cx| s.set_value("", window, cx));
                            }
                            this.reload_table(id, window, cx);
                        })),
                    )
                });
            let add = ui::icon_button(&p, ("add", id as usize), "plus", Some(p.c_fn)).when(!can_edit, |b| b.opacity(0.4)).when(can_edit, |b| b.on_click(cx.listener(move |this, _, _, cx| this.add_row(id, cx))));
            let del = ui::icon_button(&p, ("del", id as usize), "trash", Some(p.red)).when(!can_edit, |b| b.opacity(0.4)).when(can_edit, |b| {
                b.on_click(cx.listener(move |this, _, _, cx| {
                    let sel = this.table_ref(id).and_then(|t| t.link.grids.first()).and_then(|g| g.selected);
                    if let Some((r, _)) = sel {
                        this.delete_row(id, r, cx);
                    }
                }))
            });
            let set_null = ui::button(&p, ("null", id as usize), None, "Set NULL", Variant::Ghost, !can_edit).when(can_edit, |b| b.on_click(cx.listener(move |this, _, _, cx| this.set_selected_cell(id, NewValue::Null, cx))));
            let counts: Vec<String> = [(edited, "edited"), (inserted, "new"), (deleted, "deleted")].iter().filter(|(n, _)| *n > 0).map(|(n, w)| format!("{n} {w}")).collect();
            toolbar = toolbar.child(filter_box).child(add).child(del).child(set_null);
            if pending > 0 {
                toolbar = toolbar
                    .child(ui::pill_amber(&p, &counts.join(" · ")))
                    .child(ui::button(&p, ("revert", id as usize), None, "Revert", Variant::Ghost, false).on_click(cx.listener(move |this, _, _, cx| this.revert_all(id, cx))))
                    .child(
                        ui::button(&p, ("review", id as usize), None, "Review and submit", Variant::Primary, saving).on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(t) = this.table_mut(id) {
                                t.preview_open = true;
                            }
                            cx.notify();
                        })),
                    );
            }
        } else if view == TableView::Ddl {
            let (_, actions) = self.render_table_ddl(id, cx);
            toolbar = toolbar.child(div().flex_1()).child(actions);
        }

        let note = |text: String, colour: Rgba| div().px_3().py_1().bg(p.amber_bg).text_color(colour).border_b_1().border_color(p.line).child(text);
        let mut banners = div().flex().flex_col();
        if let Err(reason) = &editable
            && !reason.starts_with("Loading")
        {
            banners = banners.child(
                div()
                    .px_3()
                    .py_1()
                    .flex()
                    .items_center()
                    .gap_3()
                    .bg(p.panel)
                    .border_b_1()
                    .border_color(p.line)
                    .text_color(p.t2)
                    .child(div().flex_1().child(read_only_text(kind_label, reason, no_key)))
                    .when(no_key && !read_only_profile, |d| {
                        d.child(self.gbtn(("matchall", id as usize), None, "Edit anyway, matching whole rows", GBtn::Outline, false).on_click(cx.listener(
                            move |this, _, _, cx| this.allow_match_all(id, cx),
                        )))
                    }),
            );
        }
        if let Some(m) = message {
            banners = banners.child(note(m, p.t2));
        }
        if let Some(e) = filter_error {
            banners = banners.child(note(e, p.red));
        }
        if let Some(e) = submit_error {
            banners = banners.child(note(e, p.red));
        }
        if let Some(e) = errors_out.filter(|_| !has_grid) {
            banners = banners.child(note(e, p.red));
        }
        if confirm {
            let name = self.profile().map(|p| p.name.clone()).unwrap_or_default();
            banners = banners.child(
                div()
                    .px_3()
                    .py_2()
                    .flex()
                    .items_center()
                    .gap_3()
                    .bg(p.amber_bg)
                    .border_b_1()
                    .border_color(p.line)
                    .child(div().flex_1().text_color(p.amber).child(format!(
                        "Save {edited} changed, {inserted} new and {deleted} deleted row{} on the production connection \"{name}\"?",
                        if pending == 1 { "" } else { "s" }
                    )))
                    .child(self.gbtn(("conf-ok", id as usize), None, "Save", GBtn::Primary, false).on_click(cx.listener(move |this, _, _, cx| this.submit_table(id, true, cx))))
                    .child(self.gbtn(("conf-no", id as usize), None, "Cancel", GBtn::Outline, false).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(t) = this.table_mut(id) {
                            t.confirm_submit = false;
                        }
                        cx.notify();
                    }))),
            );
        }
        let _ = production;
        let review = if preview_open && pending > 0 {
            let title = format!("Review {pending} change{} to {}.{}", if pending == 1 { "" } else { "s" }, t_schema(self, id), t_name(self, id));
            let mut stmts = div().flex().flex_col().gap(px(8.)).p(px(10.)).rounded(px(8.)).border_1().border_color(p.line).bg(p.bg).max_h(px(220.)).id(("review-box", id as usize)).overflow_y_scroll().restrict_scroll_to_axis();
            for l in &preview_lines {
                stmts = stmts.child(div().flex().flex_col().children(ui::sql_lines(&p, &format_change(l))));
            }
            Some(
                div()
                    .flex_none()
                    .flex()
                    .gap(px(20.))
                    .p(px(14.))
                    .bg(p.panel)
                    .border_b_1()
                    .border_color(p.line)
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(px(8.)).child(div().font_weight(FontWeight::SEMIBOLD).child(title)).child(stmts))
                    .child(
                        div()
                            .w(px(240.))
                            .flex_none()
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(div().text_color(p.t2).child("Runs in one transaction. If a row changed since you loaded it, nothing is saved."))
                            .child(ui::button(&p, ("submit", id as usize), Some("check"), "Submit", Variant::Primary, saving).on_click(cx.listener(move |this, _, _, cx| this.submit_table(id, false, cx))))
                            .child(ui::button(&p, ("keep", id as usize), None, "Keep editing", Variant::Outline, false).on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(t) = this.table_mut(id) {
                                    t.preview_open = false;
                                }
                                cx.notify();
                            }))),
                    ),
            )
        } else {
            None
        };

        let body: AnyElement = if let Some(err) = open_error {
            div().p_6().text_color(p.red).child(format!("Could not open this table: {err}")).into_any_element()
        } else if !connected {
            div().p_6().text_color(p.t3).child("Connecting…").into_any_element()
        } else if has_grid && empty_rows && !running {
            let (title, sub) = if filter_active {
                ("No rows match this filter", "Clear the filter to see all rows.")
            } else {
                ("No rows yet", "Use the plus button to add the first row.")
            };
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).child(title))
                .child(div().text_color(p.t3).child(sub))
                .into_any_element()
        } else if has_grid {
            let viewer = self.render_value_viewer(id, 0, cx);
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(div().flex_1().min_h_0().child(self.render_grid(id, 0, cx)))
                .children(viewer)
                .into_any_element()
        } else {
            div().p_6().text_color(p.t3).child(if running { "Loading rows…" } else { "No rows loaded." }).into_any_element()
        };

        let status = div()
            .h(px(24.))
            .px_3()
            .flex()
            .items_center()
            .gap_3()
            .border_t_1()
            .border_color(p.line2)
            .bg(p.bg)
            .text_xs()
            .text_color(p.t2)
            .when_some(count_label, |d, l| d.child(div().font_weight(FontWeight::SEMIBOLD).child(l)))
            .when(incomplete, |d| {
                d.child(
                    div()
                        .id(("fetch-all-t", id as usize))
                        .cursor_pointer()
                        .text_color(p.accent)
                        .child("Fetch all rows")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let (Some(c), Some(r)) = (console, result) {
                                this.handle.fetch(c, r, olifant_engine::Fetch::All);
                            }
                            cx.notify();
                        })),
                )
            })
            .child(div().flex_1().text_size(px(12.)).text_color(p.t3).child("Click a cell to select it. Click it again to edit, Enter to keep the change, Esc to cancel."))
            .when(pending > 0, |d| d.child(div().text_color(p.amber).font_weight(FontWeight::SEMIBOLD).child(format!("{edited} edited · {inserted} new · {deleted} deleted"))));

        match view {
            TableView::Data => div()
                .size_full()
                .flex()
                .flex_col()
                .child(toolbar)
                .child(banners)
                .children(review)
                .child(div().flex_1().min_h_0().child(body))
                .child(status),
            TableView::Structure => {
                let structure = self.render_structure(id, cx);
                div().size_full().flex().flex_col().child(toolbar).child(div().flex_1().min_h_0().child(structure))
            }
            TableView::Ddl => {
                let (ddl, _) = self.render_table_ddl(id, cx);
                div().size_full().flex().flex_col().child(toolbar).child(div().flex_1().min_h_0().child(ddl))
            }
        }
    }
}

fn read_only_text(kind_label: &str, reason: &str, no_key: bool) -> String {
    if no_key {
        "Read-only: this table has no primary key, so rows cannot be matched safely.".to_string()
    } else if reason.contains("read-only") {
        reason.to_string()
    } else {
        format!("Read-only: a {kind_label} cannot be edited here.")
    }
}

fn t_view(v: &AppView, id: u64) -> TableView {
    v.table_ref(id).map(|t| t.view).unwrap_or(TableView::Data)
}

fn t_schema(v: &AppView, id: u64) -> String {
    v.table_ref(id).map(|t| t.schema.clone()).unwrap_or_default()
}

fn t_name(v: &AppView, id: u64) -> String {
    v.table_ref(id).map(|t| t.table.clone()).unwrap_or_default()
}

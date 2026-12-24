//! The window: profile list, connection editor, connection progress and the
//! schema browser. All GPUI code is here. The view talks to the core only
//! through [`Handle`] and [`Event`]; it never holds a connection.

mod console_tab;
mod ddl_tab;
mod grid;
pub mod link;
mod plan_tab;
mod table_tab;
mod tabs;
pub(crate) mod ui;
mod conn_dialog;
mod dialogs;
mod menus;
mod multi;
mod multi_db;
mod overview;
mod table_views;
mod palette;
mod shell;

use crate::form::Mode;
use crate::theme::{self, Palette};
use crate::tree::{GroupKind, Load, Request, Tree};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use olifant_catalog::QuickOpenHit;
use olifant_connect::{
    CloudSqlLogin, ConnectError, ConnectionMode, Profile, ProfileStore, resolve_password,
};
use olifant_engine::{ConsoleId, Engine, Event, Handle, RequestId, RunId, SessionId};
use tabs::{Tab, TabKind};
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedReceiver;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum GBtn {
    Primary,
    Outline,
    Ghost,
    /// Filled red: a statement that changes a production database.
    Danger,
}

/// What is drawn over the window: a menu, a dialog or the palette (spec: dialogs over a scrim).
pub(crate) enum Overlay {
    Menu(menus::MenuState),
    Rename(dialogs::RenameState),
    Drop(dialogs::DropState),
    DropMany(multi_db::DropManyState),
    /// Confirm removing a saved connection: its id and name, and whether it is open now.
    DeleteConn { id: String, name: String, live: bool },
    Palette(palette::PaletteState),
    Connections(Box<conn_dialog::ConnDialog>),
}

struct Connected {
    session: SessionId,
    /// The password this window connected with, kept in memory to open a second connection.
    password: Option<String>,
    /// Last databases read, for connection counts in the Drop dialog and the overview.
    databases: Vec<olifant_catalog::DatabaseInfo>,
    roles: Vec<olifant_catalog::RoleInfo>,
    activity: Option<olifant_catalog::Activity>,
    extras: std::collections::HashMap<String, olifant_catalog::DbExtras>,
    details: std::collections::HashMap<(String, u32), std::sync::Arc<olifant_catalog::TableDetails>>,
    /// The result of the last action, shown in the status bar.
    status: String,
    profile: Profile,
    version: String,
    tree: Tree,
    /// Debug builds only: labels to open in order (`OLIFANT_DEV_EXPAND`).
    dev_expand: Vec<String>,
    tabs: Vec<Tab>,
    /// `None` shows the overview of the selected tree item.
    active_tab: Option<u64>,
    next_tab: u64,
}

enum Screen {
    Home,
    Connecting { request: RequestId, profile: Profile },
    Password { profile: Profile },
    Connected(Box<Connected>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Split {
    /// Width of the tree panel.
    Tree,
    /// Height of the console editor.
    Editor,
    /// Height of the plan detail panel (grows when dragged up).
    PlanDetail,
    /// A column of a result grid: tab, grid, column. Dragging the right edge widens it.
    GridCol(u64, usize, usize),
    /// A column of an overview table: the table's id and the column. Dragging the left edge widens it.
    OvCol(u64, usize),
}

pub(crate) struct Drag {
    kind: Split,
    from: f32,
    start: f32,
}

pub struct AppView {
    pub(crate) tree_w: f32,
    pub(crate) editor_h: f32,
    pub(crate) plan_w: f32,
    pub(crate) drag: Option<Drag>,
    _engine: Engine,
    handle: Handle,
    store: ProfileStore,
    pal: Palette,
    screen: Screen,
    /// The other open connections; `screen` holds the active one.
    parked: Vec<Connected>,
    /// Column widths the user dragged on overview tables, by table id and column.
    ov_w: std::collections::HashMap<(u64, usize), f32>,
    /// Sort the user chose on overview tables: table id, column and direction (true: ascending).
    ov_sort: std::collections::HashMap<u64, (usize, bool)>,
    /// Databases selected together in the Explorer (keys of the active connection), two or more.
    multi: Vec<String>,
    /// Where a shift-click range starts.
    multi_anchor: Option<String>,
    /// Connections being opened in the background while another stays on screen.
    pending_conns: Vec<(RequestId, Profile, Option<String>)>,
    /// Why the last attempt to connect each saved connection failed.
    conn_errors: std::collections::HashMap<String, String>,
    banner: Option<String>,
    focus: FocusHandle,
    tree_scroll: UniformListScrollHandle,
    tab_scroll: ScrollHandle,
    quick: Entity<InputState>,
    quick_hits: Vec<QuickOpenHit>,
    password_input: Entity<InputState>,
    /// The connection list filter on the start page.
    profile_filter: Entity<InputState>,
    /// Inline rename of the connection in the tree, and its right-click menu position.
    rename: Option<Entity<InputState>>,
    pub(crate) overlay: Option<Overlay>,
    pub(crate) admin_job: Option<dialogs::AdminJob>,
    pub(crate) pending_status: Option<String>,
    pub(crate) pending_open: Option<(olifant_catalog::admin::Target, String)>,
    /// Password of the connection being opened, kept for the Connected event.
    connecting_password: Option<String>,
    /// Overview filter chip: the schema key and the kind of object shown.
    ov_filter: Option<(String, GroupKind)>,
    /// Latest console history, for "Used … ago" and "Jump back in" on the start page.
    recent: Vec<olifant_engine::history::Entry>,
    pub(crate) recent_store: crate::recent::Recent,
    /// Connect time in ms per connection id; None when it did not answer.
    probes: std::collections::HashMap<String, Option<u32>>,
    /// A row whose delete is waiting for its confirmation.
    confirm_delete: Option<String>,
    /// Opened once the connection is up (Jump back in).
    pending_tab: Option<crate::recent::Item>,
    /// The grid takes keys (arrows, copy, delete) while this has focus.
    grid_focus: FocusHandle,
    /// Ask the next render to focus the tree, so keys work without a click first.
    want_focus: bool,
}

fn input(window: &mut Window, cx: &mut Context<AppView>, placeholder: &str, value: &str) -> Entity<InputState> {
    let (p, v) = (placeholder.to_string(), value.to_string());
    cx.new(|cx| InputState::new(window, cx).placeholder(p).default_value(v))
}

impl AppView {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        engine: Engine,
        mut events: UnboundedReceiver<Event>,
        store: ProfileStore,
    ) -> Self {
        let handle = engine.handle();
        if crate::settings::load_dark() {
            gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, Some(window), cx);
        }
        {
            let t = gpui_kit::component::Theme::global_mut(cx);
            t.font_family = theme::SANS.into();
            t.mono_font_family = theme::MONO.into();
        }
        let quick = input(window, cx, "Find an object (fuzzy)", "");
        let password_input = cx.new(|cx| InputState::new(window, cx).placeholder("Password").masked(true));
        let profile_filter = input(window, cx, "Filter connections", "");
        // Enter in the password prompt connects, like the Connect button.
        cx.subscribe_in(&password_input, window, |this, input, ev: &gpui_kit::component::input::InputEvent, _w, cx| {
            if let gpui_kit::component::input::InputEvent::PressEnter { .. } = ev
                && let Screen::Password { profile } = &this.screen
            {
                let (prof, pw) = (profile.clone(), input.read(cx).value().to_string());
                if !pw.is_empty() {
                    this.connect_profile(prof, Some(pw), cx);
                }
            }
        })
        .detach();
        cx.subscribe_in(&profile_filter, window, |_, _, ev: &gpui_kit::component::input::InputEvent, _w, cx| {
            if matches!(ev, gpui_kit::component::input::InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();

        // Engine events arrive on a channel; hand each to the view on the UI thread.
        cx.spawn_in(window, async move |this, cx| {
            while let Some(ev) = events.recv().await {
                if this.update_in(cx, |this, window, cx| this.on_event(ev, window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        let mut this = Self {
            tree_w: 267.0,
            editor_h: 230.0,
            plan_w: 280.0,
            drag: None,
            _engine: engine,
            handle,
            store,
            pal: if crate::settings::load_dark() { theme::dark() } else { theme::light() },
            screen: Screen::Home,
            parked: vec![],
            ov_w: Default::default(),
            ov_sort: Default::default(),
            multi: vec![],
            multi_anchor: None,
            pending_conns: vec![],
            conn_errors: Default::default(),
            banner: None,
            focus: cx.focus_handle(),
            tab_scroll: ScrollHandle::new(),
            tree_scroll: UniformListScrollHandle::new(),
            quick,
            quick_hits: vec![],
            password_input,
            profile_filter,
            rename: None,
            overlay: None,
            admin_job: None,
            pending_status: None,
            pending_open: None,
            connecting_password: None,
            ov_filter: None,
            recent: load_recent(),
            recent_store: crate::recent::Recent::load(),
            probes: Default::default(),
            confirm_delete: None,
            pending_tab: None,
            grid_focus: cx.focus_handle(),
            want_focus: true,
        };
        // Debug builds only: `OLIFANT_DEV_AUTOCONNECT=<profile name>` connects at start-up.
        if cfg!(debug_assertions)
            && let Ok(name) = std::env::var("OLIFANT_DEV_AUTOCONNECT")
            && let Some(p) = this.store.list().iter().find(|p| p.name == name).cloned()
        {
            this.connect_profile(p, None, cx);
        }
        this.probe_profiles(cx);
        this
    }

    // ---- engine events -----------------------------------------------------

    fn on_event(&mut self, ev: Event, window: &mut Window, cx: &mut Context<Self>) {
        // An event for a parked connection is handled with that connection swapped in.
        if let Some(owner) = self.parked_owner(&ev) {
            let prev = self.session_id();
            self.swap_to(owner);
            self.on_event_active(ev, window, cx);
            if let Some(prev) = prev {
                self.swap_to(prev);
            }
            return;
        }
        self.on_event_active(ev, window, cx);
    }

    fn on_event_active(&mut self, ev: Event, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            Event::Connected { request, session, server_version, .. } => {
                if self.conn_test_event(request, Some(session), None, Some(server_version.to_string()), cx) {
                    return;
                }
                let (profile, password) = if let Some(pos) = self.pending_conns.iter().position(|(r, _, _)| *r == request) {
                    // Opened in the background: the connection on screen moves aside and this one takes over.
                    let (_, profile, password) = self.pending_conns.remove(pos);
                    if let Screen::Connected(_) = &self.screen
                        && let Screen::Connected(c) = std::mem::replace(&mut self.screen, Screen::Home)
                    {
                        self.parked.push(*c);
                    }
                    self.rename = None;
                    self.overlay = None;
                    (profile, password)
                } else {
                    let Screen::Connecting { request: r, profile } = &self.screen else { return };
                    if *r != request {
                        return;
                    }
                    (profile.clone(), self.connecting_password.take())
                };
                self.conn_errors.remove(&profile.id);
                let dev_expand: Vec<String> = if cfg!(debug_assertions) {
                    std::env::var("OLIFANT_DEV_EXPAND").map(|v| v.split(',').map(str::to_string).collect()).unwrap_or_default()
                } else {
                    vec![]
                };
                let mut tree = Tree::new(&profile.name, &profile.database);
                let reqs = tree.initial_requests();
                self.want_focus = true;
                self.screen = Screen::Connected(Box::new(Connected {
                    session,
                    password,
                    databases: vec![],
                    roles: vec![],
                    activity: None,
                    extras: Default::default(),
                    details: Default::default(),
                    status: self.pending_status.take().unwrap_or_default(),
                    profile,
                    version: server_version,
                    tree,
                    dev_expand,
                    tabs: vec![],
                    active_tab: None,
                    next_tab: 0,
                }));
                self.banner = None;
                if let Screen::Connected(c) = &self.screen {
                    self.recent_store.versions.insert(c.profile.id.clone(), format!("PostgreSQL {}", c.version.split_whitespace().next().unwrap_or_default()));
                    self.recent_store.used.insert(c.profile.id.clone(), olifant_engine::history::now());
                    self.recent_store.save();
                }
                self.dispatch(reqs);
                self.open_server_or_pending(window, cx);
            }
            Event::ConnectFailed { request, error } => {
                if self.conn_test_event(request, None, Some(error.to_string()), None, cx) {
                    return;
                }
                if let Some(pos) = self.pending_conns.iter().position(|(r, _, _)| *r == request) {
                    let (_, profile, _) = self.pending_conns.remove(pos);
                    if !matches!(error, ConnectError::Cancelled) {
                        self.conn_errors.insert(profile.id.clone(), error.to_string());
                        self.set_status(format!("Could not connect to {}", profile.name));
                    }
                    cx.notify();
                    return;
                }
                let Screen::Connecting { request: r, profile } = &self.screen else { return };
                if *r != request {
                    return;
                }
                let profile = profile.clone();
                match error {
                    ConnectError::PasswordRequired => self.screen = Screen::Password { profile },
                    ConnectError::Cancelled => self.restore_parked(),
                    e => {
                        self.conn_errors.insert(profile.id.clone(), e.to_string());
                        self.banner = Some(format!("Could not connect to {}: {e}", profile.name));
                        self.restore_parked();
                    }
                }
            }
            Event::Disconnected { .. } => {}
            Event::Databases { result, .. } => {
                if let Some(c) = self.connected_mut() {
                    if let Ok(v) = &result {
                        c.databases = v.as_ref().clone();
                    }
                    c.tree.set_databases(result.as_ref().map(|v| v.as_slice()).map_err(|e| e.clone()));
                }
            }
            Event::ServerObjects { result, .. } => {
                if let Some(c) = self.connected_mut() {
                    if let Ok(v) = &result {
                        c.roles = v.roles.clone();
                    }
                    c.tree.set_server_objects(result.as_deref().map_err(|e| e.clone()));
                }
            }
            Event::Activity { result, .. } => {
                if let Some(c) = self.connected_mut() {
                    c.activity = result.ok();
                }
            }
            Event::DbExtras { database, result, .. } => {
                if let Some(c) = self.connected_mut() {
                    if let Ok(x) = &result {
                        c.extras.insert(database.clone(), x.as_ref().clone());
                    }
                    c.tree.set_db_extras(&database, result.as_deref().map_err(|e| e.clone()));
                }
            }
            Event::AdminDone { request, sql, result } => self.on_admin_done(request, sql, result, window, cx),
            Event::Schemas { database, result, .. } => {
                if let Some(c) = self.connected_mut() {
                    c.tree.set_schemas(&database, result.as_deref().map_err(|e| e.clone()));
                }
            }
            Event::SchemaObjects { database, schema, result, .. } => {
                if let Some(c) = self.connected_mut() {
                    c.tree.set_schema_objects(&database, &schema, result.as_ref().map(|v| v.as_slice()).map_err(|e| e.clone()));
                }
            }
            Event::TableDetails { database, oid, result, .. } => {
                if let Some(c) = self.connected_mut() {
                    if let Ok(d) = &result {
                        c.details.insert((database.clone(), oid), d.clone());
                    }
                    c.tree.set_table_details(&database, oid, result.as_deref().map_err(|e| e.clone()));
                }
            }
            Event::Console(ev) => self.on_console_event(ev, window, cx),
            Event::Ddl { request, result, .. } => self.on_ddl(request, result, window, cx),
            Event::QuickOpen { query, hits, .. } => {
                if self.palette_query_pub(cx) == query {
                    self.quick_hits = hits;
                }
            }
        }
        self.advance_dev_expand();
        cx.notify();
    }

    /// Debug builds only: open the next labelled node once it is visible.
    /// Switches the palette and the toolkit's own theme, so the editor and inputs follow.
    fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pal = if self.pal.dark { theme::light() } else { theme::dark() };
        crate::settings::save_dark(self.pal.dark);
        let mode = if self.pal.dark { gpui_kit::component::ThemeMode::Dark } else { gpui_kit::component::ThemeMode::Light };
        gpui_kit::component::Theme::change(mode, Some(window), cx);
    }

    fn advance_dev_expand(&mut self) {
        let mut reqs = vec![];
        if let Screen::Connected(c) = &mut self.screen {
            while let Some(label) = c.dev_expand.first().cloned() {
                let Some(row) = c.tree.rows().into_iter().find(|r| r.label == label) else { break };
                c.dev_expand.remove(0);
                c.tree.select(&row.key);
                if row.expandable && !row.expanded {
                    reqs = c.tree.toggle(&row.key);
                    if !reqs.is_empty() {
                        break;
                    }
                }
            }
        }
        self.dispatch(reqs);
    }

    fn connected_mut(&mut self) -> Option<&mut Connected> {
        match &mut self.screen {
            Screen::Connected(c) => Some(c),
            _ => None,
        }
    }

    fn dispatch(&mut self, reqs: Vec<Request>) {
        let Screen::Connected(c) = &self.screen else { return };
        let s = c.session;
        let show_system = c.tree.show_system;
        for r in reqs {
            match r {
                Request::Databases { refresh } => self.handle.load_databases(s, refresh),
                Request::ServerObjects { refresh } => self.handle.load_server_objects(s, refresh),
                Request::Activity => self.handle.load_activity(s),
                Request::DbExtras { db, refresh } => self.handle.load_db_extras(s, &db, refresh),
                Request::Schemas { db, refresh } => self.handle.load_schemas(s, &db, show_system, refresh),
                Request::Schema { db, schema, refresh } => self.handle.load_schema(s, &db, &schema, refresh),
                Request::Table { db, oid, refresh } => self.handle.load_table(s, &db, oid, refresh),
            }
        }
    }

    fn run_quick_open(&mut self, q: &str) {
        if let Screen::Connected(c) = &self.screen {
            if q.trim().is_empty() {
                self.quick_hits.clear();
            } else {
                self.handle.quick_open(c.session, q, 12);
            }
        }
    }

    // ---- actions ------------------------------------------------------------

    fn connect_profile(&mut self, profile: Profile, typed_password: Option<String>, cx: &mut Context<Self>) {
        // Debug builds only: lets scripted runs connect without typing a password or touching the keychain.
        // Already open: just turn to it.
        if let Some(c) = self.parked.iter().find(|c| c.profile.id == profile.id) {
            let s = c.session;
            self.activate_session(s, cx);
            return;
        }
        if self.pending_conns.iter().any(|(_, p, _)| p.id == profile.id) {
            return;
        }
        let dev_password = if cfg!(debug_assertions) { std::env::var("OLIFANT_DEV_PASSWORD").ok() } else { None };
        let remembered = if profile.remember_password && typed_password.is_none() && dev_password.is_none() {
            resolve_password(&KeychainReader(&self.store), &profile.id, true, None).ok().flatten()
        } else {
            None
        };
        let password = typed_password.or(remembered).or(dev_password);
        let on_screen = matches!(self.screen, Screen::Connected(_));
        if profile.needs_password() && password.is_none() {
            // The password prompt is a full screen: the open connection moves aside until it ends.
            if on_screen && let Screen::Connected(c) = std::mem::replace(&mut self.screen, Screen::Home) {
                self.parked.push(*c);
            }
            self.screen = Screen::Password { profile };
        } else if on_screen {
            // Stay on the open connection; the new one is opened in the background.
            self.conn_errors.remove(&profile.id);
            let request = self.handle.connect(profile.clone(), password.clone());
            self.pending_conns.push((request, profile, password));
        } else {
            self.connecting_password = password.clone();
            let request = self.handle.connect(profile.clone(), password);
            self.screen = Screen::Connecting { request, profile };
        }
        self.banner = None;
        cx.notify();
    }

    fn disconnect(&mut self, cx: &mut Context<Self>) {
        self.recent = load_recent();
        self.recent_store = crate::recent::Recent::load();
        self.probe_profiles(cx);
        if let Screen::Connected(c) = &self.screen {
            self.handle.disconnect(c.session);
        }
        self.restore_parked();
        self.quick_hits.clear();
        self.overlay = None;
        self.rename = None;
        cx.notify();
    }

    /// Start renaming the connection in place.
    fn begin_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = (match &self.screen {
            Screen::Connected(c) => Some(c.profile.name.clone()),
            _ => None,
        }) else {
            return;
        };
        let state = cx.new(|cx| InputState::new(window, cx).default_value(name));
        cx.subscribe_in(&state, window, |this, _, ev: &gpui_kit::component::input::InputEvent, window, cx| {
            if matches!(ev, gpui_kit::component::input::InputEvent::PressEnter { .. }) {
                this.commit_rename(window, cx);
            }
        })
        .detach();
        state.update(cx, |s, cx| s.focus(window, cx));
        cx.spawn_in(window, async move |_this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(120)).await;
            let _ = cx.update(|window, cx| window.dispatch_action(Box::new(gpui_kit::component::input::SelectAll), cx));
        })
        .detach();
        self.rename = Some(state);
        cx.notify();
    }

    fn commit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.rename.take() else { return };
        let name = state.read(cx).value().trim().to_string();
        window.focus(&self.focus, cx);
        let Screen::Connected(c) = &self.screen else { return };
        if name.is_empty() || name == c.profile.name {
            cx.notify();
            return;
        }
        let mut profile = c.profile.clone();
        profile.name = name.clone();
        match self.store.update(profile.clone(), None) {
            Ok(()) => {
                if let Some(c) = self.connected_mut() {
                    c.profile.name = name.clone();
                    c.tree.set_server_label(&name);
                }
                self.banner = None;
            }
            Err(e) => self.banner = Some(e.to_string()),
        }
        cx.notify();
    }

    fn tree_click(&mut self, key: &str, cx: &mut Context<Self>) {
        let reqs = match self.connected_mut() {
            Some(c) => {
                c.tree.select(key);
                c.tree.toggle(key)
            }
            None => return,
        };
        self.dispatch(reqs);
        self.load_selection(cx);
        cx.notify();
    }

    /// A thin bar between two panels. Dragging it resizes the panel `kind` names.
    pub(crate) fn splitter(&self, id: &'static str, kind: Split, vertical_bar: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.pal;
        let d = div().id(id).flex_none().bg(p.line).hover(|d| d.bg(p.accent));
        let d = if vertical_bar { d.w(px(5.)).h_full().cursor_col_resize() } else { d.h(px(5.)).w_full().cursor_row_resize() };
        d.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                let (from, start) = match kind {
                    Split::Tree => (f32::from(ev.position.x), this.tree_w),
                    Split::Editor => (f32::from(ev.position.y), this.editor_h),
                    Split::PlanDetail => (f32::from(ev.position.x), this.plan_w),
                    _ => return,
                };
                this.drag = Some(Drag { kind, from, start });
                cx.stop_propagation();
            }),
        )
    }

    /// A grab strip on the edge of a column header. `start` is the column's width now.
    pub(crate) fn col_handle(&self, id: impl Into<ElementId>, kind: Split, start: f32, left: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.pal;
        let d = div().id(id).absolute().top_0().bottom_0().w(px(7.)).cursor_col_resize().hover(|d| d.bg(p.accent));
        let d = if left { d.left(px(-3.)) } else { d.right(px(-3.)) };
        d.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                this.drag = Some(Drag { kind, from: f32::from(ev.position.x), start });
                cx.stop_propagation();
            }),
        )
    }

    fn drag_to(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(d) = &self.drag else { return };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            return;
        }
        match d.kind {
            Split::Tree => self.tree_w = (d.start + f32::from(ev.position.x) - d.from).clamp(160.0, 900.0),
            Split::Editor => self.editor_h = (d.start + f32::from(ev.position.y) - d.from).clamp(60.0, 800.0),
            Split::PlanDetail => self.plan_w = (d.start - (f32::from(ev.position.x) - d.from)).clamp(180.0, 700.0),
            Split::GridCol(tab, gix, col) => {
                let w = (d.start + f32::from(ev.position.x) - d.from).clamp(48.0, 1200.0);
                if let Some(x) = self.grid_mut(tab, gix).and_then(|g| g.widths.get_mut(col)) {
                    *x = w;
                }
            }
            Split::OvCol(id, col) => {
                let w = (d.start - (f32::from(ev.position.x) - d.from)).clamp(40.0, 700.0);
                self.ov_w.insert((id, col), w);
            }
        }
        cx.notify();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.on_key_inner(ev, window, cx);
        self.load_selection(cx);
    }

    /// A selected database, schema or table shows its contents on the overview, so load them.
    fn load_selection(&mut self, cx: &mut Context<Self>) {
        let reqs = match self.connected_mut() {
            Some(c) => c.tree.load_selected(),
            None => return,
        };
        if !reqs.is_empty() {
            self.dispatch(reqs);
            cx.notify();
        }
    }

    /// Every shortcut the interface shows (spec: "Keyboard shortcuts"). Ctrl replaces ⌘ off macOS.
    fn on_key_inner(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = ev.keystroke.modifiers;
        let key = ev.keystroke.key.as_str();
        let cmd = m.secondary(cx);
        let connected = matches!(self.screen, Screen::Connected(_));

        // An open menu, dialog or palette takes the keys first.
        if let Some(o) = &mut self.overlay {
            match o {
                Overlay::Menu(menu) => match key {
                    "down" => menu.step(true),
                    "up" => menu.step(false),
                    "enter" => {
                        if let Some(ix) = menu.hl {
                            self.menu_choose(ix, window, cx);
                            return;
                        }
                    }
                    "escape" => {
                        self.close_overlay(window, cx);
                        return;
                    }
                    _ => {}
                },
                Overlay::Palette(_) => match key {
                    "down" => {
                        self.palette_step(true, cx);
                        return;
                    }
                    "up" => {
                        self.palette_step(false, cx);
                        return;
                    }
                    "escape" => {
                        self.close_overlay(window, cx);
                        return;
                    }
                    _ => {}
                },
                _ => {
                    if key == "escape" {
                        self.close_overlay(window, cx);
                        return;
                    }
                }
            }
            if !(cmd && matches!(key, "k" | "o" | "l")) {
                cx.notify();
                return;
            }
        }
        if cmd && key == "k" && connected {
            self.open_palette(window, cx);
            return;
        }
        if cmd && key == "o" {
            self.open_connections_dialog(None, window, cx);
            return;
        }
        if cmd && m.shift && key == "l" {
            self.toggle_theme(window, cx);
            cx.notify();
            return;
        }
        if cmd && m.shift && key == "d" && connected {
            self.disconnect(cx);
            return;
        }
        if matches!(self.screen, Screen::Home) {
            if cmd && key == "n" {
                self.open_new_connection(Mode::Direct, window, cx);
                return;
            }
            if cmd && key == "f" {
                let f = self.profile_filter.clone();
                f.update(cx, |s, cx| s.focus(window, cx));
                return;
            }
            if cmd && key.len() == 1 && key.as_bytes()[0].is_ascii_digit() && key != "0" {
                let n = (key.as_bytes()[0] - b'1') as usize;
                if let Some(prof) = self.store.list().get(n).cloned() {
                    self.connect_profile(prof, None, cx);
                }
                return;
            }
            if key == "enter" && !self.profile_filter.read(cx).focus_handle(cx).is_focused(window) {
                let first = self.store.list().first().cloned();
                if let Some(prof) = first {
                    self.connect_profile(prof, None, cx);
                }
                return;
            }
        }
        // Keys that belong to the open tab come first.
        let active = match &self.screen {
            Screen::Connected(c) => c.active_tab,
            _ => None,
        };
        if let Some(id) = active {
            // Esc cancels the "Run this on production?" question.
            if key == "escape" && self.console_ref(id).is_some_and(|c| c.link.confirm.is_some()) {
                self.cancel_run_confirm(id, cx);
                return;
            }
            if key == "escape" && self.has_open_edit(id) {
                self.cancel_cell_edit(id, window, cx);
                return;
            }
            if cmd && key == "w" {
                self.close_tab(id, window, cx);
                return;
            }
            if cmd && key == "e" {
                self.explain_console(id, m.shift, window, cx);
                return;
            }
            if self.grid_focus.is_focused(window)
                && let Some(g) = self.active_grid(id)
                && self.grid_key(id, g, ev, window, cx)
            {
                return;
            }
        }
        if cmd && key == "t" && connected {
            self.open_console_tab(None, window, cx);
            return;
        }
        if key == "escape" && self.rename.is_some() {
            self.rename = None;
            window.focus(&self.focus, cx);
            cx.notify();
            return;
        }
        if key == "f2" && connected {
            // F2 renames the selected Explorer item; the server row renames the connection.
            let sel = self.connected_selected();
            match sel.as_deref() {
                Some("server") | None => self.begin_rename(window, cx),
                Some(k) => {
                    let k = k.to_string();
                    self.begin_rename_dialog(&k, window, cx)
                }
            }
            return;
        }
        if !self.focus.is_focused(window) {
            return;
        }
        let selected_before;
        let reqs = match self.connected_mut() {
            Some(c) => {
                selected_before = c.tree.selected.clone();
                match key {
                    "down" => {
                        c.tree.move_down();
                        vec![]
                    }
                    "up" => {
                        c.tree.move_up();
                        vec![]
                    }
                    "right" => c.tree.key_right(),
                    "left" => {
                        c.tree.key_left();
                        vec![]
                    }
                    "enter" => match c.tree.selected.clone() {
                        Some(k) => {
                            let k2 = k.clone();
                            let _ = k;
                            return self.click_row(&k2, window, cx);
                        }
                        None => vec![],
                    },
                    "f5" => match c.tree.selected.clone() {
                        Some(k) => c.tree.refresh(&k),
                        None => vec![],
                    },
                    _ => return,
                }
            }
            None => return,
        };
        if let Some(c) = self.connected_mut()
            && c.tree.selected != selected_before
                && let Some(k) = &c.tree.selected {
                    let ix = c.tree.rows().iter().position(|r| &r.key == k);
                    if let Some(ix) = ix {
                        self.tree_scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
                    }
                }
        self.dispatch(reqs);
        cx.notify();
    }

    // ---- small widgets -----------------------------------------------------

    fn chip(&self, id: impl Into<ElementId>, label: &str, on: bool) -> Stateful<Div> {
        let p = self.pal;
        div()
            .id(id)
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(if on { p.accent } else { p.line })
            .bg(if on { p.sel } else { p.bg })
            .text_color(if on { p.accent } else { p.t2 })
            .text_sm()
            .cursor_pointer()
            .child(label.to_string())
    }

    /// A toolbar button in the design's style: `primary` is the filled accent button,
    /// `outline` has a border, otherwise it is a ghost button.
    pub(crate) fn gbtn(&self, id: impl Into<ElementId>, icon: Option<&str>, label: &str, style: GBtn, disabled: bool) -> Stateful<Div> {
        self.gbtn_c(id, icon, None, label, style, disabled)
    }

    /// A button whose icon has its own colour (Explain in the view colour, Format in the type colour).
    pub(crate) fn gbtn_c(&self, id: impl Into<ElementId>, icon: Option<&str>, icon_color: Option<Rgba>, label: &str, style: GBtn, disabled: bool) -> Stateful<Div> {
        let p = self.pal;
        let fg = match style {
            GBtn::Primary | GBtn::Danger => p.accent_fg,
            _ => p.t2,
        };
        div()
            .id(id)
            .h(px(28.))
            .px(px(9.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(6.))
            .border_1()
            .border_color(if style == GBtn::Outline { p.line } else { rgba(0x00000000) })
            .text_color(if style == GBtn::Outline { p.text } else { fg })
            .when(style == GBtn::Primary, |d| d.bg(p.accent).font_weight(FontWeight::SEMIBOLD))
            .when(style == GBtn::Danger, |d| d.bg(p.red).font_weight(FontWeight::SEMIBOLD))
            .when(disabled, |d| d.opacity(0.45))
            .when(!disabled, |d| {
                d.cursor_pointer().hover(|d| match style {
                    GBtn::Primary => d.bg(p.accent),
                    GBtn::Danger => d.bg(p.red),
                    _ => d.bg(p.raised).text_color(p.text),
                })
            })
            .when_some(icon, |d, name| d.child(crate::assets::icon(name, 14.).text_color(if matches!(style, GBtn::Primary | GBtn::Danger) { p.accent_fg } else { icon_color.unwrap_or(p.t2) })))
            .child(label.to_string())
    }

    /// The design's segmented control (Auto-commit | Manual, Data | Structure | DDL).
    pub(crate) fn seg_item(&self, id: impl Into<ElementId>, label: &str, on: bool) -> Stateful<Div> {
        let p = self.pal;
        div()
            .id(id)
            .h(px(24.))
            .px(px(10.))
            .flex()
            .items_center()
            .rounded(px(5.))
            .cursor_pointer()
            .text_color(if on { p.accent } else { p.t2 })
            .when(on, |d| d.bg(p.bg).font_weight(FontWeight::MEDIUM).shadow_sm())
            .child(label.to_string())
    }

    pub(crate) fn seg_box(&self) -> Div {
        div().flex().items_center().p(px(2.)).rounded(px(7.)).bg(self.pal.raised)
    }

    fn field(&self, label: &str, body: impl IntoElement) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_xs().text_color(self.pal.t3).child(label.to_string()))
            .child(body)
    }
}

/// Reads remembered passwords through the profile store.
struct KeychainReader<'a>(&'a ProfileStore);

impl olifant_connect::SecretStore for KeychainReader<'_> {
    fn get(&self, id: &str) -> Result<Option<String>, olifant_connect::StoreError> {
        self.0.password(id)
    }
    fn set(&self, _: &str, _: &str) -> Result<(), olifant_connect::StoreError> {
        Ok(())
    }
    fn delete(&self, _: &str) -> Result<(), olifant_connect::StoreError> {
        Ok(())
    }
}

/// The latest history, newest first, for the start page.
fn load_recent() -> Vec<olifant_engine::history::Entry> {
    let Some(path) = olifant_engine::history::default_path() else { return vec![] };
    let mut all = olifant_engine::history::read_all(&path);
    all.sort_by(|a, b| b.at.cmp(&a.at));
    all.truncate(500);
    all
}

/// "12 kB", "3.4 MB".
fn fmt_bytes(n: i64) -> String {
    let n = n.max(0) as f64;
    match n {
        n if n < 1024.0 => format!("{n:.0} bytes"),
        n if n < 1024.0 * 1024.0 => format!("{:.0} kB", n / 1024.0),
        n if n < 1024.0 * 1024.0 * 1024.0 => format!("{:.1} MB", n / 1024.0 / 1024.0),
        n => format!("{:.1} GB", n / 1024.0 / 1024.0 / 1024.0),
    }
}

/// "4 min ago", "yesterday", "3 days ago".
fn ago(now: u64, at: u64) -> String {
    let s = now.saturating_sub(at);
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=86_399 => format!("{} h ago", s / 3600),
        86_400..=172_799 => "yesterday".into(),
        _ => format!("{} days ago", s / 86_400),
    }
}

fn mode_host(p: &Profile) -> String {
    match &p.mode {
        ConnectionMode::Direct(d) => format!("{}:{}", d.host, d.port),
        ConnectionMode::CloudSql(c) => c.connection_name(),
    }
}

fn is_local(p: &Profile) -> bool {
    matches!(&p.mode, ConnectionMode::Direct(d) if d.host == "localhost" || d.host == "::1" || d.host.starts_with("127."))
}

fn mode_label(p: &Profile) -> String {
    match &p.mode {
        ConnectionMode::Direct(d) => format!("{}:{}", d.host, d.port),
        ConnectionMode::CloudSql(c) => format!("Cloud SQL · {}", c.connection_name()),
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.pal;
        if self.want_focus {
            self.want_focus = false;
            window.focus(&self.focus, cx);
        }
        let production = match &self.screen {
            Screen::Connected(c) => c.profile.production,
            Screen::Connecting { profile, .. } | Screen::Password { profile } => profile.production,
            _ => false,
        };
        let body = match &self.screen {
            Screen::Connected(_) => self.render_connected(window, cx).into_any_element(),
            _ => self.render_start(window, cx).into_any_element(),
        };
        // The connections dialog also opens over the start page; the shell draws its own overlays.
        let start_dialog = match (&self.screen, &self.overlay) {
            (Screen::Connected(_), _) => None,
            (_, Some(Overlay::Connections(_))) => Some(self.render_connections_dialog(window, cx)),
            _ => None,
        };
        div()
            .id("root")
            .key_context("Olifant")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| this.on_key(ev, window, cx)))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| this.drag_to(ev, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| {
                if this.drag.take().is_some() {
                    cx.notify();
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(p.bg)
            .text_color(p.text)
            .font_family(theme::SANS)
            .text_size(px(13.))
            .relative()
            .child(div().flex_1().min_h_0().relative().child(body).when(start_dialog.is_some(), |d| d.children(start_dialog)))
            // A production connection: a thin red frame around the window, above everything and
            // taking no space. It lets every click through.
            .when(production, |d| d.child(div().absolute().inset_0().border_2().border_color(p.red)))
    }
}

impl AppView {
    // ---- start screens -----------------------------------------------------

    fn render_start(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let _ = window;
        let banner = self.banner.clone();
        let theme_btn = |this: &mut Self, cx: &mut Context<Self>| {
            div()
                .id("theme")
                .h(px(28.))
                .px(px(9.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(6.))
                .text_color(p.t2)
                .cursor_pointer()
                .hover(|d| d.bg(p.raised).text_color(p.text))
                .child(crate::assets::icon(if p.dark { "sun" } else { "moon" }, 14.).text_color(p.t2))
                .child(if p.dark { "Light" } else { "Dark" })
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_theme(window, cx);
                    cx.notify();
                }))
                .when(this.banner.is_none(), |d| d)
        };
        let footer = div()
            .h(px(26.))
            .flex_none()
            .px(px(14.))
            .flex()
            .items_center()
            .gap(px(8.))
            .border_t_1()
            .border_color(p.line)
            .text_size(px(12.))
            .text_color(p.t3)
            .child(div().size(px(7.)).rounded_full().bg(p.t3))
            .child("Not connected")
            .child(div().flex_1())
            .child(format!("{} saved connection{}", self.store.list().len(), if self.store.list().len() == 1 { "" } else { "s" }));

        if let Screen::Password { profile } = &self.screen {
            let prof = profile.clone();
            let body = div()
                .p_6()
                .flex()
                .flex_col()
                .gap_3()
                .w(px(420.))
                .child(div().text_lg().child(format!("Password for {}", prof.name)))
                .child(div().text_color(p.t3).child(format!("{} · {}", prof.user, mode_label(&prof))))
                .child(Input::new(&self.password_input))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(self.gbtn("pw-go", None, "Connect", GBtn::Primary, false).on_click({
                            let prof = prof.clone();
                            cx.listener(move |this, _, _, cx| {
                                let pw = this.password_input.read(cx).value().to_string();
                                if !pw.is_empty() {
                                    this.connect_profile(prof.clone(), Some(pw), cx);
                                }
                            })
                        }))
                        .child(self.gbtn("pw-cancel", None, "Cancel", GBtn::Outline, false).on_click(cx.listener(|this, _, _, cx| {
                            this.restore_parked();
                            cx.notify();
                        }))),
                );
            let tb = theme_btn(self, cx);
            return div()
                .size_full()
                .flex()
                .flex_col()
                .bg(p.panel)
                .child(div().h(px(44.)).flex_none().px(px(14.)).flex().items_center().gap(px(10.)).border_b_1().border_color(p.line).child(crate::assets::logo(26.)).child(div().font_weight(FontWeight::SEMIBOLD).child("Olifant")).child(div().flex_1()).child(tb))
                .child(div().flex_1().child(body))
                .child(footer);
        }

        let hero = self.render_hero(cx);
        let tb = theme_btn(self, cx);
        let right = div()
            .id("main")
            .relative()
            .flex_basis(px(0.))
            .flex_grow(7.)
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .bg(p.panel)
            .child(div().absolute().top(px(12.)).right(px(14.)).child(tb))
            .when_some(banner, |d, b| d.child(div().mx(px(40.)).mt(px(52.)).p_2().rounded_md().bg(p.amber_bg).text_color(p.red).child(b)))
            .child(self.render_home(cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.panel)
            .child(div().flex_1().min_h_0().flex().child(hero).child(right))
            .child(footer)
    }

    /// The dark left panel: brand, headline, recent work and the three shortcuts.
    fn render_hero(&mut self, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let now = olifant_engine::history::now();
        let white = |a: f32| gpui::hsla(0., 0., 1., a);
        let items: Vec<crate::recent::Item> = self.recent_store.items.iter().filter(|i| self.store.get(&i.profile_id).is_some()).take(3).cloned().collect();
        let has_recent = !items.is_empty();
        let mut list = div().flex().flex_col().gap(px(8.)).max_w(px(460.));
        for (i, it) in items.into_iter().enumerate() {
            let (icon, color) = match it.kind.as_str() {
                "table" => ("table", rgb(0x6AA7FF)),
                "plan" => ("plan", rgb(0xB794FF)),
                _ => ("term", rgb(0x4ADE9A)),
            };
            let profile = self.store.get(&it.profile_id).cloned();
            list = list.child(
                div()
                    .id(("hrow", i))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(white(0.11))
                    .bg(white(0.07))
                    .cursor_pointer()
                    .hover(|d| d.bg(white(0.13)))
                    .child(crate::assets::icon(icon, 16.).text_color(color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().font_family(crate::theme::MONO).text_size(px(12.5)).text_color(rgb(0xF2F5FA)).overflow_hidden().whitespace_nowrap().child(it.name.clone()))
                            .child(div().text_size(px(12.)).text_color(white(0.62)).child(format!("{} · {}", it.profile_name, ago(now, it.at)))),
                    )
                    .child(crate::assets::icon("chev-r", 14.).text_color(white(0.5)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(prof) = profile.clone() {
                            this.pending_tab = Some(it.clone());
                            this.connect_profile(prof, None, cx);
                        }
                    })),
            );
        }
        let features: [(&str, Rgba, &str, &str); 3] = [
            ("check", rgb(0x4ADE9A), "You see the statement first", "Edits, renames and drops show their SQL before they run."),
            ("plan", rgb(0xB794FF), "Plans in plain language", "One finding and a fix, not a wall of warnings."),
            ("cloud", rgb(0x4FD1E8), "Cloud SQL without a proxy", "Sign in with gcloud and connect."),
        ];
        let mut feats = div().flex().flex_col().gap(px(8.)).max_w(px(460.));
        for (ic, col, t, sub) in features {
            feats = feats.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(white(0.11))
                    .bg(white(0.07))
                    .child(crate::assets::icon(ic, 16.).text_color(col))
                    .child(div().flex().flex_col().child(div().font_weight(FontWeight::MEDIUM).text_color(rgb(0xF2F5FA)).child(t)).child(div().text_size(px(12.)).text_color(white(0.62)).child(sub))),
            );
        }
        let key = |k: &str, t: &str| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(div().px(px(5.)).rounded(px(4.)).border_1().border_color(white(0.2)).bg(white(0.08)).text_size(px(11.)).text_color(white(0.82)).child(ui::keys(k)))
                .child(div().text_size(px(12.)).text_color(white(0.7)).child(t.to_string()))
        };
        let _ = p;
        // Decorative layers: soft colour glows, a faint table and the large mark.
        let glow = |l: f32, t: f32, d: f32, c: Hsla| div().absolute().left(px(l)).top(px(t)).size(px(d)).rounded_full().bg(c);
        div()
            .relative()
            .flex_basis(px(0.))
            .flex_grow(5.)
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .border_r_1()
            .border_color(white(0.07))
            .bg(gpui::linear_gradient(160., gpui::linear_color_stop(rgb(0x141926), 0.), gpui::linear_color_stop(rgb(0x0B0E15), 1.)))
            .child(glow(260., 380., 560., gpui::hsla(0.60, 0.7, 0.55, 0.16)))
            .child(glow(-160., 520., 520., gpui::hsla(0.74, 0.7, 0.5, 0.12)))
            .child(glow(330., 520., 300., gpui::hsla(0.60, 0.5, 0.12, 0.7)))
            .child({
                // A faint table behind the headline, like the design's backdrop.
                let cols = ["email", "full_name", "created_at"];
                let rows = [["ann@example.com", "Ann Lee", "2026-12-18 12:14"], ["bob@example.com", "Bob", "2026-12-18 12:14"], ["chen@example.com", "Chen Wei", "2026-12-18 13:02"]];
                let cell = |t: &str, a: f32, hl: u8| {
                    div()
                        .w(px(132.))
                        .h(px(28.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .border_r_1()
                        .border_b_1()
                        .border_color(white(0.09))
                        .font_family(crate::theme::MONO)
                        .text_size(px(11.))
                        .text_color(white(a))
                        .when(hl == 1, |d| d.bg(gpui::hsla(0.11, 0.85, 0.66, 0.2)))
                        .when(hl == 2, |d| d.border_2().border_color(rgb(0x6AA7FF)))
                        .child(t.to_string())
                };
                let mut table = div().absolute().left(px(140.)).top(px(84.)).flex().flex_col();
                table = table.child(div().flex().children(cols.iter().map(|c| cell(c, 0.42, 0))));
                for (ri, r) in rows.iter().enumerate() {
                    table = table.child(div().flex().children(r.iter().enumerate().map(|(ci, c)| cell(c, 0.24, if ri == 0 && ci == 1 { 1 } else if ri == 1 && ci == 2 { 2 } else { 0 }))));
                }
                table
            })
            .child(div().absolute().left(px(448.)).top(px(560.)).child(crate::assets::icon("mascot", 160.).text_color(white(0.1))))
            .child(div().absolute().left(px(528.)).top(px(640.)).size(px(0.)).child(div().size(px(36.)).rounded_full().bg(gpui::hsla(0.6, 0.9, 0.7, 0.6))))
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_col()
                    .px(px(44.))
                    .pt(px(36.))
                    .pb(px(26.))
                    .child(div().flex().items_center().gap(px(12.)).child(crate::assets::logo(40.)).child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(0xF2F5FA)).child("Olifant")))
                    .child(
                        div()
                            .mt(px(120.))
                            .max_w(px(460.))
                            .text_size(px(36.))
                            .line_height(px(41.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(0xF2F5FA))
                            .child("The Postgres client that")
                            .child(div().text_color(rgb(0x8AB8FF)).child("never forgets.")),
                    )
                    .child(div().mt(px(14.)).max_w(px(410.)).line_height(px(21.)).text_color(white(0.74)).child(if has_recent { "Pick up where you left off. Your consoles, tables and plans are waiting." } else { "A native client for querying, editing and understanding your databases." }))
                    .child(div().mt(px(36.)).mb(px(10.)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(white(0.58)).child(if has_recent { "JUMP BACK IN" } else { "WHAT MAKES IT DIFFERENT" }))
                    .child(if has_recent { list } else { feats })
                    .child(div().flex_1())
                    .child(div().pt(px(28.)).flex().flex_wrap().gap(px(20.)).child(key("↵", "Connect to the first")).child(key("⌘N", "New connection")).child(key("⌘F", "Filter"))),
            )
    }

    /// The right panel: filter, the first connection as a feature card, the others, and ways to add one.
    fn render_home(&mut self, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let filter = self.profile_filter.read(cx).value().to_lowercase();
        let now = olifant_engine::history::now();
        let connecting_id = match &self.screen {
            Screen::Connecting { profile, .. } => Some(profile.id.clone()),
            _ => None,
        };
        let all = self.store.list().len();
        let shown: Vec<Profile> = self
            .store
            .list()
            .iter()
            .filter(|x| {
                filter.is_empty()
                    || [x.name.clone(), mode_label(x), x.database.clone()].iter().any(|f| f.to_lowercase().contains(&filter))
            })
            .cloned()
            .collect();
        let confirm = self.confirm_delete.clone();

        let chip = |text: String, kind: u8, dot: bool| {
            let (bg, fg) = match kind {
                1 => (p.green_bg, p.green),
                2 => (p.amber_bg, p.red),
                _ => (p.raised, p.t2),
            };
            div()
                .h(px(20.))
                .px(px(7.))
                .flex()
                .items_center()
                .gap(px(5.))
                .rounded(px(6.))
                .bg(bg)
                .text_color(fg)
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .whitespace_nowrap()
                .when(dot, |d| d.child(div().size(px(6.)).rounded_full().bg(fg)))
                .child(text)
        };
        let card_of = |this: &Self, prof: &Profile, n: usize, featured: bool, cx: &mut Context<Self>| -> AnyElement {
            let id = prof.id.clone();
            let tint = p.conn[(prof.color as usize).min(11)];
            let is_cloud = matches!(prof.mode, ConnectionMode::CloudSql(_));
            let ping = if is_cloud { None } else { this.probes.get(&id).copied().flatten() };
            let used = this.last_used(&id);
            let flab = if used == 0 { "NEVER USED".to_string() } else { format!("LAST USED · {}", ago(now, used).to_uppercase()) };
            let version = this.recent_store.versions.get(&id).map(|v| v.split(" (").next().unwrap_or(v).to_string());
            let is_connecting = connecting_id.as_deref() == Some(id.as_str());
            let is_confirm = confirm.as_deref() == Some(id.as_str()) && !is_connecting;
            let sub = if is_cloud { format!("Cloud SQL · {}", prof.database) } else { format!("{} · {}", mode_host(prof), prof.database) };
            let mut chips: Vec<AnyElement> = vec![match ping {
                Some(ms) => chip(format!("Online · {ms} ms"), 1, true).into_any_element(),
                None => chip(if is_cloud || !this.probes.contains_key(&id) { "Not checked".into() } else { "Offline".to_string() }, 0, true).into_any_element(),
            }];
            if let Some(v) = version {
                chips.push(chip(v, 0, false).into_any_element());
            }
            if prof.production {
                chips.push(chip("Production".into(), 2, false).into_any_element());
            } else if !is_cloud && is_local(prof) {
                chips.push(chip("Local".into(), 0, false).into_any_element());
            }
            if prof.read_only {
                chips.push(chip("Read-only".into(), 0, false).into_any_element());
            }
            let (id_e, id_d, id_x, id_c) = (id.clone(), id.clone(), id.clone(), id.clone());
            let pf = prof.clone();
            let pf2 = prof.clone();
            let sq = |k: String, icon: &str| ui::icon_button(&p, SharedString::from(k), icon, None);
            let actions: AnyElement = if is_connecting {
                div().h(px(28.)).px(px(12.)).flex().items_center().gap(px(8.)).rounded_full().bg(p.sel).text_color(p.accent).font_weight(FontWeight::MEDIUM).child(crate::assets::icon("refresh", 13.).text_color(p.accent)).child("Connecting…").into_any_element()
            } else if is_confirm {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().text_color(p.t2).child(if featured { "Delete this connection?" } else { "Delete it?" }))
                    .child(this.gbtn(SharedString::from(format!("dy-{id}")), None, "Delete", GBtn::Outline, false).text_color(p.red).on_click(cx.listener(move |this, _, _, cx| {
                        if let Err(e) = this.store.delete(&id_x) {
                            this.banner = Some(e.to_string());
                        }
                        this.confirm_delete = None;
                        cx.notify();
                    })))
                    .child(this.gbtn(SharedString::from(format!("dn-{id}")), None, "Cancel", GBtn::Ghost, false).on_click(cx.listener(|this, _, _, cx| {
                        this.confirm_delete = None;
                        cx.notify();
                    })))
                    .into_any_element()
            } else {
                let connect = if featured {
                    this.gbtn(SharedString::from(format!("c-{id}")), None, "Connect  ↵", GBtn::Primary, false).h(px(36.)).px(px(16.))
                } else {
                    this.gbtn(SharedString::from(format!("c-{id}")), None, "Connect", GBtn::Outline, false)
                }
                .on_click(cx.listener(move |this, _, _, cx| this.connect_profile(pf.clone(), None, cx)));
                div()
                    .when(!featured, |d| d.w_full())
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(sq(format!("e-{id}"), "pencil").on_click(cx.listener(move |this, _, window, cx| this.open_connections_dialog(Some(id_e.clone()), window, cx))))
                    .child(sq(format!("d-{id}"), "copy").on_click(cx.listener(move |this, _, _, cx| {
                        if let Err(e) = this.store.duplicate(&id_d) {
                            this.banner = Some(e.to_string());
                        }
                        cx.notify();
                    })))
                    .child(sq(format!("x-{id}"), "trash").on_click(cx.listener(move |this, _, _, cx| {
                        this.confirm_delete = Some(id_c.clone());
                        cx.notify();
                    })))
                    .child(div().when(!featured, |d| d.flex_1()))
                    .child(connect)
                    .into_any_element()
            };
            let dim = if featured { 60. } else { 46. };
            let mascot = ui::mascot(&p, tint, dim, ping.is_some());
            let main = div()
                .id(SharedString::from(format!("name-{}", prof.id)))
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(if featured { 16. } else { 12. }))
                .cursor_pointer()
                .child(mascot)
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(if featured { 3. } else { 2. }))
                        .child(div().text_size(px(if featured { 11. } else { 10. })).font_weight(FontWeight::SEMIBOLD).text_color(p.t3).child(flab))
                        .child(div().text_size(px(if featured { 18. } else { 14. })).font_weight(FontWeight::SEMIBOLD).whitespace_nowrap().overflow_hidden().child(prof.name.clone()))
                        .child(div().text_size(px(12.)).font_family(crate::theme::MONO).text_color(p.t2).whitespace_nowrap().overflow_hidden().child(sub)),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.connect_profile(pf2.clone(), None, cx)));
            let chips = div().flex().flex_wrap().gap(px(6.)).children(chips);
            if featured {
                div()
                    .relative()
                    .p(px(20.))
                    .rounded(px(6.))
                    .border_2()
                    .border_color(p.accent)
                    .bg(p.bg)
                    .shadow(vec![BoxShadow { color: gpui::hsla(0.6, 0.8, 0.5, 0.2).into(), offset: point(px(0.), px(10.)), blur_radius: px(24.), spread_radius: px(-14.), inset: false }])
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(div().flex().flex_wrap().items_center().gap(px(8.)).child(main).child(actions))
                    .child(chips)
                    .into_any_element()
            } else {
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .p(px(16.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.bg)
                    .hover(|d| d.border_color(p.accent))
                    .child(div().flex().items_start().gap(px(8.)).child(main).child(ui::kbd(&p, &format!("⌘{n}"))))
                    .child(chips)
                    .child(div().mt_auto().flex().items_center().min_h(px(28.)).child(actions))
                    .into_any_element()
            }
        };

        let mut col = div().w(px(700.)).max_w_full().flex().flex_col().gap(px(16.));
        col = col.child(
            div()
                .flex()
                .flex_wrap()
                .items_end()
                .gap(px(12.))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(260.))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).child("Connect to a database"))
                        .child(div().text_color(p.t2).child(if all == 0 { "Create your first connection to get started." } else { "Pick a saved connection, or create a new one." })),
                )
                .child(
                    div()
                        .w(px(250.))
                        .h(px(32.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(7.))
                        .border_1()
                        .border_color(p.line)
                        .bg(p.bg)
                        .child(crate::assets::icon("search", 14.).text_color(p.t3))
                        .child(div().flex_1().min_w_0().child(Input::new(&self.profile_filter).appearance(false).cleanable(false)))
                        .child(ui::kbd(&p, "⌘F")),
                ),
        );
        if let Some(first) = shown.first() {
            col = col.child(card_of(self, first, 1, true, cx));
        } else {
            col = col.child(div().rounded(px(10.)).border_1().border_color(p.line).bg(p.bg).p(px(22.)).text_color(p.t2).flex().justify_center().child(if all == 0 { "No saved connections yet." } else { "No connections match that filter." }));
        }
        if shown.len() > 1 {
            let label = format!("{} · {}", if filter.is_empty() { "OTHER CONNECTIONS" } else { "MORE MATCHES" }, shown.len() - 1);
            let mut grid = div().flex().flex_wrap().gap(px(12.));
            for (i, prof) in shown.iter().enumerate().skip(1) {
                grid = grid.child(div().flex_1().min_w(px(270.)).flex().flex_col().child(card_of(self, prof, i + 1, false, cx)));
            }
            col = col.child(div().mt(px(8.)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(p.t3).child(label)).child(grid);
        }
        let tile = |id: &'static str, icon: &str, color: Rgba, title: &str, text: &str, key: Option<&str>| {
            div()
                .id(id)
                .flex_1()
                .min_w(px(240.))
                .flex()
                .items_center()
                .gap(px(14.))
                .px(px(16.))
                .py(px(14.))
                .rounded(px(6.))
                .border_1()
                .border_dashed()
                .border_color(p.t3)
                .cursor_pointer()
                .hover(|d| d.bg(p.bg).border_color(p.accent))
                .child(crate::assets::icon(icon, 20.).text_color(color))
                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.)).child(div().font_weight(FontWeight::SEMIBOLD).child(title.to_string())).child(div().text_color(p.t2).child(text.to_string())))
                .when_some(key, |d, k| d.child(ui::kbd(&p, k)))
        };
        col = col
            .child(div().mt(px(8.)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(p.t3).child("ADD A CONNECTION"))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(12.))
                    .child(tile("add-direct", "plus", p.accent, "Direct connection", "Any Postgres server, by host and port.", Some("⌘N")).on_click(cx.listener(|this, _, window, cx| this.open_new_connection(Mode::Direct, window, cx))))
                    .child(tile("add-cloud", "cloud", p.c_db, "Google Cloud SQL", "Sign in with gcloud. No proxy to run.", None).on_click(cx.listener(|this, _, window, cx| this.open_new_connection(Mode::CloudSql, window, cx)))),
            );
        div().flex().justify_center().pt(px(84.)).pb(px(32.)).px(px(40.)).child(col)
    }

    /// Reachability of every saved direct connection: a plain TCP connect and its time.
    pub(crate) fn probe_profiles(&mut self, cx: &mut Context<Self>) {
        for prof in self.store.list().to_vec() {
            let ConnectionMode::Direct(d) = &prof.mode else { continue };
            let addr = format!("{}:{}", d.host, d.port);
            let id = prof.id.clone();
            cx.spawn(async move |this, cx| {
                let r = cx
                    .background_executor()
                    .spawn(async move {
                        use std::net::ToSocketAddrs;
                        let a = addr.to_socket_addrs().ok()?.next()?;
                        let t = std::time::Instant::now();
                        std::net::TcpStream::connect_timeout(&a, std::time::Duration::from_millis(1500)).ok()?;
                        Some((t.elapsed().as_millis() as u32).max(1))
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.probes.insert(id, r);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// Seconds since the epoch when a connection was last used; 0 when never.
    fn last_used(&self, id: &str) -> u64 {
        let h = self.recent.iter().filter(|e| e.profile_id == id).map(|e| e.at).max().unwrap_or(0);
        h.max(self.recent_store.used.get(id).copied().unwrap_or(0))
    }

    /// Which result of a tab the grid keys act on.
    fn active_grid(&self, id: u64) -> Option<usize> {
        match &self.tab(id)?.kind {
            TabKind::Console(c) => c.link.active,
            TabKind::Table(_) => Some(0),
            _ => None,
        }
    }
    pub(crate) fn connected_selected(&self) -> Option<String> {
        match &self.screen {
            Screen::Connected(c) => c.tree.selected.clone(),
            _ => None,
        }
    }

}

/// Keep `Arc` imported for the engine event payloads handled above.
#[allow(dead_code)]
type _Unused = Arc<()>;

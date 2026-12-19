//! The window: profile list, connection editor, connection progress and the
//! schema browser. All GPUI code is here. The view talks to the core only
//! through [`Handle`] and [`Event`]; it never holds a connection.

mod console_tab;
mod ddl_tab;
mod grid;
mod link;
mod plan_tab;
mod table_tab;
mod tabs;
pub(crate) mod ui;

use crate::form::{FormData, Mode};
use crate::theme::{self, Palette};
use crate::tree::{GroupKind, Load, NodeKind, Request, Tree};
use gpui_kit::component::Disableable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use olifant_catalog::QuickOpenHit;
use olifant_connect::{
    CloudSqlLogin, ConnectError, ConnectionMode, IpType, Profile, ProfileStore, SslMode, resolve_password,
};
use olifant_catalog::ObjectKind;
use olifant_catalog::ddl::DdlTarget;
use olifant_engine::{ConsoleId, Engine, Event, Handle, RequestId, RunId, SessionId};
use tabs::{Tab, TabKind};
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedReceiver;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum GBtn {
    Primary,
    Outline,
    Ghost,
}

struct FormInputs {
    name: Entity<InputState>,
    database: Entity<InputState>,
    user: Entity<InputState>,
    password: Entity<InputState>,
    host: Entity<InputState>,
    port: Entity<InputState>,
    ca: Entity<InputState>,
    cert: Entity<InputState>,
    key: Entity<InputState>,
    project: Entity<InputState>,
    region: Entity<InputState>,
    instance: Entity<InputState>,
    key_file: Entity<InputState>,
}

struct FormView {
    data: FormData,
    inputs: FormInputs,
    errors: Vec<String>,
}

struct Connected {
    session: SessionId,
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
    Edit(Box<FormView>),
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
    banner: Option<String>,
    focus: FocusHandle,
    tree_scroll: UniformListScrollHandle,
    quick: Entity<InputState>,
    quick_open: bool,
    quick_hits: Vec<QuickOpenHit>,
    password_input: Entity<InputState>,
    /// The connection list filter on the start page.
    profile_filter: Entity<InputState>,
    /// Inline rename of the connection in the tree, and its right-click menu position.
    rename: Option<Entity<InputState>>,
    tree_menu: Option<Point<Pixels>>,
    /// Overview filter chip: the schema key and the kind of object shown.
    ov_filter: Option<(String, GroupKind)>,
    /// Latest console history, for "Used … ago" and "Jump back in" on the start page.
    recent: Vec<olifant_engine::history::Entry>,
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
        cx.subscribe_in(&profile_filter, window, |_, _, ev: &gpui_kit::component::input::InputEvent, _w, cx| {
            if matches!(ev, gpui_kit::component::input::InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(&quick, window, |this, state, ev: &gpui_kit::component::input::InputEvent, _w, cx| {
            if matches!(ev, gpui_kit::component::input::InputEvent::Change) {
                let q = state.read(cx).value().to_string();
                this.run_quick_open(&q);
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
            plan_w: 260.0,
            drag: None,
            _engine: engine,
            handle,
            store,
            pal: if crate::settings::load_dark() { theme::dark() } else { theme::light() },
            screen: Screen::Home,
            banner: None,
            focus: cx.focus_handle(),
            tree_scroll: UniformListScrollHandle::new(),
            quick,
            quick_open: false,
            quick_hits: vec![],
            password_input,
            profile_filter,
            rename: None,
            tree_menu: None,
            ov_filter: None,
            recent: load_recent(),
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
        this
    }

    // ---- engine events -----------------------------------------------------

    fn on_event(&mut self, ev: Event, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            Event::Connected { request, session, server_version, .. } => {
                let Screen::Connecting { request: r, profile } = &self.screen else { return };
                if *r != request {
                    return;
                }
                let profile = profile.clone();
                let dev_expand: Vec<String> = if cfg!(debug_assertions) {
                    std::env::var("OLIFANT_DEV_EXPAND").map(|v| v.split(',').map(str::to_string).collect()).unwrap_or_default()
                } else {
                    vec![]
                };
                let mut tree = Tree::new(&profile.name, &profile.database);
                let reqs = tree.initial_requests();
                self.want_focus = true;
                self.screen = Screen::Connected(Box::new(Connected { session, profile, version: server_version, tree, dev_expand, tabs: vec![], active_tab: None, next_tab: 0 }));
                self.banner = None;
                self.dispatch(reqs);
            }
            Event::ConnectFailed { request, error } => {
                let Screen::Connecting { request: r, profile } = &self.screen else { return };
                if *r != request {
                    return;
                }
                let profile = profile.clone();
                match error {
                    ConnectError::PasswordRequired => self.screen = Screen::Password { profile },
                    ConnectError::Cancelled => self.screen = Screen::Home,
                    e => {
                        self.banner = Some(format!("Could not connect to {}: {e}", profile.name));
                        self.screen = Screen::Home;
                    }
                }
            }
            Event::Disconnected { .. } => {}
            Event::Databases { result, .. } => {
                if let Some(c) = self.connected_mut() {
                    c.tree.set_databases(result.as_ref().map(|v| v.as_slice()).map_err(|e| e.clone()));
                }
            }
            Event::ServerObjects { result, .. } => {
                if let Some(c) = self.connected_mut() {
                    c.tree.set_server_objects(result.as_deref().map_err(|e| e.clone()));
                }
            }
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
                    c.tree.set_table_details(&database, oid, result.as_deref().map_err(|e| e.clone()));
                }
            }
            Event::Console(ev) => self.on_console_event(ev, window, cx),
            Event::Ddl { request, result, .. } => self.on_ddl(request, result, window, cx),
            Event::QuickOpen { query, hits, .. } => {
                if self.quick.read(cx).value().as_ref() == query {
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
        let dev_password = if cfg!(debug_assertions) { std::env::var("OLIFANT_DEV_PASSWORD").ok() } else { None };
        let remembered = if profile.remember_password && typed_password.is_none() && dev_password.is_none() {
            resolve_password(&KeychainReader(&self.store), &profile.id, true, None).ok().flatten()
        } else {
            None
        };
        let password = typed_password.or(remembered).or(dev_password);
        if profile.needs_password() && password.is_none() {
            self.screen = Screen::Password { profile };
        } else {
            let request = self.handle.connect(profile.clone(), password);
            self.screen = Screen::Connecting { request, profile };
        }
        self.banner = None;
        cx.notify();
    }

    fn disconnect(&mut self, cx: &mut Context<Self>) {
        self.recent = load_recent();
        if let Screen::Connected(c) = &self.screen {
            self.handle.disconnect(c.session);
        }
        self.screen = Screen::Home;
        self.quick_hits.clear();
        self.quick_open = false;
        cx.notify();
    }

    fn new_form(&mut self, data: FormData, window: &mut Window, cx: &mut Context<Self>) {
        let pw = if let Some(id) = &data.id { self.store.password(id).ok().flatten().unwrap_or_default() } else { String::new() };
        let mk = |w: &mut Window, cx: &mut Context<Self>, ph: &str, v: &str| input(w, cx, ph, v);
        let inputs = FormInputs {
            name: mk(window, cx, "Profile name", &data.name),
            database: mk(window, cx, "postgres", &data.database),
            user: mk(window, cx, "User (IAM: your email)", &data.user),
            password: cx.new(|cx| InputState::new(window, cx).placeholder("Password").masked(true).default_value(pw)),
            host: mk(window, cx, "Host", &data.host),
            port: mk(window, cx, "5432", &data.port),
            ca: mk(window, cx, "Root certificate (PEM), optional", &data.ca_cert_path),
            cert: mk(window, cx, "Client certificate (PEM), optional", &data.client_cert_path),
            key: mk(window, cx, "Client key (PEM), optional", &data.client_key_path),
            project: mk(window, cx, "Google Cloud project", &data.project),
            region: mk(window, cx, "Region, e.g. europe-west4", &data.region),
            instance: mk(window, cx, "Instance name", &data.instance),
            key_file: mk(window, cx, "Service-account key file, optional", &data.key_file),
        };
        self.screen = Screen::Edit(Box::new(FormView { data, inputs, errors: vec![] }));
        cx.notify();
    }

    fn save_form(&mut self, connect_after: bool, cx: &mut Context<Self>) {
        let Screen::Edit(f) = &mut self.screen else { return };
        let v = |e: &Entity<InputState>| e.read(cx).value().to_string();
        f.data.name = v(&f.inputs.name);
        f.data.database = v(&f.inputs.database);
        f.data.user = v(&f.inputs.user);
        f.data.host = v(&f.inputs.host);
        f.data.port = v(&f.inputs.port);
        f.data.ca_cert_path = v(&f.inputs.ca);
        f.data.client_cert_path = v(&f.inputs.cert);
        f.data.client_key_path = v(&f.inputs.key);
        f.data.project = v(&f.inputs.project);
        f.data.region = v(&f.inputs.region);
        f.data.instance = v(&f.inputs.instance);
        f.data.key_file = v(&f.inputs.key_file);
        let password = v(&f.inputs.password);
        let profile = match f.data.to_profile() {
            Ok(p) => p,
            Err(errs) => {
                f.errors = errs;
                cx.notify();
                return;
            }
        };
        let exists = self.store.get(&profile.id).is_some();
        let pw = (!password.is_empty()).then_some(password.as_str());
        let res = if exists { self.store.update(profile.clone(), pw) } else { self.store.create(profile.clone(), pw) };
        match res {
            Ok(()) => {
                // The profile was saved; the typed password is used for this connect even if not stored.
                let typed = (!password.is_empty()).then_some(password);
                let saved = self.store.get(&profile.id).cloned().unwrap_or(profile);
                if connect_after {
                    self.connect_profile(saved, typed, cx);
                } else {
                    self.screen = Screen::Home;
                }
            }
            Err(e) => {
                if let Screen::Edit(f) = &mut self.screen {
                    f.errors = vec![e.to_string()];
                }
            }
        }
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
        self.tree_menu = None;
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
                };
                this.drag = Some(Drag { kind, from, start });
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

    fn on_key_inner(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = ev.keystroke.modifiers;
        let key = ev.keystroke.key.as_str();
        // Main modifier: Cmd on macOS, Ctrl elsewhere.
        if m.secondary(cx) && (key == "p" || key == "k") && matches!(self.screen, Screen::Connected(_)) {
            self.quick_open = true;
            let q = self.quick.clone();
            q.update(cx, |s, cx| s.focus(window, cx));
            cx.notify();
            return;
        }
        if matches!(self.screen, Screen::Home) {
            if m.secondary(cx) && key == "n" {
                self.new_form(FormData::default(), window, cx);
                return;
            }
            if m.secondary(cx) && key == "f" {
                let f = self.profile_filter.clone();
                f.update(cx, |s, cx| s.focus(window, cx));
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
            if key == "escape" && self.has_open_edit(id) {
                self.cancel_cell_edit(id, window, cx);
                return;
            }
            if m.secondary(cx) && key == "w" {
                self.close_tab(id, window, cx);
                return;
            }
            if self.grid_focus.is_focused(window)
                && let Some(g) = self.active_grid(id)
                && self.grid_key(id, g, ev, window, cx)
            {
                return;
            }
        }
        if m.secondary(cx) && key == "t" {
            self.open_console_tab(None, window, cx);
            return;
        }
        if key == "escape" && (self.rename.is_some() || self.tree_menu.is_some()) {
            self.rename = None;
            self.tree_menu = None;
            window.focus(&self.focus, cx);
            cx.notify();
            return;
        }
        if key == "f2" && matches!(self.screen, Screen::Connected(_)) {
            self.begin_rename(window, cx);
            return;
        }
        if key == "escape" && self.quick_open {
            self.quick_open = false;
            window.focus(&self.focus, cx);
            cx.notify();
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
                    "enter" => c.tree.activate(),
                    "f5" => match c.tree.selected.clone() {
                        Some(k) => c.tree.refresh(&k),
                        None => vec![],
                    },
                    _ => return,
                }
            }
            None => return,
        };
        if let Some(c) = self.connected_mut() {
            if c.tree.selected != selected_before {
                if let Some(k) = &c.tree.selected {
                    let ix = c.tree.rows().iter().position(|r| &r.key == k);
                    if let Some(ix) = ix {
                        self.tree_scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
                    }
                }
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
        let p = self.pal;
        let fg = match style {
            GBtn::Primary => p.accent_fg,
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
            .when(disabled, |d| d.opacity(0.45))
            .when(!disabled, |d| {
                d.cursor_pointer().hover(|d| match style {
                    GBtn::Primary => d.bg(p.accent),
                    _ => d.bg(p.raised).text_color(p.text),
                })
            })
            .when_some(icon, |d, name| d.child(crate::assets::icon(name, 14.).text_color(if style == GBtn::Primary { p.accent_fg } else { p.t2 })))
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

    fn badge(&self, text: &str) -> Div {
        let p = self.pal;
        div()
            .px_2()
            .rounded_sm()
            .bg(p.amber_bg)
            .text_color(p.amber)
            .text_xs()
            .font_weight(FontWeight::BOLD)
            .child(text.to_string())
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
            // A production connection carries an amber bar across the whole window.
            .when(production, |d| {
                d.child(
                    div()
                        .h(px(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(p.amber_bg)
                        .text_color(p.amber)
                        .text_xs()
                        .font_weight(FontWeight::BOLD)
                        .child("PRODUCTION"),
                )
            })
            .child(div().flex_1().min_h_0().child(body))
    }
}

impl AppView {
    // ---- start screens -----------------------------------------------------

    fn render_start(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let top_bar = div()
            .h(px(44.))
            .flex_none()
            .px(px(14.))
            .flex()
            .items_center()
            .gap(px(10.))
            .border_b_1()
            .border_color(p.line)
            .bg(p.panel)
            .child(crate::assets::logo(26.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Olifant"))
            .child(div().flex_1())
            .child(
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
                    })),
            );

        let banner = self.banner.clone();
        let body: AnyElement = match &self.screen {
            Screen::Edit(_) => self.render_form(cx).into_any_element(),
            Screen::Connecting { request, profile } => {
                let request = *request;
                div()
                    .p_6()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().text_lg().child(format!("Connecting to {}…", profile.name)))
                    .child(div().text_color(p.t3).child(mode_label(profile)))
                    .child(self.gbtn("cancel", None, "Cancel", GBtn::Outline, false).on_click(cx.listener(move |this, _, _, cx| {
                        this.handle.cancel_connect(request);
                        cx.notify();
                    })))
                    .into_any_element()
            }
            Screen::Password { profile } => {
                let prof = profile.clone();
                div()
                    .p_6()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .w(px(420.))
                    .child(div().text_lg().child(format!("Password for {}", profile.name)))
                    .child(div().text_color(p.t3).child(format!("{} · {}", profile.user, mode_label(profile))))
                    .child(Input::new(&self.password_input))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(self.gbtn("pw-go", None, "Connect", GBtn::Primary, false).on_click(cx.listener(move |this, _, _, cx| {
                                let pw = this.password_input.read(cx).value().to_string();
                                if !pw.is_empty() {
                                    this.connect_profile(prof.clone(), Some(pw), cx);
                                }
                            })))
                            .child(self.gbtn("pw-cancel", None, "Cancel", GBtn::Outline, false).on_click(cx.listener(|this, _, _, cx| {
                                this.screen = Screen::Home;
                                cx.notify();
                            }))),
                    )
                    .into_any_element()
            }
            _ => self.render_home(cx).into_any_element(),
        };
        let _ = window;
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.panel)
            .child(top_bar)
            .when_some(banner, |d, b| d.child(div().mx_3().mt_3().p_2().rounded_md().bg(p.amber_bg).text_color(p.red).child(b)))
            .child(div().id("main").flex_1().min_h_0().overflow_y_scroll().child(body))
    }

    /// The home page: saved connections, Cloud SQL, recent work and shortcuts.
    fn render_home(&mut self, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let filter = self.profile_filter.read(cx).value().to_lowercase();
        let now = olifant_engine::history::now();
        let profiles: Vec<Profile> =
            self.store.list().iter().filter(|x| filter.is_empty() || x.name.to_lowercase().contains(&filter)).cloned().collect();
        let tints = [p.c_fn, p.c_view, p.c_table, p.c_seq];

        let mut card = div().flex().flex_col().rounded(px(8.)).border_1().border_color(p.line).bg(p.bg).overflow_hidden();
        if profiles.is_empty() {
            card = card.child(div().p_4().text_color(p.t3).child(if self.store.list().is_empty() {
                "No connections yet. Create one to get started."
            } else {
                "No connection matches the filter."
            }));
        }
        let count = profiles.len();
        for (i, prof) in profiles.into_iter().enumerate() {
            let id = prof.id.clone();
            let (id_edit, id_dup, id_del) = (prof.id.clone(), prof.id.clone(), prof.id.clone());
            let for_connect = prof.clone();
            let tint = tints[i % tints.len()];
            let used = self.recent.iter().filter(|e| e.profile_id == prof.id).map(|e| e.at).max().map(|at| format!("Used {}", ago(now, at)));
            let icon_btn = |key: String, name: &str| {
                div()
                    .id(SharedString::from(key))
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|d| d.bg(p.raised))
                    .child(crate::assets::icon(name, 14.).text_color(p.t2))
            };
            let connect = self
                .gbtn(SharedString::from(format!("c-{id}")), None, "Connect", if i == 0 { GBtn::Primary } else { GBtn::Outline }, false)
                .on_click(cx.listener(move |this, _, _, cx| this.connect_profile(for_connect.clone(), None, cx)));
            card = card.child(
                div()
                    .id(SharedString::from(format!("profile-{id}")))
                    .px(px(16.))
                    .py(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .when(i + 1 < count, |d| d.border_b_1().border_color(p.line2))
                    .child(
                        div()
                            .size(px(40.))
                            .flex_none()
                            .rounded(px(8.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(tint.opacity(0.14))
                            .child(crate::assets::icon("db", 20.).text_color(tint)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().font_weight(FontWeight::SEMIBOLD).whitespace_nowrap().child(prof.name.clone()))
                                    .when(prof.production, |d| d.child(self.badge("PRODUCTION")))
                                    .when(prof.read_only, |d| d.child(div().text_xs().text_color(p.t3).child("read-only"))),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_family(crate::theme::MONO)
                                    .text_color(p.t2)
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .child(format!("{} · {}", mode_label(&prof), prof.database)),
                            ),
                    )
                    .when_some(used, |d, t| d.child(div().text_color(p.t2).text_size(px(12.)).flex_none().whitespace_nowrap().mr(px(6.)).child(t)))
                    .child(icon_btn(format!("e-{id}"), "pencil").on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(p) = this.store.get(&id_edit).cloned() {
                            this.new_form(FormData::from_profile(&p), window, cx);
                        }
                    })))
                    .child(icon_btn(format!("d-{id}"), "copy").on_click(cx.listener(move |this, _, _, cx| {
                        if let Err(e) = this.store.duplicate(&id_dup) {
                            this.banner = Some(e.to_string());
                        }
                        cx.notify();
                    })))
                    .child(icon_btn(format!("x-{id}"), "trash").on_click(cx.listener(move |this, _, _, cx| {
                        if let Err(e) = this.store.delete(&id_del) {
                            this.banner = Some(e.to_string());
                        }
                        cx.notify();
                    })))
                    .child(connect),
            );
        }

        let cloud = div()
            .px(px(16.))
            .py(px(14.))
            .flex()
            .items_center()
            .gap(px(12.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.line)
            .bg(p.bg)
            .child(
                div()
                    .size(px(40.))
                    .flex_none()
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(p.c_db.opacity(0.14))
                    .child(crate::assets::icon("cloud", 20.).text_color(p.c_db)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Google Cloud SQL"))
                    .child(div().text_color(p.t2).whitespace_nowrap().overflow_hidden().child("Add an instance with your gcloud sign-in. No proxy to run.")),
            )
            .child(self.gbtn("add-instance", None, "Add instance", GBtn::Outline, false).on_click(cx.listener(|this, _, window, cx| {
                let data = FormData { mode: Mode::CloudSql, ..FormData::default() };
                this.new_form(data, window, cx)
            })));

        let left = div()
            .w(px(640.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(div().text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child("Connect to a database"))
            .child(div().mt(px(-10.)).text_color(p.t2).child("Pick a saved connection, or create a new one."))
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .h(px(34.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .rounded(px(7.))
                            .border_1()
                            .border_color(p.line)
                            .bg(p.bg)
                            .child(crate::assets::icon("search", 14.).text_color(p.t3))
                            .child(div().flex_1().min_w_0().child(Input::new(&self.profile_filter).appearance(false).cleanable(false))),
                    )
                    .child(
                        self.gbtn("new", Some("plus"), "New connection", GBtn::Outline, false)
                            .h(px(34.))
                            .on_click(cx.listener(|this, _, window, cx| this.new_form(FormData::default(), window, cx))),
                    ),
            )
            .child(card)
            .child(cloud);

        // Jump back in: the latest distinct statements, each opening its connection.
        let mut recent_rows: Vec<&olifant_engine::history::Entry> = vec![];
        for e in &self.recent {
            let first = e.sql.lines().next().unwrap_or("").trim();
            if first.is_empty() || recent_rows.iter().any(|r| r.sql.lines().next().unwrap_or("").trim() == first && r.profile_id == e.profile_id) {
                continue;
            }
            recent_rows.push(e);
            if recent_rows.len() == 3 {
                break;
            }
        }
        let mut jump = div().flex().flex_col().rounded(px(8.)).border_1().border_color(p.line).bg(p.bg).overflow_hidden();
        let n_recent = recent_rows.len();
        for (i, e) in recent_rows.into_iter().enumerate() {
            let first: String = e.sql.lines().next().unwrap_or("").trim().chars().take(40).collect();
            let profile = self.store.get(&e.profile_id).cloned();
            jump = jump.child(
                div()
                    .id(("jump", i))
                    .px(px(14.))
                    .py(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .when(i + 1 < n_recent, |d| d.border_b_1().border_color(p.line2))
                    .when(profile.is_some(), |d| d.cursor_pointer().hover(|d| d.bg(p.panel)))
                    .child(crate::assets::icon("term", 14.).text_color(p.c_fn))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().font_family(crate::theme::MONO).text_size(px(12.)).overflow_hidden().whitespace_nowrap().child(first))
                            .child(div().text_size(px(12.)).text_color(p.t2).child(format!("{} · {}", e.profile_name, ago(now, e.at)))),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(prof) = profile.clone() {
                            this.connect_profile(prof, None, cx);
                        }
                    })),
            );
        }
        let key_row = |k: &str, text: &str| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .min_w(px(24.))
                        .px(px(5.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(p.line)
                        .bg(p.bg)
                        .text_size(px(11.))
                        .text_color(p.t3)
                        .flex()
                        .justify_center()
                        .child(k.to_string()),
                )
                .child(div().text_color(p.t2).child(text.to_string()))
        };
        let label = |t: &str| div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(p.t2).child(t.to_string());
        let right = div()
            .w(px(300.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(10.))
            .pt(px(6.))
            .when(n_recent > 0, |d| d.child(label("Jump back in")).child(jump).child(div().h(px(6.))))
            .child(label("Shortcuts"))
            .child(key_row("↵", "Connect to the first connection"))
            .child(key_row("⌘N", "New connection"))
            .child(key_row("⌘F", "Filter connections"));

        div().flex().justify_center().pt(px(56.)).pb(px(40.)).child(div().flex().gap(px(36.)).child(left).child(right))
    }

    fn render_form(&mut self, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let Screen::Edit(f) = &self.screen else { return div() };
        let data = f.data.clone();
        let errors = f.errors.clone();
        let i = &f.inputs;
        let (name, database, user, password) = (i.name.clone(), i.database.clone(), i.user.clone(), i.password.clone());
        let (host, port, ca, cert, key) = (i.host.clone(), i.port.clone(), i.ca.clone(), i.cert.clone(), i.key.clone());
        let (project, region, instance, key_file) = (i.project.clone(), i.region.clone(), i.instance.clone(), i.key_file.clone());

        let mode_row = div()
            .flex()
            .gap_2()
            .child(self.chip("m-direct", "Direct", data.mode == Mode::Direct).on_click(cx.listener(|this, _, _, cx| {
                this.set_form(|d| d.mode = Mode::Direct, cx)
            })))
            .child(self.chip("m-cloud", "Cloud SQL, native", data.mode == Mode::CloudSql).on_click(cx.listener(
                |this, _, _, cx| this.set_form(|d| d.mode = Mode::CloudSql, cx),
            )));

        let mut form = div()
            .p_6()
            .w(px(560.))
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(if data.id.is_some() { "Edit connection" } else { "New connection" }))
            .child(mode_row)
            .child(self.field("Profile name", Input::new(&name)))
            .child(self.field("Database", Input::new(&database)));

        match data.mode {
            Mode::Direct => {
                form = form
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(div().flex_1().child(self.field("Host", Input::new(&host))))
                            .child(div().w(px(110.)).child(self.field("Port", Input::new(&port)))),
                    )
                    .child(self.field("User", Input::new(&user)))
                    .child(self.field("Password", Input::new(&password)))
                    .child(
                        self.field(
                            "SSL mode",
                            div().flex().gap_1().children(
                                [
                                    (SslMode::Disable, "disable"),
                                    (SslMode::Prefer, "prefer"),
                                    (SslMode::Require, "require"),
                                    (SslMode::VerifyCa, "verify-ca"),
                                    (SslMode::VerifyFull, "verify-full"),
                                ]
                                .into_iter()
                                .map(|(m, l)| {
                                    self.chip(SharedString::from(format!("ssl-{l}")), l, data.ssl_mode == m).on_click(
                                        cx.listener(move |this, _, _, cx| this.set_form(|d| d.ssl_mode = m, cx)),
                                    )
                                }),
                            ),
                        ),
                    )
                    .child(self.field("Root certificate", Input::new(&ca)))
                    .child(self.field("Client certificate", Input::new(&cert)))
                    .child(self.field("Client key", Input::new(&key)));
            }
            Mode::CloudSql => {
                form = form
                    .child(self.field("Google Cloud project", Input::new(&project)))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(div().flex_1().child(self.field("Instance", Input::new(&instance))))
                            .child(div().flex_1().child(self.field("Region", Input::new(&region)))),
                    )
                    .child(
                        self.field(
                            "Login",
                            div()
                                .flex()
                                .gap_1()
                                .child(self.chip("l-iam", "IAM (no password)", data.login == CloudSqlLogin::Iam).on_click(
                                    cx.listener(|this, _, _, cx| this.set_form(|d| d.login = CloudSqlLogin::Iam, cx)),
                                ))
                                .child(self.chip("l-pw", "Database password", data.login == CloudSqlLogin::Password).on_click(
                                    cx.listener(|this, _, _, cx| this.set_form(|d| d.login = CloudSqlLogin::Password, cx)),
                                )),
                        ),
                    )
                    .child(self.field("User", Input::new(&user)))
                    .when(data.login == CloudSqlLogin::Password, |d| d.child(self.field("Password", Input::new(&password))))
                    .child(
                        self.field(
                            "Address",
                            div().flex().gap_1().children(
                                [
                                    (IpType::Public, "public"),
                                    (IpType::Private, "private"),
                                    (IpType::PrivateServiceConnect, "Private Service Connect"),
                                ]
                                .into_iter()
                                .map(|(t, l)| {
                                    self.chip(SharedString::from(format!("ip-{l}")), l, data.ip_type == t).on_click(
                                        cx.listener(move |this, _, _, cx| this.set_form(|d| d.ip_type = t, cx)),
                                    )
                                }),
                            ),
                        ),
                    )
                    .child(self.field("Service-account key file (otherwise gcloud application default credentials)", Input::new(&key_file)));
            }
        }

        form = form
            .child(
                div()
                    .flex()
                    .gap_4()
                    .when(data.mode == Mode::Direct || data.login == CloudSqlLogin::Password, |d| {
                        d.child(Checkbox::new("remember").label("Remember password in keychain").checked(data.remember_password).on_click(
                            cx.listener(|this, v: &bool, _, cx| {
                                let v = *v;
                                this.set_form(move |d| d.remember_password = v, cx)
                            }),
                        ))
                    })
                    .child(Checkbox::new("readonly").label("Read-only").checked(data.read_only).on_click(cx.listener(
                        |this, v: &bool, _, cx| {
                            let v = *v;
                            this.set_form(move |d| d.read_only = v, cx)
                        },
                    )))
                    .child(Checkbox::new("prod").label("Production").checked(data.production).on_click(cx.listener(
                        |this, v: &bool, _, cx| {
                            let v = *v;
                            this.set_form(move |d| d.production = v, cx)
                        },
                    ))),
            )
            .children(errors.into_iter().map(|e| div().text_color(p.red).child(e)))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(Button::new("save-connect").primary().label("Save and connect").on_click(cx.listener(|this, _, _, cx| this.save_form(true, cx))))
                    .child(Button::new("save").label("Save").on_click(cx.listener(|this, _, _, cx| this.save_form(false, cx))))
                    .child(Button::new("form-cancel").label("Cancel").on_click(cx.listener(|this, _, _, cx| {
                        this.screen = Screen::Home;
                        cx.notify();
                    }))),
            );
        form
    }

    fn set_form(&mut self, f: impl FnOnce(&mut FormData), cx: &mut Context<Self>) {
        if let Screen::Edit(form) = &mut self.screen {
            f(&mut form.data);
        }
        cx.notify();
    }

    // ---- connected ---------------------------------------------------------

    fn render_connected(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let Screen::Connected(c) = &self.screen else { return div() };
        let rows = c.tree.rows();
        let selected = c.tree.selected.clone();
        let show_system = c.tree.show_system;
        let profile = c.profile.clone();
        let version = c.version.split_whitespace().next().unwrap_or_default().to_string();
        let detail = self.render_detail(cx);
        let tab_bar = self.render_tab_bar(cx);
        let tab_body = self.render_active_tab(window, cx);
        let n = rows.len();
        let scroll = self.tree_scroll.clone();
        let quick_open = self.quick_open;
        let hits = self.quick_hits.clone();

        let strip = if profile.production { p.red } else { p.teal };
        let ghost = |id: &'static str, label: String| {
            div()
                .id(id)
                .h(px(28.))
                .px(px(9.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(6.))
                .text_color(p.t2)
                .cursor_pointer()
                .hover(|d| d.bg(p.raised).text_color(p.text))
                .when(!label.is_empty(), |d| d.child(label))
        };
        let header = div()
            .h(px(43.))
            .flex_none()
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(10.))
            .border_b_1()
            .border_color(p.line)
            .bg(p.panel)
            .child(crate::assets::logo(26.))
            .child(
                div()
                    .h(px(28.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.bg)
                    .child(div().size(px(8.)).rounded_full().bg(p.teal))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(profile.name.clone()))
                    .child(div().text_color(p.t3).child(profile.database.clone()))
                    .child(crate::assets::icon("chev-d", 12.).text_color(p.t3)),
            )
            .when(profile.production, |d| d.child(self.badge("PRODUCTION")))
            .when(profile.read_only, |d| d.child(div().text_xs().text_color(p.t3).child("read-only")))
            .child(div().flex_1())
            .child(
                div()
                    .w(px(410.))
                    .h(px(28.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(9.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.bg)
                    .child(crate::assets::icon("search", 13.).text_color(p.t3))
                    .child(div().flex_1().min_w_0().child(Input::new(&self.quick).appearance(false).cleanable(false)))
                    .child(
                        div()
                            .px(px(5.))
                            .rounded(px(4.))
                            .border_1()
                            .border_color(p.line)
                            .text_size(px(11.))
                            .text_color(p.t3)
                            .child("⌘K"),
                    ),
            )
            .child(div().flex_1())
            .child(
                div()
                    .id("sys")
                    .h(px(28.))
                    .px(px(9.))
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .when(show_system, |d| d.bg(p.sel).text_color(p.accent))
                    .when(!show_system, |d| d.text_color(p.t2))
                    .cursor_pointer()
                    .hover(|d| d.bg(p.raised))
                    .child("System schemas")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let reqs = match this.connected_mut() {
                            Some(c) => {
                                let on = !c.tree.show_system;
                                c.tree.set_show_system(on)
                            }
                            None => vec![],
                        };
                        this.dispatch(reqs);
                        cx.notify();
                    })),
            )
            .child(ghost("disconnect", "Disconnect".into()).on_click(cx.listener(|this, _, _, cx| this.disconnect(cx))))
            .child(
                ghost("theme2", String::new())
                    .child(crate::assets::icon(if p.dark { "sun" } else { "moon" }, 14.).text_color(p.t2))
                    .child(if p.dark { "Light" } else { "Dark" })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_theme(window, cx);
                        cx.notify();
                    })),
            );

        let explorer_head = div()
            .h(px(36.))
            .flex_none()
            .px(px(14.))
            .flex()
            .items_center()
            .child(div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(p.t3).child("EXPLORER"))
            .child(div().flex_1())
            .child(
                div()
                    .id("refresh")
                    .size(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .cursor_pointer()
                    .hover(|d| d.bg(p.raised))
                    .child(crate::assets::icon("refresh", 14.).text_color(p.t2))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let reqs = match this.connected_mut() {
                            Some(c) => match c.tree.selected.clone() {
                                Some(k) => c.tree.refresh(&k),
                                None => vec![],
                            },
                            None => vec![],
                        };
                        this.dispatch(reqs);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("new-console")
                    .size(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .cursor_pointer()
                    .hover(|d| d.bg(p.raised))
                    .child(crate::assets::icon("plus", 14.).text_color(p.t2))
                    .on_click(cx.listener(|this, _, window, cx| this.open_console_tab(None, window, cx))),
            );

        let status_bar = div()
            .h(px(24.))
            .flex_none()
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(14.))
            .bg(if p.dark { p.green_bg } else { rgb(0xD6EAE4) })
            .text_size(px(12.))
            .text_color(p.t2)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(div().size(px(6.)).rounded_full().bg(p.teal))
                    .child(format!("PostgreSQL {version}")),
            )
            .child(mode_label(&profile))
            .child("Ready");

        let list = uniform_list(
            "tree",
            n,
            cx.processor(move |this: &mut Self, range: std::ops::Range<usize>, _w, cx| {
                let p = this.pal;
                let rows = match &this.screen {
                    Screen::Connected(c) => c.tree.rows(),
                    _ => vec![],
                };
                range
                    .filter_map(|ix| rows.get(ix).cloned().map(|r| (ix, r)))
                    .map(|(ix, r)| {
                        let key = r.key.clone();
                        let is_sel = this.connected_selected().as_deref() == Some(r.key.as_str());
                        let status = match &r.load {
                            Load::Loading => Some(("loading…".to_string(), p.t3)),
                            Load::Failed(m) => Some((m.clone(), p.red)),
                            _ => None,
                        };
                        let kind_color = match r.kind {
                            NodeKind::Group(_) => p.t2,
                            NodeKind::Object(_) | NodeKind::Schema | NodeKind::Database => p.text,
                            _ => p.t2,
                        };
                        let kind_icon: Option<(&str, Rgba)> = match r.kind {
                            NodeKind::Database => Some(("db", p.c_db)),
                            NodeKind::Schema => Some(("schema", p.c_schema)),
                            NodeKind::Object(k) => Some(match k {
                                ObjectKind::Table | ObjectKind::PartitionedTable | ObjectKind::ForeignTable => ("table", p.c_table),
                                ObjectKind::View | ObjectKind::MaterializedView => ("view", p.c_view),
                                ObjectKind::Sequence => ("seq", p.c_seq),
                                ObjectKind::Function | ObjectKind::Procedure => ("fn", p.c_fn),
                                _ => ("type", p.c_type),
                            }),
                            _ => None,
                        };
                        // The design shows a kind label only where it adds something (`partitioned`).
                        let detail = r.detail.clone().filter(|d| match r.kind {
                            NodeKind::Object(k) => k != ObjectKind::Table && d != k.label() || d == "partitioned",
                            _ => true,
                        });
                        let mono_detail = matches!(r.kind, NodeKind::Leaf);
                        let is_server = matches!(r.kind, NodeKind::Server);
                        div()
                            .id(ix)
                            .h(px(26.))
                            .mx(px(6.))
                            .pl(px(6. + 14. * r.depth as f32))
                            .pr(px(8.))
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .cursor_pointer()
                            .when(is_sel, |d| d.bg(p.sel))
                            .hover(|d| d.bg(p.raised))
                            .child(div().w(px(14.)).flex_none().when(r.expandable, |d| {
                                d.child(crate::assets::icon(if r.expanded { "chev-d" } else { "chev-r" }, 12.).text_color(p.t3))
                            }))
                            .when_some(kind_icon, |d, (name, color)| d.child(crate::assets::icon(name, 14.).text_color(color)))
                            .child(match (&this.rename, r.kind) {
                                (Some(state), NodeKind::Server) => div()
                                    .w(px(210.))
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
                                    .text_color(kind_color)
                                    .when(matches!(r.kind, NodeKind::Server), |d| d.font_weight(FontWeight::SEMIBOLD))
                                    .child(r.label.clone())
                                    .into_any_element(),
                            })
                            .child(div().flex_1())
                            .when_some(detail, |d, t| {
                                d.child(
                                    div()
                                        .text_color(p.t3)
                                        .text_size(px(11.))
                                        .overflow_hidden()
                                        .when(mono_detail, |d| d.font_family(crate::theme::MONO))
                                        .child(t),
                                )
                            })
                            .when_some(status, |d, (t, c)| d.child(div().text_color(c).text_xs().child(t)))
                            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                                if is_server && ev.click_count() >= 2 {
                                    this.begin_rename(window, cx);
                                    return;
                                }
                                if this.rename.is_some() {
                                    return;
                                }
                                this.tree_click(&key, cx);
                                window.focus(&this.focus, cx);
                            }))
                            .when(is_server, |d| {
                                d.on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                                        this.tree_menu = Some(ev.position);
                                        cx.notify();
                                    }),
                                )
                            })
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&scroll)
        .size_full();
        let _ = selected;

        let overlay = quick_open.then(|| {
            div()
                .absolute()
                .top(px(48.))
                .right(px(12.))
                .w(px(360.))
                .p_1()
                .rounded_md()
                .border_1()
                .border_color(p.line)
                .bg(p.bg)
                .shadow_md()
                .flex()
                .flex_col()
                .when(hits.is_empty(), |d| d.child(div().p_2().text_color(p.t3).child("Type to search loaded objects")))
                .children(hits.into_iter().enumerate().map(|(ix, h)| {
                    let (db, oid) = (h.object.schema.clone(), h.object.oid);
                    let _ = db;
                    div()
                        .id(SharedString::from(format!("hit-{ix}")))
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .cursor_pointer()
                        .hover(|d| d.bg(p.raised))
                        .flex()
                        .gap_2()
                        .child(div().child(h.object.display_name()))
                        .child(div().text_color(p.t3).text_xs().child(format!("{} · {}", h.object.kind.label(), h.object.schema)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let database = match &this.screen {
                                Screen::Connected(c) => c.profile.database.clone(),
                                _ => return,
                            };
                            if let Some(c) = this.connected_mut() {
                                c.tree.reveal_object(&database, oid);
                            }
                            this.quick_open = false;
                            window.focus(&this.focus, cx);
                            cx.notify();
                        }))
                }))
        });

        let menu = self.tree_menu.map(|pos| {
            div()
                .id("tree-menu")
                .absolute()
                .left(pos.x)
                .top(pos.y)
                .w(px(160.))
                .p_1()
                .rounded_md()
                .border_1()
                .border_color(p.line)
                .bg(p.bg)
                .shadow_md()
                .occlude()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.tree_menu = None;
                    cx.notify();
                }))
                .child(
                    div()
                        .id("menu-rename")
                        .h(px(28.))
                        .px_2()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded_sm()
                        .cursor_pointer()
                        .hover(|d| d.bg(p.raised))
                        .child(crate::assets::icon("pencil", 14.).text_color(p.t2))
                        .child("Rename")
                        .child(div().flex_1())
                        .child(div().text_size(px(11.)).text_color(p.t3).child("F2"))
                        .on_click(cx.listener(|this, _, window, cx| this.begin_rename(window, cx))),
                )
        });

        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .child(div().h(px(3.)).flex_none().bg(strip))
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(
                        div()
                            .w(px(self.tree_w))
                            .h_full()
                            .flex_none()
                            .flex()
                            .flex_col()
                            .bg(p.panel)
                            .child(explorer_head)
                            .child(div().flex_1().min_h_0().child(list)),
                    )
                    .child(self.splitter("split-tree", Split::Tree, true, cx))
                    .child(
                        div().flex_1().h_full().min_w_0().flex().flex_col().child(tab_bar).child(match tab_body {
                            Some(b) => div().flex_1().min_h_0().child(b).into_any_element(),
                            None => div().id("detail").flex_1().min_h_0().overflow_y_scroll().child(detail).into_any_element(),
                        }),
                    ),
            )
            .child(status_bar)
            .children(overlay)
            .children(menu)
    }

    /// Which result of a tab the grid keys act on.
    fn active_grid(&self, id: u64) -> Option<usize> {
        match &self.tab(id)?.kind {
            TabKind::Console(c) => c.link.active,
            TabKind::Table(_) => Some(0),
            _ => None,
        }
    }

    /// What the selected tree item can open.
    fn node_actions(&self, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let Screen::Connected(c) = &self.screen else { return div() };
        let Some(node) = c.tree.selected_node() else { return div() };
        let mut row = div().flex().flex_wrap().gap_2();
        match node.kind {
            NodeKind::Object(kind) => {
                let (db, schema, name, oid) = (node.db.clone().unwrap_or_default(), node.schema.clone().unwrap_or_default(), node.label.clone(), node.oid.unwrap_or(0));
                if matches!(kind, ObjectKind::Table | ObjectKind::PartitionedTable | ObjectKind::View | ObjectKind::MaterializedView | ObjectKind::ForeignTable) {
                    let (db2, schema2, name2) = (db.clone(), schema.clone(), name.clone());
                    row = row.child(self.gbtn("act-open", None, "Open data", GBtn::Primary, false).on_click(cx.listener(move |this, _, window, cx| {
                        this.open_table_tab(db2.clone(), schema2.clone(), name2.clone(), oid, kind, window, cx)
                    })));
                    let (schema3, name3) = (schema.clone(), name.clone());
                    row = row.child(self.gbtn("act-select", None, "Query in console", GBtn::Outline, false).on_click(cx.listener(move |this, _, window, cx| {
                        let q = |s: &str| format!("\"{}\"", s.replace('\"', "\"\""));
                        this.open_console_tab(Some(format!("select * from {}.{} limit 100;", q(&schema3), q(&name3))), window, cx)
                    })));
                }
                let title = name.clone();
                row = row.child(self.gbtn("act-ddl", None, "Show DDL", GBtn::Outline, false).on_click(cx.listener(move |this, _, window, cx| {
                    this.open_ddl_tab(title.clone(), db.clone(), DdlTarget::Object { oid, kind }, window, cx)
                })));
            }
            NodeKind::Leaf => {
                if let Some((db, table_oid, group, name)) = c.tree.leaf_ddl(&node.key) {
                    let target = match group {
                        GroupKind::Indexes => Some(DdlTarget::Index { table_oid, name: name.clone() }),
                        GroupKind::Keys | GroupKind::Constraints => Some(DdlTarget::Constraint { table_oid, name: name.clone() }),
                        GroupKind::Triggers => Some(DdlTarget::Trigger { table_oid, name: name.clone() }),
                        GroupKind::Policies => Some(DdlTarget::Policy { table_oid, name: name.clone() }),
                        _ => None,
                    };
                    if let Some(t) = target {
                        row = row.child(self.gbtn("act-leaf-ddl", None, "Show DDL", GBtn::Outline, false).on_click(cx.listener(move |this, _, window, cx| {
                            this.open_ddl_tab(name.clone(), db.clone(), t.clone(), window, cx)
                        })));
                    }
                }
            }
            _ => {}
        }
        let _ = p;
        row
    }

    fn connected_selected(&self) -> Option<String> {
        match &self.screen {
            Screen::Connected(c) => c.tree.selected.clone(),
            _ => None,
        }
    }

    fn render_detail(&self, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let Screen::Connected(c) = &self.screen else { return div() };
        let Some(node) = c.tree.selected_node() else {
            return div().p_6().text_color(p.t3).child("Select an item in the tree. Use the arrow keys to move, Enter to open, F5 to refresh.");
        };
        let ico = |k: NodeKind| -> (&'static str, Rgba) {
            match k {
                NodeKind::Server | NodeKind::Database => ("db", if matches!(k, NodeKind::Server) { p.teal } else { p.c_db }),
                NodeKind::Schema => ("schema", p.c_schema),
                NodeKind::Object(o) => match o {
                    ObjectKind::Table | ObjectKind::PartitionedTable | ObjectKind::ForeignTable => ("table", p.c_table),
                    ObjectKind::View | ObjectKind::MaterializedView => ("view", p.c_view),
                    ObjectKind::Sequence => ("seq", p.c_seq),
                    ObjectKind::Function | ObjectKind::Procedure => ("fn", p.c_fn),
                    _ => ("type", p.c_type),
                },
                NodeKind::Group(g) => match g {
                    GroupKind::Roles => ("key", p.c_type),
                    GroupKind::Extensions => ("wand", p.c_view),
                    GroupKind::Databases => ("db", p.c_db),
                    GroupKind::Tables => ("table", p.c_table),
                    GroupKind::Views | GroupKind::MaterializedViews => ("view", p.c_view),
                    GroupKind::Sequences => ("seq", p.c_seq),
                    GroupKind::Functions | GroupKind::Procedures => ("fn", p.c_fn),
                    _ => ("type", p.c_type),
                },
                NodeKind::Leaf => ("key", p.t3),
            }
        };
        let kind = match node.kind {
            NodeKind::Server => "server".to_string(),
            NodeKind::Group(g) => g.label().to_lowercase(),
            NodeKind::Database => "database".into(),
            NodeKind::Schema => "schema".into(),
            NodeKind::Object(k) => k.label().into(),
            NodeKind::Leaf => "item".into(),
        };
        let connected = matches!(node.kind, NodeKind::Server) || (matches!(node.kind, NodeKind::Database) && node.detail.as_deref() == Some("connected"));
        let sub = match node.kind {
            NodeKind::Server => format!("PostgreSQL {} · {} · signed in as {}", c.version, mode_label(&c.profile), c.profile.user),
            NodeKind::Database => format!("On {}", c.profile.name),
            NodeKind::Schema => format!("In database {}", node.db.clone().unwrap_or_default()),
            NodeKind::Group(_) => match &node.schema {
                Some(s) => format!("In schema {s}"),
                None => format!("On {}", c.profile.name),
            },
            _ => match &node.schema {
                Some(s) => format!("{kind} in schema {s}"),
                None => kind.clone(),
            },
        };
        let (icon_name, tone) = ico(node.kind);

        // Header: avatar, title with kind pill, subtitle, actions.
        let mut actions = div().flex().flex_wrap().gap_2().items_center();
        actions = actions.child(self.node_actions(cx));
        match node.kind {
            NodeKind::Server | NodeKind::Database => {
                actions = actions.child(self.gbtn("ov-console", Some("term"), "New console", GBtn::Outline, false).on_click(cx.listener(|this, _, window, cx| {
                    this.open_console_tab(None, window, cx)
                })));
            }
            NodeKind::Schema => {
                let sql = format!("set search_path to \"{}\";\n\n", node.label.replace('"', "\"\""));
                actions = actions.child(self.gbtn("ov-console", Some("term"), "New console here", GBtn::Outline, false).on_click(cx.listener(move |this, _, window, cx| {
                    this.open_console_tab(Some(sql.clone()), window, cx)
                })));
            }
            _ => {}
        }
        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .size(px(36.))
                    .flex_none()
                    .rounded(px(9.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(tone.opacity(0.16))
                    .child(crate::assets::icon(icon_name, 18.).text_color(tone)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(240.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child(node.label.clone()))
                            .child(div().px(px(7.)).py(px(1.)).rounded(px(5.)).bg(p.raised).text_size(px(11.)).text_color(p.t2).child(kind.clone()))
                            .when(connected, |d| d.child(div().text_size(px(12.)).text_color(p.teal).child("connected"))),
                    )
                    .child(div().text_color(p.t2).child(sub)),
            )
            .child(actions);

        let mut page = div().p(px(20.)).flex().flex_col().gap(px(18.)).bg(p.panel).min_h_full().child(header);
        if !matches!(node.kind, NodeKind::Server | NodeKind::Database | NodeKind::Schema | NodeKind::Group(_))
            && let Some(t) = &node.detail
        {
            page = page.child(div().font_family(crate::theme::MONO).text_size(px(12.)).text_color(p.t2).child(t.clone()));
        }
        if let Load::Failed(m) = &node.load {
            page = page.child(div().p_2().rounded_md().bg(p.amber_bg).text_color(p.red).child(m.clone()));
        }

        // Which child lists the page shows: a group's own items, or the node's groups.
        let mut lists: Vec<(String, GroupKind, Vec<&crate::tree::Node>)> = vec![];
        match node.kind {
            NodeKind::Group(g) => lists.push((node.label.clone(), g, node.children.iter().collect())),
            NodeKind::Database => lists.push(("Schemas".into(), GroupKind::Databases, node.children.iter().filter(|n| matches!(n.kind, NodeKind::Schema)).collect())),
            _ => {
                for g in &node.children {
                    if let NodeKind::Group(gk) = g.kind
                        && gk != GroupKind::Partitions
                    {
                        lists.push((g.label.clone(), gk, g.children.iter().collect()));
                    }
                }
            }
        }

        // Tiles with a coloured top edge.
        let count_of = |gk: GroupKind| lists.iter().find(|l| l.1 == gk).map(|l| l.2.len());
        let loaded = !matches!(node.load, Load::Idle | Load::Loading);
        let cnt = |o: Option<usize>| match o {
            Some(n) if loaded || n > 0 => n.to_string(),
            None if loaded => "0".to_string(),
            _ => "–".to_string(),
        };
        let tiles: Vec<(&str, String, String, Rgba)> = match node.kind {
            NodeKind::Server => {
                let total: i64 = node.children.iter().find(|g| g.kind == NodeKind::Group(GroupKind::Databases)).map(|g| g.children.iter().filter_map(|d| d.size).sum()).unwrap_or(0);
                vec![
                    ("Databases", cnt(count_of(GroupKind::Databases)), if total > 0 { format!("{} in total", fmt_bytes(total)) } else { "On this server".into() }, p.c_db),
                    ("Roles", cnt(count_of(GroupKind::Roles)), "Login and group roles".into(), p.c_type),
                    ("Extensions", cnt(count_of(GroupKind::Extensions)), "Installed".into(), p.c_view),
                ]
            }
            NodeKind::Database => vec![
                ("Size", node.size.map(fmt_bytes).unwrap_or_else(|| "–".into()), "Including system catalogs".into(), p.c_db),
                ("Schemas", cnt(Some(lists[0].2.len())), "In this database".to_string(), p.c_schema),
            ],
            NodeKind::Schema => vec![
                ("Tables", cnt(count_of(GroupKind::Tables)), "Including partitioned".into(), p.c_table),
                ("Views", cnt(count_of(GroupKind::Views)), "Plain views".into(), p.c_view),
                ("Routines", cnt(Some(count_of(GroupKind::Functions).unwrap_or(0) + count_of(GroupKind::Procedures).unwrap_or(0))), "Functions and procedures".into(), p.c_fn),
                ("Sequences", cnt(count_of(GroupKind::Sequences)), "Counters".into(), p.c_seq),
            ],
            _ => vec![],
        };
        if !tiles.is_empty() {
            let mut row = div().flex().flex_wrap().gap(px(12.));
            for (label, value, sub, colour) in tiles {
                row = row.child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w(px(150.))
                        .overflow_hidden()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(p.line)
                        .bg(p.bg)
                        .px(px(14.))
                        .pt(px(14.))
                        .pb(px(12.))
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(div().absolute().top_0().left_0().right_0().h(px(3.)).bg(colour))
                        .child(div().text_size(px(12.)).text_color(p.t2).child(label))
                        .child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).child(value))
                        .child(div().text_size(px(12.)).text_color(p.t3).child(sub)),
                );
            }
            page = page.child(row);
        }

        // A schema with several kinds of objects gets filter chips.
        let schema_key = node.key.clone();
        let mut shown_filter: Option<GroupKind> = None;
        if matches!(node.kind, NodeKind::Schema) && lists.iter().filter(|l| !l.2.is_empty()).count() > 1 {
            if let Some((k, g)) = &self.ov_filter
                && *k == schema_key
                && lists.iter().any(|l| l.1 == *g && !l.2.is_empty())
            {
                shown_filter = Some(*g);
            }
            let mut seg = self.seg_box().self_start();
            let total: usize = lists.iter().map(|l| l.2.len()).sum();
            let key_all = schema_key.clone();
            seg = seg.child(self.seg_item("ovf-all", &format!("All {total}"), shown_filter.is_none()).on_click(cx.listener(move |this, _, _, cx| {
                let _ = &key_all;
                this.ov_filter = None;
                cx.notify();
            })));
            for (i, (label, gk, items)) in lists.iter().enumerate() {
                if items.is_empty() {
                    continue;
                }
                let (k, g) = (schema_key.clone(), *gk);
                seg = seg.child(self.seg_item(("ovf", i), &format!("{label} {}", items.len()), shown_filter == Some(*gk)).on_click(cx.listener(move |this, _, _, cx| {
                    this.ov_filter = Some((k.clone(), g));
                    cx.notify();
                })));
            }
            page = page.child(seg);
        }

        let mut any = false;
        for (si, (label, gk, items)) in lists.iter().enumerate() {
            if items.is_empty() || shown_filter.is_some_and(|f| f != *gk) {
                continue;
            }
            any = true;
            // Columns after the name depend on what the rows are.
            let first = items[0].kind;
            let heads: &[(&str, bool)] = match first {
                NodeKind::Database => &[("Owner", false), ("Size", false)],
                NodeKind::Schema => &[("Owner", false), ("Size", false)],
                NodeKind::Object(_) => &[("Kind", false), ("Rows", true), ("Size", false), ("Details", false)],
                _ => &[("Details", false)],
            };
            let subtree_size = |n: &crate::tree::Node| -> Option<i64> {
                fn sum(n: &crate::tree::Node, acc: &mut i64, any: &mut bool) {
                    if let Some(s) = n.size {
                        *acc += s;
                        *any = true;
                    }
                    n.children.iter().for_each(|c| sum(c, acc, any));
                }
                let (mut acc, mut seen) = (0, false);
                sum(n, &mut acc, &mut seen);
                seen.then_some(acc)
            };
            let sizes: Vec<Option<i64>> = items
                .iter()
                .map(|i| match i.kind {
                    NodeKind::Schema => subtree_size(i),
                    _ => i.size,
                })
                .collect();
            let max = sizes.iter().flatten().copied().max().unwrap_or(0).max(1);
            let mut head = div()
                .h(px(30.))
                .px(px(14.))
                .flex()
                .items_center()
                .bg(p.panel)
                .border_b_1()
                .border_color(p.line)
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.t2)
                .child(div().w(px(260.)).flex_none().child("Name"));
            for (h, right) in heads {
                head = head.child(div().flex_1().min_w_0().when(*right, |d| d.flex().justify_end().pr(px(24.))).child(*h));
            }
            let mut card = div().rounded(px(8.)).border_1().border_color(p.line).bg(p.bg).overflow_hidden().flex().flex_col().child(head);
            let n = items.len();
            for (ri, item) in items.iter().enumerate() {
                let (iname, itone) = ico(item.kind);
                let clickable = !matches!(item.kind, NodeKind::Leaf);
                let key = item.key.clone();
                let leaf_group = matches!(item.kind, NodeKind::Leaf) && matches!(gk, GroupKind::Roles | GroupKind::Extensions);
                let (iname, itone) = if leaf_group { ico(NodeKind::Group(*gk)) } else { (iname, itone) };
                let text = |t: String, mono: bool| div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().when(mono, |d| d.font_family(crate::theme::MONO)).text_size(px(12.)).text_color(p.t2).child(t);
                let bar = |size: Option<i64>| {
                    let cell = div().flex_1().min_w_0().flex().items_center().gap(px(10.));
                    match size {
                        Some(s) => cell
                            .child(
                                div().flex_1().h(px(5.)).rounded_full().bg(p.raised).child(div().h_full().rounded_full().bg(p.c_db).w(relative((s as f32 / max as f32).clamp(0.03, 1.0)))),
                            )
                            .child(div().w(px(64.)).flex_none().text_size(px(12.)).text_color(p.t2).flex().justify_end().child(fmt_bytes(s))),
                        None => cell,
                    }
                };
                let detail = item.detail.clone().unwrap_or_default();
                let mut r = div()
                    .id(SharedString::from(format!("ov-{si}-{ri}")))
                    .h(px(34.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .when(ri + 1 < n, |d| d.border_b_1().border_color(p.line2))
                    .when(clickable, |d| d.cursor_pointer().hover(|d| d.bg(p.panel)))
                    .child(
                        div()
                            .w(px(260.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .font_weight(FontWeight::MEDIUM)
                            .when(!matches!(item.kind, NodeKind::Leaf) || leaf_group, |d| d.child(crate::assets::icon(iname, 14.).text_color(itone)))
                            .child(div().overflow_hidden().whitespace_nowrap().child(item.label.clone()))
                            .when(matches!(item.kind, NodeKind::Database) && item.detail.as_deref() == Some("connected"), |d| {
                                d.child(div().text_size(px(11.)).font_weight(FontWeight::NORMAL).text_color(p.teal).child("connected"))
                            }),
                    );
                r = match item.kind {
                    NodeKind::Database | NodeKind::Schema => r.child(text(item.owner.clone().unwrap_or_default(), false)).child(bar(sizes[ri])),
                    NodeKind::Object(k) => {
                        let rows = if matches!(k, ObjectKind::Table | ObjectKind::PartitionedTable | ObjectKind::MaterializedView) {
                            item.rows.map(|n| format!("~{n}")).unwrap_or_default()
                        } else {
                            String::new()
                        };
                        let kind_text = if k == ObjectKind::Sequence { "sequence".to_string() } else { k.label().to_string() };
                        r.child(text(kind_text, false))
                            .child(div().flex_1().min_w_0().flex().justify_end().pr(px(24.)).text_size(px(12.)).text_color(p.t2).child(rows))
                            .child(bar(sizes[ri]))
                            .child(text(if detail == k.label() || detail == "partitioned" { String::new() } else { detail.clone() }, true))
                    }
                    _ => r.child(text(detail, true)),
                };
                if clickable {
                    r = r.on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(c) = this.connected_mut() {
                            c.tree.reveal(&key);
                        }
                        window.focus(&this.focus, cx);
                        cx.notify();
                    }));
                }
                card = card.child(r);
            }
            page = page.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(p.t2).child(format!("{label} · {n}")))
                    .child(card),
            );
        }

        // An empty schema offers a way forward.
        if matches!(node.kind, NodeKind::Schema) && loaded && !any {
            let schema = node.label.clone();
            let sql = format!("create table \"{schema}\".example (\n    id bigint generated always as identity primary key,\n    name text not null\n);");
            page = page.child(
                div()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.bg)
                    .py(px(40.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.))
                    .child(crate::assets::icon("schema", 28.).text_color(p.c_schema))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("{schema} has no objects yet")))
                    .child(div().text_color(p.t2).child("Create a table, or run your migration in a console."))
                    .child(self.gbtn("ov-create", None, "Create a table", GBtn::Outline, false).on_click(cx.listener(move |this, _, window, cx| {
                        this.open_console_tab(Some(sql.clone()), window, cx)
                    }))),
            );
        }
        page
    }
}

/// Keep `Arc` imported for the engine event payloads handled above.
#[allow(dead_code)]
type _Unused = Arc<()>;

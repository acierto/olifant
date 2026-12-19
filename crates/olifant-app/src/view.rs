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
        let quick = input(window, cx, "Find an object (fuzzy)", "");
        let password_input = cx.new(|cx| InputState::new(window, cx).placeholder("Password").masked(true));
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
            pal: theme::light(),
            screen: Screen::Home,
            banner: None,
            focus: cx.focus_handle(),
            tree_scroll: UniformListScrollHandle::new(),
            quick,
            quick_open: false,
            quick_hits: vec![],
            password_input,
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

    fn tree_click(&mut self, key: &str, cx: &mut Context<Self>) {
        let reqs = match self.connected_mut() {
            Some(c) => {
                c.tree.select(key);
                c.tree.toggle(key)
            }
            None => return,
        };
        self.dispatch(reqs);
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
        let m = ev.keystroke.modifiers;
        let key = ev.keystroke.key.as_str();
        // Main modifier: Cmd on macOS, Ctrl elsewhere.
        if m.secondary(cx) && key == "p" {
            self.quick_open = true;
            let q = self.quick.clone();
            q.update(cx, |s, cx| s.focus(window, cx));
            cx.notify();
            return;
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
            .text_sm()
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
        let profiles: Vec<Profile> = self.store.list().to_vec();
        let mut list = div().flex().flex_col().gap_1().p_2();
        for prof in profiles {
            let id = prof.id.clone();
            let id_edit = prof.id.clone();
            let id_dup = prof.id.clone();
            let id_del = prof.id.clone();
            let for_connect = prof.clone();
            list = list.child(
                div()
                    .id(SharedString::from(format!("profile-{id}")))
                    .p_2()
                    .rounded_md()
                    .border_1()
                    .border_color(p.line2)
                    .bg(p.bg)
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(prof.name.clone()))
                            .when(prof.production, |d| d.child(self.badge("PRODUCTION")))
                            .when(prof.read_only, |d| d.child(div().text_xs().text_color(p.t3).child("read-only"))),
                    )
                    .child(div().text_xs().text_color(p.t3).child(format!("{} · {}", prof.user, mode_label(&prof))))
                    .child(
                        div()
                            .flex()
                            .gap_1()
                            .child(Button::new(SharedString::from(format!("c-{id}"))).primary().label("Connect").on_click(
                                cx.listener(move |this, _, _, cx| this.connect_profile(for_connect.clone(), None, cx)),
                            ))
                            .child(Button::new(SharedString::from(format!("e-{id}"))).label("Edit").on_click(cx.listener(
                                move |this, _, window, cx| {
                                    if let Some(p) = this.store.get(&id_edit).cloned() {
                                        this.new_form(FormData::from_profile(&p), window, cx);
                                    }
                                },
                            )))
                            .child(Button::new(SharedString::from(format!("d-{id}"))).label("Duplicate").on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Err(e) = this.store.duplicate(&id_dup) {
                                        this.banner = Some(e.to_string());
                                    }
                                    cx.notify();
                                },
                            )))
                            .child(Button::new(SharedString::from(format!("x-{id}"))).danger().label("Delete").on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Err(e) = this.store.delete(&id_del) {
                                        this.banner = Some(e.to_string());
                                    }
                                    cx.notify();
                                },
                            ))),
                    ),
            );
        }
        let empty = self.store.list().is_empty();
        let sidebar = div()
            .w(px(380.))
            .h_full()
            .flex()
            .flex_col()
            .bg(p.panel)
            .border_r_1()
            .border_color(p.line)
            .child(
                div()
                    .p_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_lg().font_weight(FontWeight::BOLD).child("Olifant"))
                    .child(
                        div()
                            .flex()
                            .gap_1()
                            .child(Button::new("theme").label(if p.dark { "Light" } else { "Dark" }).on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.toggle_theme(window, cx);
                                    cx.notify();
                                },
                            )))
                            .child(Button::new("new").primary().label("New connection").on_click(cx.listener(
                                |this, _, window, cx| this.new_form(FormData::default(), window, cx),
                            ))),
                    ),
            )
            .child(
                div().id("profiles").flex_1().overflow_y_scroll().child(list).when(empty, |d| {
                    d.child(div().p_3().text_color(p.t3).child("No connections yet. Create one to get started."))
                }),
            );

        let main = match &self.screen {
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
                    .child(Button::new("cancel").label("Cancel").on_click(cx.listener(move |this, _, _, cx| {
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
                            .child(Button::new("pw-go").primary().label("Connect").on_click(cx.listener(move |this, _, _, cx| {
                                let pw = this.password_input.read(cx).value().to_string();
                                if !pw.is_empty() {
                                    this.connect_profile(prof.clone(), Some(pw), cx);
                                }
                            })))
                            .child(Button::new("pw-cancel").label("Cancel").on_click(cx.listener(|this, _, _, cx| {
                                this.screen = Screen::Home;
                                cx.notify();
                            }))),
                    )
                    .into_any_element()
            }
            _ => div()
                .p_6()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().text_lg().child("Connect to a database"))
                .child(div().text_color(p.t3).child("Pick a saved connection, or create a new one."))
                .into_any_element(),
        };
        let banner = self.banner.clone();
        let _ = window;
        div()
            .size_full()
            .flex()
            .child(sidebar)
            .child(
                div().flex_1().h_full().flex().flex_col().when_some(banner, |d, b| {
                    d.child(
                        div()
                            .m_3()
                            .p_2()
                            .rounded_md()
                            .bg(p.amber_bg)
                            .text_color(p.red)
                            .child(b),
                    )
                })
                .child(div().id("main").flex_1().overflow_y_scroll().child(main)),
            )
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
            .child(
                div()
                    .size(px(26.))
                    .rounded(px(7.))
                    .bg(rgb(0x14171F))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(crate::assets::icon("db", 15.).text_color(rgb(0xFFFFFF))),
            )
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
                            .child(
                                div()
                                    .text_color(kind_color)
                                    .when(matches!(r.kind, NodeKind::Server), |d| d.font_weight(FontWeight::SEMIBOLD))
                                    .child(r.label.clone()),
                            )
                            .child(div().flex_1())
                            .when_some(detail, |d, t| {
                                d.child(
                                    div()
                                        .text_color(p.t3)
                                        .text_size(px(11.))
                                        .overflow_hidden()
                                        .when(mono_detail, |d| d.font_family("Menlo"))
                                        .child(t),
                                )
                            })
                            .when_some(status, |d, (t, c)| d.child(div().text_color(c).text_xs().child(t)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.tree_click(&key, cx);
                                window.focus(&this.focus, cx);
                            }))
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
        let mut d = div().p_6().flex().flex_col().gap_3();
        d = d.child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(node.label.clone()));
        let kind = match node.kind {
            NodeKind::Server => "server".to_string(),
            NodeKind::Group(g) => g.label().to_lowercase(),
            NodeKind::Database => "database".into(),
            NodeKind::Schema => "schema".into(),
            NodeKind::Object(k) => k.label().into(),
            NodeKind::Leaf => "item".into(),
        };
        d = d.child(div().text_color(p.t3).child(match &node.schema {
            Some(s) => format!("{kind} in schema {s}"),
            None => kind,
        }));
        d = d.child(self.node_actions(cx));
        if let Some(t) = &node.detail {
            d = d.child(div().font_family("monospace").text_xs().text_color(p.t2).child(t.clone()));
        }
        if let Load::Failed(m) = &node.load {
            d = d.child(div().p_2().rounded_md().bg(p.amber_bg).text_color(p.red).child(m.clone()));
        }
        if matches!(node.kind, NodeKind::Group(_)) {
            for l in &node.children {
                d = d.child(
                    div()
                        .flex()
                        .gap_3()
                        .child(div().w(px(220.)).flex_none().child(l.label.clone()))
                        .child(div().font_family("monospace").text_xs().text_color(p.t2).child(l.detail.clone().unwrap_or_default())),
                );
            }
        }
        for g in &node.children {
            if let NodeKind::Group(gk) = g.kind {
                if gk == GroupKind::Partitions {
                    continue;
                }
                d = d.child(div().mt_2().font_weight(FontWeight::SEMIBOLD).child(format!("{} ({})", g.label, g.children.len())));
                for l in &g.children {
                    d = d.child(
                        div()
                            .flex()
                            .gap_3()
                            .child(div().w(px(200.)).flex_none().child(l.label.clone()))
                            .child(div().font_family("monospace").text_xs().text_color(p.t2).child(l.detail.clone().unwrap_or_default())),
                    );
                }
            }
        }
        d
    }
}

/// Keep `Arc` imported for the engine event payloads handled above.
#[allow(dead_code)]
type _Unused = Arc<()>;

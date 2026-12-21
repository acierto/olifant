//! The Connections dialog (spec: "Connections dialog"): creates, edits, tests and switches
//! connections. Opens from the connection switcher, from Edit or New connection on the start
//! page, and from the Connections command.

use super::ui::{self, Variant};
use super::*;
use crate::form::{FormData, Mode};
use gpui_kit::component::input::{Input, InputState};
use std::time::Instant;
use olifant_connect::gcloud::InstanceInfo;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SelectKind {
    Ssl,
    Instance,
    Login,
    Project,
    Network,
}

pub(crate) enum TestState {
    None,
    Running(Instant),
    Ok(u128, String, String),
    Failed(String),
}

pub(crate) struct DialogInputs {
    name: Entity<InputState>,
    host: Entity<InputState>,
    port: Entity<InputState>,
    database: Entity<InputState>,
    user: Entity<InputState>,
    password: Entity<InputState>,
    ca: Entity<InputState>,
    cert: Entity<InputState>,
    key: Entity<InputState>,
    project: Entity<InputState>,
    instance: Entity<InputState>,
    region: Entity<InputState>,
    keyfile: Entity<InputState>,
    url: Entity<InputState>,
}

pub(crate) struct ConnDialog {
    /// The profile being edited; `None` for a new one.
    pub selected: Option<String>,
    pub data: FormData,
    pub inputs: DialogInputs,
    pub certs_open: bool,
    /// Cloud SQL: sign in with a service-account key file instead of gcloud.
    pub use_key: bool,
    /// Cloud SQL: type the project, instance and region instead of picking from gcloud's lists.
    pub manual: bool,
    pub select_open: Option<SelectKind>,
    pub instances: Option<Result<Vec<InstanceInfo>, String>>,
    pub instances_for: String,
    pub projects: Option<Result<Vec<String>, String>>,
    /// What the form held when it was loaded, to tell whether anything changed. `None` for a new one.
    pub baseline: Option<FormData>,
    pub url_hint: Option<bool>,
    pub account: Option<String>,
    pub test: TestState,
    pub test_request: Option<RequestId>,
    pub errors: Vec<String>,
    pub note: Option<String>,
}

fn mk(window: &mut Window, cx: &mut Context<AppView>, placeholder: &str, value: &str) -> Entity<InputState> {
    let (p, v) = (placeholder.to_string(), value.to_string());
    cx.new(|cx| InputState::new(window, cx).placeholder(p).default_value(v))
}

impl AppView {
    fn make_inputs(&mut self, data: &FormData, window: &mut Window, cx: &mut Context<Self>) -> DialogInputs {
        let inputs = DialogInputs {
            name: mk(window, cx, "For example: staging", &data.name),
            host: mk(window, cx, "Host", &data.host),
            port: mk(window, cx, "Port", &data.port),
            database: mk(window, cx, "Database", &data.database),
            user: mk(window, cx, "User", &data.user),
            password: cx.new(|cx| InputState::new(window, cx).placeholder("Password").masked(true)),
            ca: mk(window, cx, "Choose a PEM file", &data.ca_cert_path),
            cert: mk(window, cx, "Choose a PEM file", &data.client_cert_path),
            key: mk(window, cx, "Choose a PEM file", &data.client_key_path),
            project: mk(window, cx, "Google Cloud project", &data.project),
            instance: mk(window, cx, "Instance name", &data.instance),
            region: mk(window, cx, "Region, e.g. europe-west4", &data.region),
            keyfile: mk(window, cx, "/path/to/key.json", &data.key_file),
            url: mk(window, cx, "postgres://user@host:5432/database", ""),
        };
        // A pasted URL fills in the fields below it; its password goes to the password field.
        cx.subscribe_in(&inputs.url, window, |this, _, ev: &gpui_kit::component::input::InputEvent, window, cx| {
            if matches!(ev, gpui_kit::component::input::InputEvent::Change) {
                this.conn_url_changed(window, cx);
            }
        })
        .detach();
        // Typing a project asks gcloud for its instances once the field is left alone for a moment.
        cx.subscribe_in(&inputs.project, window, |this, _, ev: &gpui_kit::component::input::InputEvent, _w, cx| {
            if matches!(ev, gpui_kit::component::input::InputEvent::Blur | gpui_kit::component::input::InputEvent::PressEnter { .. }) {
                this.conn_list_instances(cx);
            }
        })
        .detach();
        inputs
    }

    /// `id`: edit that connection; `None`: the open connection, else the first saved one, else a new one.
    pub(crate) fn open_connections_dialog(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let open_id = match &self.screen {
            Screen::Connected(c) => Some(c.profile.id.clone()),
            _ => None,
        };
        let pick = id.or(open_id).or_else(|| self.store.list().first().map(|p| p.id.clone()));
        match pick.and_then(|i| self.store.get(&i).cloned()) {
            Some(p) => self.conn_select(Some(p), Mode::Direct, window, cx),
            None => self.conn_select(None, Mode::Direct, window, cx),
        }
    }

    pub(crate) fn open_new_connection(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        self.conn_select(None, mode, window, cx);
    }

    /// Load a profile (or a blank form) into the dialog.
    fn conn_select(&mut self, profile: Option<Profile>, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        let data = match &profile {
            Some(p) => FormData::from_profile(p),
            None => FormData { mode, ..Default::default() },
        };
        let inputs = self.make_inputs(&data, window, cx);
        let account = self.overlay_account();
        let use_key = !data.key_file.trim().is_empty();
        let baseline = profile.is_some().then(|| data.clone());
        let selected = profile.map(|p| p.id);
        self.overlay = Some(Overlay::Connections(Box::new(ConnDialog {
            selected,
            data,
            inputs,
            certs_open: false,
            use_key,
            manual: false,
            select_open: None,
            instances: None,
            instances_for: String::new(),
            projects: None,
            baseline,
            url_hint: None,
            account,
            test: TestState::None,
            test_request: None,
            errors: vec![],
            note: None,
        })));
        if mode == Mode::CloudSql || self.conn_dialog().is_some_and(|d| d.data.mode == Mode::CloudSql) {
            self.conn_list_instances(cx);
            self.conn_fetch_account(cx);
            self.conn_fetch_projects(cx);
        }
        cx.notify();
    }

    fn overlay_account(&self) -> Option<String> {
        match &self.overlay {
            Some(Overlay::Connections(d)) => d.account.clone(),
            _ => None,
        }
    }

    pub(crate) fn conn_dialog(&self) -> Option<&ConnDialog> {
        match &self.overlay {
            Some(Overlay::Connections(d)) => Some(d),
            _ => None,
        }
    }

    fn conn_mut(&mut self) -> Option<&mut ConnDialog> {
        match &mut self.overlay {
            Some(Overlay::Connections(d)) => Some(d),
            _ => None,
        }
    }

    fn conn_fetch_account(&mut self, cx: &mut Context<Self>) {
        if self.conn_dialog().is_some_and(|d| d.account.is_some()) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let account = cx.background_executor().spawn(async { olifant_connect::gcloud::account() }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(d) = this.conn_mut() {
                    d.account = account.clone();
                    if d.data.mode == Mode::CloudSql
                        && d.data.login == CloudSqlLogin::Iam
                        && let Some(a) = account
                    {
                        d.data.user = a;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn conn_fetch_projects(&mut self, cx: &mut Context<Self>) {
        if self.conn_dialog().is_none_or(|d| d.projects.is_some()) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async { olifant_connect::gcloud::list_projects() }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(d) = this.conn_mut() {
                    d.projects = Some(res);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The URL box changed: fill the fields from it when it parses.
    fn conn_url_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.conn_dialog() else { return };
        let text = d.inputs.url.read(cx).value().to_string();
        if text.trim().is_empty() {
            if let Some(d) = self.conn_mut() {
                d.url_hint = None;
            }
            cx.notify();
            return;
        }
        let parts = crate::form::parse_pg_url(&text);
        let Some(d) = self.conn_mut() else { return };
        d.url_hint = Some(parts.is_some());
        if let Some(u) = parts {
            let set = |e: &Entity<InputState>, v: &str, window: &mut Window, cx: &mut Context<Self>| {
                let v = v.to_string();
                e.update(cx, |s, cx| s.set_value(v, window, cx));
            };
            let inputs = (d.inputs.host.clone(), d.inputs.port.clone(), d.inputs.database.clone(), d.inputs.user.clone(), d.inputs.password.clone(), d.inputs.url.clone());
            if let Some(m) = u.ssl_mode {
                d.data.ssl_mode = m;
            }
            set(&inputs.0, &u.host, window, cx);
            if let Some(v) = &u.port {
                set(&inputs.1, v, window, cx);
            }
            if let Some(v) = &u.database {
                set(&inputs.2, v, window, cx);
            }
            if let Some(v) = &u.user {
                set(&inputs.3, v, window, cx);
            }
            if let Some(v) = &u.password {
                set(&inputs.4, v, window, cx);
                // Keep the URL without its password; the edit comes back as a Change with nothing to strip.
                set(&inputs.5, &crate::form::without_password(&text), window, cx);
            }
        }
        cx.notify();
    }

    fn conn_list_instances(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.conn_dialog() else { return };
        let project = d.inputs.project.read(cx).value().trim().to_string();
        if project.is_empty() || d.instances_for == project {
            return;
        }
        if let Some(d) = self.conn_mut() {
            d.instances_for = project.clone();
            d.instances = None;
        }
        cx.spawn(async move |this, cx| {
            let p = project.clone();
            let res = cx.background_executor().spawn(async move { olifant_connect::gcloud::list_instances(&p) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(d) = this.conn_mut()
                    && d.instances_for == project
                {
                    d.instances = Some(res);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Read the text inputs back into the form data.
    fn conn_read(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let d = self.conn_mut()?;
        let v = |e: &Entity<InputState>| e.read(cx).value().to_string();
        d.data.name = v(&d.inputs.name);
        d.data.host = v(&d.inputs.host);
        d.data.port = v(&d.inputs.port);
        d.data.database = v(&d.inputs.database);
        d.data.user = v(&d.inputs.user);
        if d.data.mode == Mode::CloudSql && d.data.login == CloudSqlLogin::Iam && !d.use_key && d.data.user.trim().is_empty() && let Some(a) = d.account.clone() {
            d.data.user = a;
        }
        d.data.key_file = if d.data.mode == Mode::CloudSql && d.use_key { v(&d.inputs.keyfile) } else { String::new() };
        d.data.ca_cert_path = v(&d.inputs.ca);
        d.data.client_cert_path = v(&d.inputs.cert);
        d.data.client_key_path = v(&d.inputs.key);
        d.data.project = v(&d.inputs.project);
        if d.manual || d.instances.as_ref().is_none_or(|r| r.is_err()) || d.instances_for.is_empty() {
            d.data.instance = v(&d.inputs.instance);
            d.data.region = v(&d.inputs.region);
        }
        let pw = v(&d.inputs.password);
        (!pw.is_empty()).then_some(pw)
    }

    fn conn_profile(&mut self, cx: &mut Context<Self>) -> Option<(Profile, Option<String>)> {
        let pw = self.conn_read(cx);
        let d = self.conn_mut()?;
        match d.data.to_profile() {
            Ok(p) => {
                d.errors.clear();
                Some((p, pw))
            }
            Err(e) => {
                d.errors = e;
                None
            }
        }
    }

    pub(crate) fn conn_save(&mut self, connect_after: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((profile, pw)) = self.conn_profile(cx) else {
            cx.notify();
            return;
        };
        let exists = self.store.get(&profile.id).is_some();
        let res = if exists { self.store.update(profile.clone(), pw.as_deref()) } else { self.store.create(profile.clone(), pw.as_deref()) };
        match res {
            Err(e) => {
                if let Some(d) = self.conn_mut() {
                    d.errors = vec![e.to_string()];
                }
            }
            Ok(()) => {
                let saved = self.store.get(&profile.id).cloned().unwrap_or(profile);
                if let Some(d) = self.conn_mut() {
                    d.selected = Some(saved.id.clone());
                    d.data.id = Some(saved.id.clone());
                    d.note = Some("Saved".into());
                }
                if connect_after {
                    self.overlay = None;
                    window.focus(&self.focus, cx);
                    // Switching connection from inside a window leaves the old one first.
                    if let Screen::Connected(c) = &self.screen {
                        let s = c.session;
                        self.handle.disconnect(s);
                    }
                    self.connect_profile(saved, pw, cx);
                } else if let Screen::Connected(c) = &mut self.screen
                    && c.profile.id == saved.id
                {
                    c.profile = saved.clone();
                    c.tree.set_server_label(&saved.name);
                }
            }
        }
        cx.notify();
    }

    fn conn_test(&mut self, cx: &mut Context<Self>) {
        let Some((profile, pw)) = self.conn_profile(cx) else {
            cx.notify();
            return;
        };
        // Use a stored password when none was typed.
        let password = pw.or_else(|| {
            if profile.remember_password {
                resolve_password(&KeychainReader(&self.store), &profile.id, true, None).ok().flatten()
            } else {
                None
            }
        });
        if profile.needs_password() && password.is_none() {
            if let Some(d) = self.conn_mut() {
                d.test = TestState::Failed("Enter the password to test".into());
            }
            cx.notify();
            return;
        }
        let request = self.handle.connect(profile, password);
        if let Some(d) = self.conn_mut() {
            d.test_request = Some(request);
            d.test = TestState::Running(Instant::now());
        }
        cx.notify();
    }

    /// A test connection finished. Returns true when the event belonged to the dialog.
    pub(crate) fn conn_test_event(&mut self, request: RequestId, session: Option<SessionId>, error: Option<String>, version: Option<String>, cx: &mut Context<Self>) -> bool {
        let Some(d) = self.conn_mut() else { return false };
        if d.test_request != Some(request) {
            return false;
        }
        d.test_request = None;
        let started = match d.test {
            TestState::Running(t) => t,
            _ => Instant::now(),
        };
        d.test = match error {
            Some(e) => TestState::Failed(e),
            None => {
                let tls = match d.data.ssl_mode {
                    olifant_connect::SslMode::Disable if d.data.mode == Mode::Direct => ", not encrypted.".to_string(),
                    olifant_connect::SslMode::Prefer if d.data.mode == Mode::Direct => ", encrypted if the server offers it.".to_string(),
                    _ => ", encrypted with TLS.".to_string(),
                };
                let ver = version.map(|v| format!("PostgreSQL {}", v.split(['(', ' ']).find(|t| t.chars().next().is_some_and(|c| c.is_ascii_digit())).unwrap_or(""))).unwrap_or_default();
                TestState::Ok(started.elapsed().as_millis(), ver, tls)
            }
        };
        if let Some(s) = session {
            self.handle.disconnect(s);
        }
        cx.notify();
        true
    }

    fn conn_pick(&mut self, kind: SelectKind, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.conn_mut() else { return };
        d.select_open = None;
        match kind {
            SelectKind::Ssl => {
                d.data.ssl_mode = [olifant_connect::SslMode::VerifyFull, olifant_connect::SslMode::Require, olifant_connect::SslMode::Prefer, olifant_connect::SslMode::Disable][ix];
            }
            SelectKind::Network => {
                d.data.ip_type = [olifant_connect::IpType::Public, olifant_connect::IpType::Private, olifant_connect::IpType::PrivateServiceConnect][ix.min(2)];
            }
            SelectKind::Login => {
                d.data.login = if ix == 0 { CloudSqlLogin::Iam } else { CloudSqlLogin::Password };
                if d.data.login == CloudSqlLogin::Iam
                    && let Some(a) = d.account.clone()
                {
                    d.data.user = a;
                }
            }
            SelectKind::Project => {
                if let Some(Ok(list)) = &d.projects
                    && let Some(id) = list.get(ix).cloned()
                {
                    d.data.project = id.clone();
                    d.data.instance.clear();
                    d.data.region.clear();
                    d.instances = None;
                    d.instances_for.clear();
                    let (pi, ii, ri) = (d.inputs.project.clone(), d.inputs.instance.clone(), d.inputs.region.clone());
                    pi.update(cx, |s, cx| s.set_value(id, window, cx));
                    ii.update(cx, |s, cx| s.set_value("", window, cx));
                    ri.update(cx, |s, cx| s.set_value("", window, cx));
                    self.conn_list_instances(cx);
                }
            }
            SelectKind::Instance => {
                if let Some(Ok(list)) = &d.instances
                    && let Some(i) = list.get(ix)
                {
                    d.data.instance = i.name.clone();
                    d.data.region = i.region.clone();
                }
            }
        }
        cx.notify();
    }

    fn conn_set_cred(&mut self, key: bool, cx: &mut Context<Self>) {
        if let Some(d) = self.conn_mut() {
            d.use_key = key;
            d.select_open = None;
        }
        cx.notify();
    }

    /// Switch between picking the instance from gcloud's lists and typing project, instance and region.
    fn conn_toggle_manual(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.conn_read(cx);
        let Some(d) = self.conn_mut() else { return };
        d.manual = !d.manual;
        d.select_open = None;
        if d.manual {
            let (pi, ii, ri) = (d.inputs.project.clone(), d.inputs.instance.clone(), d.inputs.region.clone());
            let (pv, iv, rv) = (d.data.project.clone(), d.data.instance.clone(), d.data.region.clone());
            pi.update(cx, |s, cx| s.set_value(pv, window, cx));
            ii.update(cx, |s, cx| s.set_value(iv, window, cx));
            ri.update(cx, |s, cx| s.set_value(rv, window, cx));
        } else {
            self.conn_list_instances(cx);
        }
        cx.notify();
    }

    fn conn_browse_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.first()
            {
                let text = path.display().to_string();
                let _ = this.update_in(cx, |this, window, cx| {
                    if let Some(d) = this.conn_mut() {
                        let k = d.inputs.keyfile.clone();
                        k.update(cx, |s, cx| s.set_value(text, window, cx));
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn conn_pick_color(&mut self, ix: u8, cx: &mut Context<Self>) {
        let Some(d) = self.conn_mut() else { return };
        d.data.color = ix;
        // Picking a colour applies at once: to the saved connection and to the open window.
        let saved = d.selected.clone();
        if let Some(id) = saved
            && let Some(mut p) = self.store.get(&id).cloned()
        {
            p.color = ix;
            let _ = self.store.update(p, None);
            if let Screen::Connected(c) = &mut self.screen
                && c.profile.id == id
            {
                c.profile.color = ix;
            }
        }
        cx.notify();
    }

    fn conn_toggle(&mut self, which: u8, cx: &mut Context<Self>) {
        let Some(d) = self.conn_mut() else { return };
        match which {
            0 => d.data.remember_password = !d.data.remember_password,
            1 => d.data.read_only = !d.data.read_only,
            _ => d.data.production = !d.data.production,
        }
        cx.notify();
    }

    // ---- rendering ---------------------------------------------------------------------

    /// A dropdown: a 30 px trigger and a list under it. Each option has a label and a short line below it.
    #[allow(clippy::too_many_arguments)]
    fn select_field(&self, kind: SelectKind, label: &str, value: String, placeholder: bool, options: Vec<(String, String)>, current: Option<usize>, open: bool, disabled: bool, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let id: &'static str = match kind {
            SelectKind::Ssl => "sel-ssl",
            SelectKind::Instance => "sel-inst",
            SelectKind::Login => "sel-login",
            SelectKind::Project => "sel-proj",
            SelectKind::Network => "sel-net",
        };
        let mut list = div()
            .absolute()
            .top(px(34.))
            .left_0()
            .right_0()
            .max_h(px(264.))
            .overflow_hidden()
            .p(px(4.))
            .gap(px(1.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.line)
            .bg(p.bg)
            .shadow(ui::menu_shadow(&p))
            .occlude()
            .flex()
            .flex_col();
        for (ix, (l, sub)) in options.iter().enumerate() {
            let on = current == Some(ix);
            list = list.child(
                div()
                    .id((id, ix))
                    .px(px(9.))
                    .py(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .hover(|d| d.bg(p.sel))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().overflow_hidden().whitespace_nowrap().text_color(p.text).child(l.clone()))
                            .when(!sub.is_empty(), |d| d.child(div().overflow_hidden().whitespace_nowrap().text_size(px(11.)).text_color(p.t3).child(sub.clone()))),
                    )
                    .when(on, |d| d.child(crate::assets::icon("check", 13.).text_color(p.accent)))
                    .on_click(cx.listener(move |this, _, window, cx| this.conn_pick(kind, ix, window, cx))),
            );
        }
        ui::labelled(
            &p,
            label,
            div()
                .relative()
                .child(
                    ui::input_box(&p)
                        .id(id)
                        .when(!disabled, |d| d.cursor_pointer())
                        .when(disabled, |d| d.opacity(0.55))
                        .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().when(placeholder, |d| d.text_color(p.t3)).child(value))
                        .child(crate::assets::icon("chev-d", 12.).text_color(p.t3))
                        .when(!disabled, |d| {
                            d.on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(d) = this.conn_mut() {
                                    d.select_open = if d.select_open == Some(kind) { None } else { Some(kind) };
                                }
                                cx.notify();
                            }))
                        }),
                )
                .when(open && !options.is_empty() && !disabled, |d| d.child(list)),
        )
    }

    /// A checkbox with a title and a line of explanation under it.
    fn check_row(&self, id: &'static str, title: &str, desc: Option<&str>, on: bool, which: u8, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.pal;
        div()
            .id(id)
            .flex()
            .items_start()
            .gap(px(9.))
            .cursor_pointer()
            .child(
                div()
                    .mt(px(1.))
                    .size(px(16.))
                    .flex_none()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(if on { p.accent } else { p.line })
                    .bg(if on { p.accent } else { p.bg })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(on, |c| c.child(crate::assets::icon("check", 12.).text_color(p.accent_fg))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(div().font_weight(if desc.is_some() { FontWeight::MEDIUM } else { FontWeight::NORMAL }).child(title.to_string()))
                    .when_some(desc, |d, t| d.child(div().text_size(px(12.)).text_color(p.t2).child(t.to_string()))),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.conn_toggle(which, cx)))
    }

    /// The caps label over a section: 11 px, 600, tracked, text-3.
    fn slab(&self, text: &str) -> Div {
        div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(self.pal.t3).child(text.to_uppercase())
    }

    fn form_section(&self, title: &str) -> Div {
        div().flex_1().flex_basis(px(260.)).min_w(px(240.)).flex().flex_col().gap(px(10.)).child(self.slab(title))
    }

    /// What the form holds now, read from the inputs without changing it.
    fn conn_snapshot(&self, cx: &App) -> Option<FormData> {
        let d = self.conn_dialog()?;
        let v = |e: &Entity<InputState>| e.read(cx).value().to_string();
        let mut f = d.data.clone();
        f.name = v(&d.inputs.name);
        f.host = v(&d.inputs.host);
        f.port = v(&d.inputs.port);
        f.database = v(&d.inputs.database);
        f.user = v(&d.inputs.user);
        f.ca_cert_path = v(&d.inputs.ca);
        f.client_cert_path = v(&d.inputs.cert);
        f.client_key_path = v(&d.inputs.key);
        f.project = v(&d.inputs.project);
        f.instance = v(&d.inputs.instance);
        f.region = v(&d.inputs.region);
        f.key_file = if d.use_key { v(&d.inputs.keyfile) } else { String::new() };
        Some(f)
    }

    pub(crate) fn render_connections_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.pal;
        let open_id = match &self.screen {
            Screen::Connected(c) => Some(c.profile.id.clone()),
            _ => None,
        };
        let profiles: Vec<Profile> = self.store.list().to_vec();
        let snapshot = self.conn_snapshot(cx);
        let Some(d) = self.conn_dialog() else { return div().into_any_element() };
        let selected = d.selected.clone();
        let is_open = selected.is_some() && selected == open_id;
        let mode = d.data.mode;
        let is_new = selected.is_none();
        let dirty = !is_new && d.baseline.as_ref().zip(snapshot.as_ref()).is_some_and(|(b, s)| b != s);
        let max_h = f32::from(window.viewport_size().height) - 120.;
        let tint = p.conn[(d.data.color as usize).min(11)];
        let reachable = |id: &str, this: &Self| this.probes.get(id).copied().flatten().is_some() || open_id.as_deref() == Some(id);

        // Left pane.
        let mut left = div()
            .w(px(250.))
            .flex_none()
            .h_full()
            .bg(p.panel)
            .border_r_1()
            .border_color(p.line)
            .p(px(10.))
            .pt(px(16.))
            .gap(px(4.))
            .flex()
            .flex_col()
            .child(div().flex().items_baseline().gap(px(8.)).px(px(8.)).pb(px(8.)).child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child("Connections")).child(div().text_size(px(12.)).text_color(p.t2).child(profiles.len().to_string())));
        for pr in &profiles {
            let on = selected.as_deref() == Some(pr.id.as_str());
            let id = pr.id.clone();
            let addr = match &pr.mode {
                ConnectionMode::Direct(x) => format!("{}:{} · {}", x.host, x.port, pr.database),
                ConnectionMode::CloudSql(_) => format!("Cloud SQL · {}", pr.database),
            };
            let row_tint = if on { tint } else { p.conn[(pr.color as usize).min(11)] };
            let up = on || reachable(&pr.id, self);
            left = left.child(
                div()
                    .id(SharedString::from(format!("cd-{}", pr.id)))
                    .w_full()
                    .min_h(px(50.))
                    .px(px(8.))
                    .py(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(p.sel))
                    .hover(|d| d.bg(p.sel))
                    .child(ui::mascot(&p, row_tint, 34., up && (!on || reachable(&pr.id, self) || matches!(d.test, TestState::Ok(..)))))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().font_weight(FontWeight::MEDIUM).overflow_hidden().whitespace_nowrap().child(pr.name.clone()))
                            .child(div().font_family(theme::MONO).text_size(px(11.)).text_color(p.t3).overflow_hidden().whitespace_nowrap().child(addr)),
                    )
                    .when(open_id.as_deref() == Some(pr.id.as_str()), |d| d.child(div().text_size(px(11.)).text_color(p.green).child("connected")))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(pr) = this.store.get(&id).cloned() {
                            this.conn_select(Some(pr), Mode::Direct, window, cx);
                        }
                    })),
            );
        }
        left = left.child(
            div()
                .id("cd-new")
                .w_full()
                .h(px(40.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_color(p.t2)
                .when(is_new, |d| d.bg(p.sel))
                .hover(|d| d.bg(p.sel))
                .child(div().w(px(34.)).flex().justify_center().child(crate::assets::icon("plus", 16.).text_color(p.t2)))
                .child(div().flex_1().child("New connection"))
                .child(ui::kbd(&p, "⌘N"))
                .on_click(cx.listener(|this, _, window, cx| this.open_new_connection(Mode::Direct, window, cx))),
        );

        // Right pane: form.
        let d = self.conn_dialog().unwrap();
        let (name, host, port, database, user, password, ca, cert, key, project, instance, region, url) = (
            d.inputs.name.clone(), d.inputs.host.clone(), d.inputs.port.clone(), d.inputs.database.clone(), d.inputs.user.clone(), d.inputs.password.clone(),
            d.inputs.ca.clone(), d.inputs.cert.clone(), d.inputs.key.clone(), d.inputs.project.clone(), d.inputs.instance.clone(), d.inputs.region.clone(), d.inputs.url.clone(),
        );
        let mono = |e: &Entity<InputState>| ui::input_box(&p).font_family(theme::MONO).text_size(px(12.5)).child(Input::new(e).appearance(false).cleanable(false));
        let safety = self
            .form_section("Safety")
            .child(self.check_row("cb-ro", "Read-only", Some("Opens every session read-only. Editing data and changing schema are switched off."), d.data.read_only, 1, cx))
            .child(self.check_row("cb-prod", "Production", Some("Marks the window as production and asks before any statement that changes data."), d.data.production, 2, cx));
        let remember = d.data.remember_password;
        let pw_row = ui::labelled(&p, "Password", ui::input_box(&p).child(Input::new(&password).appearance(false).cleanable(false).mask_toggle()));
        let sections: Div = match mode {
            Mode::Direct => {
                let ssl_vals = [("verify-full", "Encrypted, and the server is verified"), ("require", "Encrypted, server not verified"), ("prefer", "Encrypted if the server offers it"), ("disable", "Not encrypted")];
                let ssl_cur = match d.data.ssl_mode {
                    olifant_connect::SslMode::VerifyFull | olifant_connect::SslMode::VerifyCa => "verify-full",
                    olifant_connect::SslMode::Require => "require",
                    olifant_connect::SslMode::Prefer => "prefer",
                    olifant_connect::SslMode::Disable => "disable",
                };
                let ssl_help = match ssl_cur {
                    "verify-full" => "Encrypted, and the server certificate and host name are checked. Use this for anything remote.",
                    "require" => "Encrypted, but the server is not verified.",
                    "prefer" => "Encrypted when the server offers it, otherwise not.",
                    _ => "Not encrypted. Only for a server on this computer.",
                };
                let certs_open = d.certs_open;
                let sel_open = d.select_open == Some(SelectKind::Ssl);
                let ssl = self.select_field(
                    SelectKind::Ssl, "SSL mode", ssl_cur.to_string(), false,
                    ssl_vals.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(), ssl_vals.iter().position(|(a, _)| *a == ssl_cur), sel_open, false, cx,
                );
                let url_hint = d.url_hint;
                let server = self
                    .form_section("Server")
                    .when(is_new, |x| {
                        x.child(ui::labelled(&p, "Paste a connection URL", mono(&url))).when_some(url_hint, |x, ok| {
                            x.child(div().text_size(px(12.)).text_color(if ok { p.green } else { p.t2 }).child(if ok {
                                "Filled in the fields below. A password in the URL goes to the keychain, not the saved connection."
                            } else {
                                "That does not look like a postgres:// URL yet."
                            }))
                        })
                    })
                    .child(div().flex().gap(px(10.)).child(div().flex_1().child(ui::labelled(&p, "Host", mono(&host)))).child(div().w(px(90.)).child(ui::labelled(&p, "Port", mono(&port)))))
                    .child(ui::labelled(&p, "Database", mono(&database)));
                let signin = self
                    .form_section("Sign-in")
                    .child(ui::labelled(&p, "User", mono(&user)))
                    .child(pw_row)
                    .child(self.check_row("cb-pw", "Save password in keychain", None, remember, 0, cx));
                let enc = self
                    .form_section("Encryption")
                    .child(ssl)
                    .child(div().text_size(px(12.)).text_color(p.t2).child(ssl_help))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                div()
                                    .id("certs")
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .cursor_pointer()
                                    .text_color(p.t2)
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(crate::assets::icon(if certs_open { "chev-d" } else { "chev-r" }, 12.).text_color(p.t3))
                                    .child("Certificates")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(d) = this.conn_mut() {
                                            d.certs_open = !d.certs_open;
                                        }
                                        cx.notify();
                                    })),
                            )
                            .when(certs_open, |x| {
                                x.child(ui::labelled(&p, "Root certificate", mono(&ca)))
                                    .child(ui::labelled(&p, "Client certificate", mono(&cert)))
                                    .child(ui::labelled(&p, "Client key", mono(&key)))
                            }),
                    );
                div().flex().flex_col().gap(px(20.)).child(div().flex().flex_wrap().gap(px(20.)).child(server).child(signin)).child(div().flex().flex_wrap().gap(px(20.)).child(enc).child(safety))
            }
            Mode::CloudSql => {
                let proj_open = d.select_open == Some(SelectKind::Project);
                let inst_open = d.select_open == Some(SelectKind::Instance);
                let has_project = !d.instances_for.is_empty();
                let account = d.account.clone();
                let password_login = d.data.login == CloudSqlLogin::Password;
                let (use_key, typed) = (d.use_key, d.manual);
                let keyfile = d.inputs.keyfile.clone();
                let net_open = d.select_open == Some(SelectKind::Network);
                let net_cur = d.data.ip_type;
                let (proj_field, proj_manual) = match &d.projects {
                    _ if typed => (None, true),
                    Some(Ok(list)) if !list.is_empty() => {
                        let cur = (!d.data.project.is_empty()).then(|| d.data.project.clone());
                        let opts: Vec<(String, String)> = list.iter().map(|i| (i.clone(), String::new())).collect();
                        let pos = cur.as_ref().and_then(|c| list.iter().position(|x| x == c));
                        (Some(self.select_field(SelectKind::Project, "Project", cur.clone().unwrap_or_else(|| "Choose a project".into()), cur.is_none(), opts, pos, proj_open, false, cx)), false)
                    }
                    _ => (None, true),
                };
                let (inst_value, inst_placeholder, inst_options, inst_pos, manual) = match (&d.instances, has_project) {
                    _ if typed => (String::new(), true, vec![], None, true),
                    (_, false) => ("Choose a project first".to_string(), true, vec![], None, false),
                    (None, true) => ("Loading instances…".to_string(), true, vec![], None, false),
                    (Some(Err(_)), true) => (String::new(), true, vec![], None, true),
                    (Some(Ok(list)), true) => {
                        let cur = if d.data.instance.is_empty() { "Choose an instance".to_string() } else { d.data.instance.clone() };
                        (cur, d.data.instance.is_empty(), list.iter().map(|i| (i.name.clone(), format!("{} · {}", i.region, i.version))).collect(), list.iter().position(|i| i.name == d.data.instance), false)
                    }
                };
                let inst_err = match &d.instances {
                    Some(Err(e)) if !typed => Some(e.clone()),
                    _ => None,
                };
                let inst = if manual {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(div().flex().gap(px(10.)).child(div().flex_1().child(ui::labelled(&p, "Instance", mono(&instance)))).child(div().flex_1().child(ui::labelled(&p, "Region", mono(&region)))))
                        .when_some(inst_err, |x, e| x.child(div().text_size(px(12.)).text_color(p.t3).child(format!("Could not list instances ({e}). Type the instance name instead."))))
                } else {
                    let meta = d.instances.as_ref().and_then(|r| r.as_ref().ok()).and_then(|l| l.iter().find(|i| i.name == d.data.instance)).map(|i| (i.region.clone(), i.version.clone()));
                    let chip = |t: String| div().px(px(8.)).h(px(20.)).flex().items_center().rounded(px(4.)).bg(p.raised).text_size(px(12.)).text_color(p.t2).child(t);
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(self.select_field(SelectKind::Instance, "Instance", inst_value, inst_placeholder, inst_options, inst_pos, inst_open, !has_project, cx))
                        .when_some(meta, |x, (r, v)| x.child(div().flex().gap(px(6.)).child(chip(r)).child(chip(v))))
                };
                let cred_seg = ui::seg_track(&p)
                    .child(ui::seg_option(&p, "cd-adc", "gcloud sign-in", !use_key).on_click(cx.listener(|this, _, _, cx| this.conn_set_cred(false, cx))))
                    .child(ui::seg_option(&p, "cd-key", "Service-account key", use_key).on_click(cx.listener(|this, _, _, cx| this.conn_set_cred(true, cx))));
                let toggle = div().flex().justify_end().child(
                    ui::button(&p, "cd-manual", None, if typed { "Pick from a list" } else { "Type it in instead" }, Variant::Ghost, false).on_click(cx.listener(|this, _, window, cx| this.conn_toggle_manual(window, cx))),
                );
                let google = self
                    .form_section("Google account")
                    .child(div().flex().child(cred_seg))
                    .when(use_key, |x| {
                        x.child(ui::labelled(
                            &p,
                            "Key file",
                            div()
                                .flex()
                                .gap(px(6.))
                                .child(div().flex_1().child(mono(&keyfile)))
                                .child(ui::button(&p, "cd-browse", None, "Browse…", Variant::Outline, false).on_click(cx.listener(|this, _, window, cx| this.conn_browse_key(window, cx)))),
                        ))
                        .child(div().text_size(px(12.)).text_color(p.t2).child("Olifant saves the path to this file, never the key inside it."))
                    })
                    .when(!use_key, |x| x.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .px(px(10.))
                            .py(px(8.))
                            .rounded(px(6.))
                            .bg(if account.is_some() { p.green_bg } else { p.raised })
                            .when(account.is_some(), |d| d.child(crate::assets::icon("check", 14.).text_color(p.green)))
                            .child(match &account {
                                Some(a) => div().flex_1().min_w_0().child("Signed in to gcloud as ").child(div().font_family(theme::MONO).text_size(px(12.5)).child(a.clone())),
                                None => div().flex_1().min_w_0().text_color(p.t2).child("Not signed in to gcloud. Run gcloud auth login, then reopen this form."),
                            }),
                    ))
                    .child(toggle)
                    .child(if proj_manual { ui::labelled(&p, "Project", mono(&project)) } else { proj_field.unwrap_or_else(div) })
                    .child(inst);
                let login_seg = ui::seg_track(&p)
                    .child(ui::seg_option(&p, "cd-iam", "Google account (IAM)", !password_login).on_click(cx.listener(|this, _, window, cx| this.conn_pick(SelectKind::Login, 0, window, cx))))
                    .child(ui::seg_option(&p, "cd-dbu", "Database user", password_login).on_click(cx.listener(|this, _, window, cx| this.conn_pick(SelectKind::Login, 1, window, cx))));
                let signin = self
                    .form_section("Sign-in")
                    .child(ui::labelled(&p, "Database", mono(&database)))
                    .child(ui::labelled(&p, "Log in with", div().flex().child(login_seg)))
                    .when(!password_login, |x| {
                        x.child(ui::labelled(&p, "Database user", mono(&user))).child(div().text_size(px(12.)).text_color(p.t2).child(if use_key {
                            "The service account name without .gserviceaccount.com. No password is stored.".to_string()
                        } else {
                            match &account {
                                Some(a) => format!("Your Google account email. Left blank, it is {a}. No password is stored."),
                                None => "Your Google account email. No password is stored.".into(),
                            }
                        }))
                    })
                    .when(password_login, |x| x.child(ui::labelled(&p, "User", mono(&user))).child(pw_row).child(self.check_row("cb-pw", "Save password in keychain", None, remember, 0, cx)));
                let net_opts = vec![
                    ("Public IP".to_string(), "Over the internet, to the instance's public address".to_string()),
                    ("Private IP".to_string(), "Inside your VPC network".to_string()),
                    ("Private Service Connect".to_string(), "Through an endpoint in your own network".to_string()),
                ];
                let net_ix = match net_cur {
                    olifant_connect::IpType::Public => 0,
                    olifant_connect::IpType::Private => 1,
                    olifant_connect::IpType::PrivateServiceConnect => 2,
                };
                let net_help = ["Works from anywhere. The instance needs a public address.", "This computer must be able to reach the VPC, for example over a VPN.", "Use when the instance is published through Private Service Connect."][net_ix];
                let net_label = net_opts[net_ix].0.clone();
                let how = self
                    .form_section("Network path")
                    .child(self.select_field(SelectKind::Network, "Reach the instance over", net_label, false, net_opts, Some(net_ix), net_open, false, cx))
                    .child(div().text_size(px(12.)).text_color(p.t2).child(net_help))
                    .child(div().text_color(p.t2).child("Encrypted with a short-lived certificate on every path, with no proxy to run. Your account needs the Cloud SQL Client role, and Cloud SQL Instance User for IAM login."));
                div().flex().flex_col().gap(px(20.)).child(div().flex().flex_wrap().gap(px(20.)).child(google).child(signin)).child(div().flex().flex_wrap().gap(px(20.)).child(how).child(safety))
            }
        };

        let d = self.conn_dialog().unwrap();
        let color = d.data.color as usize;
        let errors = d.errors.clone();
        let note = d.note.clone();
        let filled = |e: &Entity<InputState>| !e.read(cx).value().trim().is_empty();
        let typed_inst = d.manual || (matches!(&d.instances, Some(Err(_))) && !d.instances_for.is_empty());
        let can_test = mode == Mode::Direct
            || (filled(&d.inputs.project)
                && if typed_inst { filled(&d.inputs.instance) && filled(&d.inputs.region) } else { !d.data.instance.is_empty() }
                && (!d.use_key || filled(&d.inputs.keyfile)));
        let testing = matches!(d.test, TestState::Running(_));
        // The test box: four steps, then one line. The engine reports one result, so on a failure the
        // step that failed is worked out from the message.
        let labels: [&str; 4] = if mode == Mode::CloudSql { ["Google sign-in", "Find instance", "Encrypt", "Sign in"] } else { ["Reach server", "Encrypt", "Sign in", "Read version"] };
        let test_box: Option<Div> = match &d.test {
            TestState::None => None,
            t => {
                let (states, msg, ok, bad): ([u8; 4], String, bool, bool) = match t {
                    TestState::Running(_) => ([1, 0, 0, 0], "Testing…".into(), false, false),
                    TestState::Ok(ms, ver, tls) => ([2, 2, 2, 2], format!("Connected in {ms} ms. {ver}{tls}"), true, false),
                    TestState::Failed(e) => {
                        let low = e.to_lowercase();
                        let at = if low.contains("password") || low.contains("authentication") || low.contains("role ") { 2 } else if low.contains("ssl") || low.contains("tls") || low.contains("certificate") { 1 } else { 0 };
                        let mut st = [0u8; 4];
                        for (i, s) in st.iter_mut().enumerate() {
                            *s = if i < at { 2 } else if i == at { 3 } else { 0 };
                        }
                        (st, e.clone(), false, true)
                    }
                    TestState::None => unreachable!(),
                };
                let mut steps = div().flex().flex_wrap().items_center().gap_x(px(20.)).gap_y(px(6.));
                for (i, l) in labels.iter().enumerate() {
                    let (icon, col) = match states[i] {
                        2 => (Some("check"), p.green),
                        3 => (Some("x"), p.red),
                        1 => (Some("refresh"), p.accent),
                        _ => (None, p.t3),
                    };
                    steps = steps.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if states[i] == 0 { p.t3 } else { p.t2 })
                            .child(match icon {
                                Some(n) => crate::assets::icon(n, 13.).text_color(col).into_any_element(),
                                None => div().size(px(6.)).rounded_full().bg(p.t3).into_any_element(),
                            })
                            .child(l.to_string()),
                    );
                }
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .px(px(14.))
                        .py(px(11.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(if ok { p.green } else if bad { p.red } else { p.line })
                        .bg(if ok { p.green_bg } else { p.panel })
                        .child(steps)
                        .child(div().text_color(if bad { p.red } else { p.text }).child(msg)),
                )
            }
        };
        let type_chip = if mode == Mode::CloudSql { "Cloud SQL" } else { "Direct" };
        let mut swatches = div().w(px(6. * 28.)).flex().flex_wrap().gap(px(2.));
        for (stored, _) in theme::CONN_COLORS {
            swatches = swatches.child(
                div()
                    .id(("swatch", stored))
                    .size(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .border_2()
                    .border_color(if stored == color { p.text } else { rgba(0x00000000) })
                    .child(div().size(px(14.)).rounded_full().bg(p.conn[stored]))
                    .on_click(cx.listener(move |this, _, _, cx| this.conn_pick_color(stored as u8, cx))),
            );
        }
        let seg = ui::seg_track(&p)
            .child(ui::seg_option(&p, "cd-direct", "Direct", mode == Mode::Direct).on_click(cx.listener(|this, _, _, cx| {
                if let Some(d) = this.conn_mut() {
                    d.data.mode = Mode::Direct;
                }
                cx.notify();
            })))
            .child(ui::seg_option(&p, "cd-cloud", "Cloud SQL", mode == Mode::CloudSql).on_click(cx.listener(|this, _, _, cx| {
                if let Some(d) = this.conn_mut() {
                    d.data.mode = Mode::CloudSql;
                }
                this.conn_fetch_account(cx);
                this.conn_fetch_projects(cx);
                cx.notify();
            })));
        let online_now = d.selected.as_deref().is_some_and(|id| reachable(id, self)) || matches!(d.test, TestState::Ok(..));
        let header = div()
            .flex()
            .flex_wrap()
            .items_end()
            .gap_x(px(16.))
            .gap_y(px(14.))
            .child(ui::mascot(&p, tint, 56., online_now))
            .child(
                div()
                    .flex_1()
                    .flex_basis(px(220.))
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.t2)
                            .child(if is_new { "New connection" } else { "Name" })
                            .child(div().h(px(20.)).px(px(7.)).flex().items_center().rounded(px(4.)).bg(p.raised).text_size(px(11.)).child(type_chip)),
                    )
                    .child(ui::input_box(&p).h(px(36.)).text_size(px(15.)).child(Input::new(&name).appearance(false).cleanable(false))),
            )
            .child(ui::labelled(&p, "Color", swatches));
        let right = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("cd-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll().restrict_scroll_to_axis()
                    .px(px(22.))
                    .py(px(20.))
                    .flex()
                    .flex_col()
                    .gap(px(20.))
                    .child(header)
                    .when(is_new, |x| x.child(div().flex().items_center().gap(px(12.)).child(self.slab("Type")).child(seg)))
                    .child(sections)
                    .when_some(test_box, |x, t| x.child(t))
                    .when(!errors.is_empty(), |x| x.child(div().text_color(p.red).text_size(px(12.)).child(errors.join(" · ")))),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(22.))
                    .py(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .bg(p.panel)
                    .border_t_1()
                    .border_color(p.line)
                    .when(is_open, |x| x.child(ui::button(&p, "cd-disc", None, "Disconnect", Variant::Ghost, false).on_click(cx.listener(|this, _, window, cx| {
                        this.close_overlay(window, cx);
                        this.disconnect(cx);
                    }))))
                    .when(dirty, |x| x.child(div().flex().items_center().gap(px(6.)).text_size(px(12.)).text_color(p.amber).child(div().size(px(6.)).rounded_full().bg(p.amber)).child("Unsaved changes")))
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_size(px(12.)).text_color(p.t3).child(note.unwrap_or_default()))
                    .child(ui::button(&p, "cd-test", None, "Test connection", Variant::Outline, !can_test || testing).on_click(cx.listener(|this, _, _, cx| this.conn_test(cx))))
                    .child(ui::button(&p, "cd-cancel", None, "Cancel", Variant::Ghost, false).on_click(cx.listener(|this, _, window, cx| this.close_overlay(window, cx))))
                    .child(ui::button(&p, "cd-save", None, "Save", Variant::Outline, false).on_click(cx.listener(|this, _, window, cx| this.conn_save(false, window, cx))))
                    .child(ui::button(&p, "cd-connect", None, "Connect", Variant::Primary, false).on_click(cx.listener(|this, _, window, cx| this.conn_save(true, window, cx)))),
            );
        ui::dialog(&p, 960., div().flex().h(px(max_h.clamp(460., 700.))).child(left).child(right)).into_any_element()
    }
}

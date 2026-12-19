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
}

pub(crate) enum TestState {
    None,
    Running(Instant),
    Ok(u128, String),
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
}

pub(crate) struct ConnDialog {
    /// The profile being edited; `None` for a new one.
    pub selected: Option<String>,
    pub data: FormData,
    pub inputs: DialogInputs,
    pub certs_open: bool,
    pub select_open: Option<SelectKind>,
    pub instances: Option<Result<Vec<InstanceInfo>, String>>,
    pub instances_for: String,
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
        };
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
        let selected = profile.map(|p| p.id);
        self.overlay = Some(Overlay::Connections(Box::new(ConnDialog {
            selected,
            data,
            inputs,
            certs_open: false,
            select_open: None,
            instances: None,
            instances_for: String::new(),
            account,
            test: TestState::None,
            test_request: None,
            errors: vec![],
            note: None,
        })));
        if mode == Mode::CloudSql || self.conn_dialog().is_some_and(|d| d.data.mode == Mode::CloudSql) {
            self.conn_list_instances(cx);
            self.conn_fetch_account(cx);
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
        if d.data.mode == Mode::Direct || d.data.login == CloudSqlLogin::Password || d.account.is_none() {
            d.data.user = v(&d.inputs.user);
        }
        d.data.ca_cert_path = v(&d.inputs.ca);
        d.data.client_cert_path = v(&d.inputs.cert);
        d.data.client_key_path = v(&d.inputs.key);
        d.data.project = v(&d.inputs.project);
        if d.instances.as_ref().is_none_or(|r| r.is_err()) || d.instances_for.is_empty() {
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
    pub(crate) fn conn_test_event(&mut self, request: RequestId, session: Option<SessionId>, error: Option<String>, cx: &mut Context<Self>) -> bool {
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
                    olifant_connect::SslMode::Disable | olifant_connect::SslMode::Prefer if d.data.mode == Mode::Direct => String::new(),
                    _ => " · TLS".into(),
                };
                TestState::Ok(started.elapsed().as_millis(), tls)
            }
        };
        if let Some(s) = session {
            self.handle.disconnect(s);
        }
        cx.notify();
        true
    }

    fn conn_pick(&mut self, kind: SelectKind, ix: usize, cx: &mut Context<Self>) {
        let Some(d) = self.conn_mut() else { return };
        d.select_open = None;
        match kind {
            SelectKind::Ssl => {
                d.data.ssl_mode = [olifant_connect::SslMode::VerifyFull, olifant_connect::SslMode::Require, olifant_connect::SslMode::Prefer, olifant_connect::SslMode::Disable][ix];
            }
            SelectKind::Login => {
                d.data.login = if ix == 0 { CloudSqlLogin::Iam } else { CloudSqlLogin::Password };
                if d.data.login == CloudSqlLogin::Iam
                    && let Some(a) = d.account.clone()
                {
                    d.data.user = a;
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

    fn text_field(&self, label: &str, e: &Entity<InputState>, mono: bool) -> Div {
        let p = self.pal;
        ui::labelled(&p, label, ui::input_box(&p).when(mono, |d| d.font_family(theme::MONO)).child(Input::new(e).appearance(false).cleanable(false)))
    }

    fn select_field(&self, kind: SelectKind, label: &str, value: String, placeholder: bool, options: Vec<String>, open: bool, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let id: &'static str = match kind {
            SelectKind::Ssl => "sel-ssl",
            SelectKind::Instance => "sel-inst",
            SelectKind::Login => "sel-login",
        };
        let mut list = div()
            .absolute()
            .top(px(32.))
            .left_0()
            .right_0()
            .p(px(4.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.line)
            .bg(p.bg)
            .shadow(ui::menu_shadow(&p))
            .occlude()
            .flex()
            .flex_col();
        for (ix, o) in options.iter().enumerate() {
            list = list.child(
                div()
                    .id((id, ix))
                    .h(px(28.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|d| d.bg(p.sel))
                    .child(o.clone())
                    .on_click(cx.listener(move |this, _, _, cx| this.conn_pick(kind, ix, cx))),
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
                        .cursor_pointer()
                        .child(div().flex_1().when(placeholder, |d| d.text_color(p.t3)).child(value))
                        .child(crate::assets::icon("chev-d", 12.).text_color(p.t3))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(d) = this.conn_mut() {
                                d.select_open = if d.select_open == Some(kind) { None } else { Some(kind) };
                            }
                            cx.notify();
                        })),
                )
                .when(open && !options.is_empty(), |d| d.child(list)),
        )
    }

    fn check(&self, id: &'static str, label: &str, on: bool, which: u8, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.pal;
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(8.))
            .cursor_pointer()
            .child(
                div()
                    .size(px(16.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(if on { p.accent } else { p.line })
                    .bg(if on { p.accent } else { p.bg })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(on, |c| c.child(crate::assets::icon("check", 12.).text_color(p.accent_fg))),
            )
            .child(label.to_string())
            .on_click(cx.listener(move |this, _, _, cx| this.conn_toggle(which, cx)))
    }

    pub(crate) fn render_connections_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.pal;
        let open_id = match &self.screen {
            Screen::Connected(c) => Some(c.profile.id.clone()),
            _ => None,
        };
        let profiles: Vec<Profile> = self.store.list().to_vec();
        let Some(d) = self.conn_dialog() else { return div().into_any_element() };
        let selected = d.selected.clone();
        let is_open = selected.is_some() && selected == open_id;
        let mode = d.data.mode;
        let max_h = f32::from(window.viewport_size().height) - 120.;

        // Left pane.
        let mut left = div()
            .w(px(250.))
            .flex_none()
            .h_full()
            .bg(p.panel)
            .border_r_1()
            .border_color(p.line)
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(48.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child("Connections"))
                    .child(div().flex_1())
                    .child(ui::icon_button(&p, "cd-plus", "plus", None).on_click(cx.listener(|this, _, window, cx| this.open_new_connection(Mode::Direct, window, cx)))),
            );
        for pr in &profiles {
            let on = selected.as_deref() == Some(pr.id.as_str());
            let id = pr.id.clone();
            let addr = match &pr.mode {
                ConnectionMode::Direct(x) => format!("{}:{} · {}", x.host, x.port, pr.database),
                ConnectionMode::CloudSql(_) => format!("Cloud SQL · {}", pr.database),
            };
            left = left.child(
                div()
                    .id(SharedString::from(format!("cd-{}", pr.id)))
                    .h(px(44.))
                    .mx(px(6.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(p.sel))
                    .hover(|d| d.bg(p.sel))
                    .child(div().size(px(10.)).flex_none().rounded_full().bg(p.conn[(pr.color as usize).min(4)]))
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
                .h(px(40.))
                .mx(px(6.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_color(p.t2)
                .when(selected.is_none(), |d| d.bg(p.sel))
                .hover(|d| d.bg(p.sel))
                .child(crate::assets::icon("plus", 14.).text_color(p.t2))
                .child("New connection")
                .on_click(cx.listener(|this, _, window, cx| this.open_new_connection(Mode::Direct, window, cx))),
        );

        // Right pane: form.
        let d = self.conn_dialog().unwrap();
        let title = if d.data.name.is_empty() && selected.is_none() { "New connection".to_string() } else { d.data.name.clone() };
        let form: Div = match mode {
            Mode::Direct => {
                let ssl_vals = ["verify-full", "require", "prefer", "disable"];
                let ssl_cur = match d.data.ssl_mode {
                    olifant_connect::SslMode::VerifyFull => "verify-full",
                    olifant_connect::SslMode::VerifyCa => "verify-ca",
                    olifant_connect::SslMode::Require => "require",
                    olifant_connect::SslMode::Prefer => "prefer",
                    olifant_connect::SslMode::Disable => "disable",
                };
                let certs_open = d.certs_open;
                let sel_open = d.select_open == Some(SelectKind::Ssl);
                let (name, host, port, database, user, password, ca, cert, key) =
                    (d.inputs.name.clone(), d.inputs.host.clone(), d.inputs.port.clone(), d.inputs.database.clone(), d.inputs.user.clone(), d.inputs.password.clone(), d.inputs.ca.clone(), d.inputs.cert.clone(), d.inputs.key.clone());
                let ssl = self.select_field(SelectKind::Ssl, "SSL", ssl_cur.to_string(), false, ssl_vals.iter().map(|s| s.to_string()).collect(), sel_open, cx);
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(self.text_field("Name", &name, false))
                    .child(div().flex().gap(px(12.)).child(div().flex_1().child(self.text_field("Host", &host, true))).child(div().w(px(130.)).child(self.text_field("Port", &port, true))))
                    .child(div().flex().gap(px(12.)).child(div().flex_1().child(self.text_field("Database", &database, true))).child(div().flex_1().child(self.text_field("User", &user, true))))
                    .child(div().flex().gap(px(12.)).child(div().flex_1().child(self.text_field("Password", &password, false))).child(div().flex_1().child(ssl)))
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
                                x.child(self.text_field("Root certificate", &ca, true))
                                    .child(self.text_field("Client certificate", &cert, true))
                                    .child(self.text_field("Client key", &key, true))
                            }),
                    )
            }
            Mode::CloudSql => {
                let login_open = d.select_open == Some(SelectKind::Login);
                let inst_open = d.select_open == Some(SelectKind::Instance);
                let login_val = if d.data.login == CloudSqlLogin::Iam { "IAM, as your Google account" } else { "Database user and password" };
                let (name, project, database, user, password, instance, region) =
                    (d.inputs.name.clone(), d.inputs.project.clone(), d.inputs.database.clone(), d.inputs.user.clone(), d.inputs.password.clone(), d.inputs.instance.clone(), d.inputs.region.clone());
                let has_project = !d.instances_for.is_empty();
                let (inst_value, inst_placeholder, inst_options, manual) = match (&d.instances, has_project) {
                    (_, false) => ("Enter a project to list instances".to_string(), true, vec![], false),
                    (None, true) => ("Loading instances…".to_string(), true, vec![], false),
                    (Some(Err(_)), true) => (String::new(), true, vec![], true),
                    (Some(Ok(list)), true) => {
                        let cur = if d.data.instance.is_empty() { "Choose an instance".to_string() } else { format!("{} · {}", d.data.instance, d.data.region) };
                        (cur, d.data.instance.is_empty(), list.iter().map(|i| format!("{} · {}", i.name, i.region)).collect(), false)
                    }
                };
                let inst_err = match &d.instances {
                    Some(Err(e)) => Some(e.clone()),
                    _ => None,
                };
                let need_user = d.data.login == CloudSqlLogin::Password || d.account.is_none();
                let login_sel = self.select_field(SelectKind::Login, "Log in with", login_val.to_string(), false, vec!["IAM, as your Google account".into(), "Database user and password".into()], login_open, cx);
                let password_login = d.data.login == CloudSqlLogin::Password;
                let inst = if manual {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(div().flex().gap(px(12.)).child(div().flex_1().child(self.text_field("Instance", &instance, true))).child(div().flex_1().child(self.text_field("Region", &region, true))))
                        .when_some(inst_err, |x, e| x.child(div().text_size(px(12.)).text_color(p.t3).child(format!("Could not list instances ({e}). Type the instance name instead."))))
                } else {
                    self.select_field(SelectKind::Instance, "Instance", inst_value, inst_placeholder, inst_options, inst_open, cx)
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(self.text_field("Name", &name, false))
                    .child(self.text_field("Google Cloud project", &project, true))
                    .child(inst)
                    .child(self.text_field("Database", &database, true))
                    .child(login_sel)
                    .when(need_user, |x| x.child(self.text_field(if password_login { "User" } else { "Google account email" }, &user, true)))
                    .when(password_login, |x| x.child(self.text_field("Password", &password, false)))
                    .child(div().text_size(px(12.)).text_color(p.t2).child("Uses your gcloud sign-in. No proxy process or driver setup is needed."))
            }
        };

        let d = self.conn_dialog().unwrap();
        let color = d.data.color as usize;
        let (remember, ro, prod) = (d.data.remember_password, d.data.read_only, d.data.production);
        let errors = d.errors.clone();
        let note = d.note.clone();
        let test_text: (String, Rgba) = match &d.test {
            TestState::None => ("Not tested yet".into(), p.t3),
            TestState::Running(_) => ("Testing…".into(), p.t2),
            TestState::Ok(ms, tls) => (format!("Connected in {ms} ms{tls}"), p.green),
            TestState::Failed(e) => (e.clone(), p.red),
        };
        let mut swatches = div().flex().items_center().gap(px(2.));
        for i in 0..5usize {
            swatches = swatches.child(
                div()
                    .id(("swatch", i))
                    .size(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .border_2()
                    .border_color(if i == color { p.text } else { rgba(0x00000000) })
                    .child(div().size(px(14.)).rounded_full().bg(p.conn[i]))
                    .on_click(cx.listener(move |this, _, _, cx| this.conn_pick_color(i as u8, cx))),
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
                cx.notify();
            })));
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
                    .overflow_y_scroll()
                    .p(px(20.))
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(div().flex().items_center().child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(title)).child(div().flex_1()).child(seg))
                    .child(form)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(div().flex().items_center().gap(px(12.)).child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(p.t2).child("Color")).child(swatches).child(div().flex_1().text_size(px(12.)).text_color(p.t3).child("Tints the window edge and status bar, so you can tell databases apart.")))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(18.))
                                    .child(self.check("cb-pw", "Save password in keychain", remember, 0, cx))
                                    .child(self.check("cb-ro", "Read-only", ro, 1, cx))
                                    .child(self.check("cb-prod", "Production", prod, 2, cx)),
                            ),
                    )
                    .when(!errors.is_empty(), |x| x.child(div().text_color(p.red).text_size(px(12.)).child(errors.join(" · ")))),
            )
            .child(
                div()
                    .h(px(52.))
                    .flex_none()
                    .px(px(20.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .border_t_1()
                    .border_color(p.line)
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_size(px(12.)).text_color(test_text.1).child(note.map(|n| format!("{n} · ")).unwrap_or_default() + &test_text.0))
                    .when(is_open, |x| x.child(ui::button(&p, "cd-disc", None, "Disconnect", Variant::Ghost, false).on_click(cx.listener(|this, _, window, cx| {
                        this.close_overlay(window, cx);
                        this.disconnect(cx);
                    }))))
                    .child(ui::button(&p, "cd-test", None, "Test", Variant::Ghost, false).on_click(cx.listener(|this, _, _, cx| this.conn_test(cx))))
                    .child(ui::button(&p, "cd-cancel", None, "Cancel", Variant::Outline, false).on_click(cx.listener(|this, _, window, cx| this.close_overlay(window, cx))))
                    .child(ui::button(&p, "cd-save", None, "Save", Variant::Outline, false).on_click(cx.listener(|this, _, window, cx| this.conn_save(false, window, cx))))
                    .child(ui::button(&p, "cd-connect", None, "Connect", Variant::Primary, false).on_click(cx.listener(|this, _, window, cx| this.conn_save(true, window, cx)))),
            );
        ui::dialog(&p, 900., div().flex().h(px(max_h.clamp(420., 640.))).child(left).child(right)).into_any_element()
    }
}

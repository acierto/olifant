//! DDL: the definition of one object, read-only, in mono with line numbers and syntax colours.
//! Tables, views and the like show it as a view inside their own tab (see `table_views`); functions,
//! procedures, sequences and types have no columns, so their tab shows only this.

use super::tabs::TabKind;
use super::ui::{self, Variant};
use super::*;
use olifant_catalog::ddl::DdlTarget;

pub(super) enum DdlState {
    Loading,
    Failed(String),
    Ready,
}

pub(super) struct DdlTab {
    pub title: String,
    pub db: String,
    pub target: DdlTarget,
    pub request: RequestId,
    pub text: String,
    pub state: DdlState,
}

/// The definition with a 40 px right-aligned line-number gutter and syntax colours.
pub(super) fn ddl_body(p: &theme::Palette, id: impl Into<ElementId>, text: &str) -> AnyElement {
    let lines: Vec<&str> = text.lines().collect();
    let gutter = div()
        .w(px(40.))
        .flex_none()
        .flex()
        .flex_col()
        .items_end()
        .pr(px(10.))
        .font_family(theme::MONO)
        .text_size(px(12.5))
        .text_color(p.t3)
        .children((1..=lines.len().max(1)).map(|n| div().h(px(22.)).flex().items_center().child(n.to_string())));
    let code = div().flex().flex_col().pl(px(6.)).children(lines.iter().map(|l| ui::sql_line(p, l)));
    div()
        .id(id)
        .size_full()
        .overflow_scroll()
        .py(px(10.))
        .child(div().flex().child(gutter).child(code))
        .into_any_element()
}

impl AppView {
    pub(super) fn open_ddl_tab(&mut self, title: String, db: String, target: DdlTarget, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session_id() else { return };
        // Reopening the same DDL shows the tab that is already there, reloaded.
        let existing = self
            .tabs()
            .iter()
            .find(|t| matches!(&t.kind, TabKind::Ddl(d) if d.target == target && d.db == db))
            .map(|t| t.id);
        let request = self.handle.load_ddl(session, &db, target.clone());
        if let Some(id) = existing {
            if let Some(Tab { kind: TabKind::Ddl(d), .. }) = self.tab_mut(id) {
                d.request = request;
                d.state = DdlState::Loading;
            }
            self.activate_tab(Some(id), window, cx);
            return;
        }
        self.add_tab(TabKind::Ddl(DdlTab { title, db, target, request, text: String::new(), state: DdlState::Loading }), cx);
    }

    pub(super) fn on_ddl(&mut self, request: RequestId, result: Result<String, String>, _window: &mut Window, cx: &mut Context<Self>) {
        let Screen::Connected(c) = &mut self.screen else { return };
        for t in &mut c.tabs {
            match &mut t.kind {
                TabKind::Ddl(d) if d.request == request => match &result {
                    Ok(text) => {
                        d.text = text.clone();
                        d.state = DdlState::Ready;
                    }
                    Err(e) => d.state = DdlState::Failed(e.clone()),
                },
                TabKind::Table(x) if x.ddl_request == Some(request) => {
                    x.ddl_request = None;
                    x.ddl = Some(result.clone());
                }
                _ => {}
            }
        }
        cx.notify();
    }

    /// Copy and Open in console, shared by the DDL tab and the DDL view of a table tab.
    pub(super) fn ddl_actions(&self, id: u64, text: String, ready: bool, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let (t1, t2) = (text.clone(), text);
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                ui::button(&p, ("ddl-copy", id as usize), Some("copy"), "Copy", Variant::Ghost, !ready)
                    .when(ready, |b| b.on_click(cx.listener(move |_, _, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(t1.clone()))))),
            )
            .child(
                ui::button(&p, ("ddl-console", id as usize), Some("term"), "Open in console", Variant::Outline, !ready)
                    .when(ready, |b| b.on_click(cx.listener(move |this, _, window, cx| this.open_console_tab(Some(t2.clone()), window, cx)))),
            )
    }

    pub(super) fn render_ddl_tab(&mut self, id: u64, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let Some(Tab { kind: TabKind::Ddl(d), .. }) = self.tab(id) else { return div() };
        let ready = matches!(d.state, DdlState::Ready);
        let failed = match &d.state {
            DdlState::Failed(e) => Some(e.clone()),
            _ => None,
        };
        let loading = matches!(d.state, DdlState::Loading);
        let text = d.text.clone();
        let toolbar = div()
            .h(px(42.))
            .flex_none()
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(6.))
            .border_b_1()
            .border_color(p.line)
            .child(div().font_weight(FontWeight::MEDIUM).child(d.title.clone()))
            .child(div().text_color(p.t3).child("definition, read-only"))
            .child(div().flex_1())
            .child(self.ddl_actions(id, text.clone(), ready, cx));
        let body: AnyElement = match failed {
            Some(e) => div().p_6().text_color(p.red).child(e).into_any_element(),
            None if loading => div().p_6().text_color(p.t3).child("Loading…").into_any_element(),
            None => ddl_body(&p, ("ddl-body", id as usize), &text),
        };
        div().size_full().flex().flex_col().child(toolbar).child(div().flex_1().min_h_0().child(body))
    }
}

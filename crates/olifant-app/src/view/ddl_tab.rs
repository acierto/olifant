//! DDL tabs: the definition of one object, read-only, with a way to move it into a console.

use super::tabs::TabKind;
use super::*;
use gpui_kit::component::input::{Editor, EditorState};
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
    pub editor: Entity<EditorState>,
    pub state: DdlState,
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
        let editor = cx.new(|cx| EditorState::new(window, cx).language("sql"));
        self.add_tab(TabKind::Ddl(DdlTab { title, db, target, request, editor, state: DdlState::Loading }), cx);
    }

    pub(super) fn on_ddl(&mut self, request: RequestId, result: Result<String, String>, window: &mut Window, cx: &mut Context<Self>) {
        let Screen::Connected(c) = &mut self.screen else { return };
        for t in &mut c.tabs {
            if let TabKind::Ddl(d) = &mut t.kind
                && d.request == request
            {
                match &result {
                    Ok(text) => {
                        let text = text.clone();
                        d.editor.update(cx, |s, cx| s.set_value(text, window, cx));
                        d.state = DdlState::Ready;
                    }
                    Err(e) => d.state = DdlState::Failed(e.clone()),
                }
            }
        }
        cx.notify();
    }

    pub(super) fn render_ddl_tab(&mut self, id: u64, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let Some(Tab { kind: TabKind::Ddl(d), .. }) = self.tab(id) else { return div() };
        let editor = d.editor.clone();
        let ready = matches!(d.state, DdlState::Ready);
        let failed = match &d.state {
            DdlState::Failed(e) => Some(e.clone()),
            _ => None,
        };
        let loading = matches!(d.state, DdlState::Loading);
        let subtitle = format!("{} · read-only", d.title);
        let (db, target, title) = (d.db.clone(), d.target.clone(), d.title.clone());
        let toolbar = div()
            .h(px(40.))
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(p.line)
            .child(Button::new(("ddl-console", id as usize)).primary().label("Open in console").disabled(!ready).on_click(cx.listener(
                move |this, _, window, cx| {
                    let text = match this.tab(id) {
                        Some(Tab { kind: TabKind::Ddl(d), .. }) => d.editor.read(cx).value().to_string(),
                        _ => return,
                    };
                    this.open_console_tab(Some(text), window, cx);
                },
            )))
            .child(Button::new(("ddl-copy", id as usize)).label("Copy").disabled(!ready).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(Tab { kind: TabKind::Ddl(d), .. }) = this.tab(id) {
                    let text = d.editor.read(cx).value().to_string();
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            })))
            .child(Button::new(("ddl-reload", id as usize)).label("Reload").on_click(cx.listener(move |this, _, window, cx| {
                this.open_ddl_tab(title.clone(), db.clone(), target.clone(), window, cx)
            })))
            .child(div().flex_1())
            .child(div().text_xs().text_color(p.t3).child(subtitle));
        let body: AnyElement = match failed {
            Some(e) => div().p_6().text_color(p.red).child(e).into_any_element(),
            None if loading => div().p_6().text_color(p.t3).child("Loading…").into_any_element(),
            None => div().size_full().child(Editor::new(&editor).h_full().readonly(true).bordered(false)).into_any_element(),
        };
        div().size_full().flex().flex_col().child(toolbar).child(div().flex_1().min_h_0().child(body))
    }
}

//! The search and commands palette (spec: "Search and commands palette"). Opens with ⌘K or the
//! title bar button; lists objects (fuzzy over what is loaded) and commands.

use super::ui;
use super::*;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use olifant_catalog::ObjectKind;

pub(crate) struct PaletteState {
    pub input: Entity<InputState>,
    pub hl: usize,
}

#[derive(Clone)]
enum Entry {
    Object { db: String, oid: u32, name: String, sub: String, kind: ObjectKind },
    Column { table_key: String, name: String, sub: String },
    Command { label: &'static str, keys: &'static str, cmd: Cmd },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cmd {
    NewConsole,
    Explain,
    Theme,
    Connections,
    Disconnect,
    SystemSchemas,
}

const COMMANDS: &[(&str, &str, Cmd)] = &[
    ("New console", "⌘T", Cmd::NewConsole),
    ("Explain current statement", "⌘E", Cmd::Explain),
    ("Switch theme", "⌘⇧L", Cmd::Theme),
    ("Connections", "⌘O", Cmd::Connections),
    ("Disconnect", "⌘⇧D", Cmd::Disconnect),
    ("Show or hide system schemas", "", Cmd::SystemSchemas),
];

impl AppView {
    pub(crate) fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.screen, Screen::Connected(_)) {
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search tables, columns and commands"));
        cx.subscribe_in(&input, window, |this, state, ev: &InputEvent, window, cx| match ev {
            InputEvent::Change => {
                let q = state.read(cx).value().to_string();
                this.run_quick_open(&q);
                if let Some(Overlay::Palette(pal)) = &mut this.overlay {
                    pal.hl = 0;
                }
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.palette_choose(None, window, cx),
            _ => {}
        })
        .detach();
        input.update(cx, |s, cx| s.focus(window, cx));
        self.quick_hits.clear();
        self.overlay = Some(Overlay::Palette(PaletteState { input, hl: 0 }));
        cx.notify();
    }

    /// Objects (fuzzy), loaded columns, then commands that match the query.
    fn palette_entries(&self, q: &str) -> (Vec<Entry>, Vec<Entry>) {
        let Screen::Connected(c) = &self.screen else { return (vec![], vec![]) };
        let q = q.trim();
        let mut objects: Vec<Entry> = vec![];
        if q.is_empty() {
            // A few recent objects: the table tabs that are open, newest first.
            for t in c.tabs.iter().rev() {
                if let TabKind::Table(x) = &t.kind {
                    objects.push(Entry::Object { db: x.db.clone(), oid: x.oid, name: x.table.clone(), sub: format!("{} · {}", x.schema, x.kind.label()), kind: x.kind });
                }
                if objects.len() >= 5 {
                    break;
                }
            }
        } else {
            for h in &self.quick_hits {
                let o = &h.object;
                objects.push(Entry::Object { db: c.tree.current_db().to_string(), oid: o.oid, name: o.display_name(), sub: format!("{} · {}", o.schema, o.kind.label()), kind: o.kind });
            }
            for (key, table, col) in c.tree.search_columns(q, 6) {
                objects.push(Entry::Column { table_key: key, name: col, sub: format!("{table} · column") });
            }
        }
        let ql = q.to_lowercase();
        let commands = COMMANDS
            .iter()
            .filter(|(l, _, cmd)| {
                (ql.is_empty() || l.to_lowercase().contains(&ql)) && !(*cmd == Cmd::SystemSchemas && !ql.is_empty() && !l.to_lowercase().contains(&ql))
            })
            .map(|(label, keys, cmd)| Entry::Command { label, keys, cmd: *cmd })
            .collect();
        (objects, commands)
    }

    pub(crate) fn palette_query_pub(&self, cx: &App) -> String {
        self.palette_query(cx)
    }

    fn palette_query(&self, cx: &App) -> String {
        match &self.overlay {
            Some(Overlay::Palette(p)) => p.input.read(cx).value().to_string(),
            _ => String::new(),
        }
    }

    pub(crate) fn palette_step(&mut self, down: bool, cx: &mut Context<Self>) {
        let q = self.palette_query(cx);
        let (o, c) = self.palette_entries(&q);
        let n = o.len() + c.len();
        if let Some(Overlay::Palette(p)) = &mut self.overlay
            && n > 0
        {
            p.hl = if down { (p.hl + 1) % n } else { (p.hl + n - 1) % n };
        }
        cx.notify();
    }

    pub(crate) fn palette_choose(&mut self, ix: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let q = self.palette_query(cx);
        let (mut all, commands) = self.palette_entries(&q);
        all.extend(commands);
        let hl = match &self.overlay {
            Some(Overlay::Palette(p)) => p.hl,
            _ => return,
        };
        let Some(entry) = all.get(ix.unwrap_or(hl)).cloned() else { return };
        self.overlay = None;
        window.focus(&self.focus, cx);
        match entry {
            Entry::Object { db, oid, kind, .. } => {
                let key = match &mut self.screen {
                    Screen::Connected(c) => {
                        c.tree.reveal_object(&db, oid);
                        c.tree.key_of_oid(&db, oid)
                    }
                    _ => None,
                };
                let _ = kind;
                if let Some(k) = key {
                    self.open_node(&k, false, window, cx);
                }
            }
            Entry::Column { table_key, .. } => {
                if let Screen::Connected(c) = &mut self.screen {
                    c.tree.reveal(&table_key);
                }
                self.open_node(&table_key, false, window, cx);
                self.set_table_view(&table_key, super::table_tab::TableView::Structure, cx);
            }
            Entry::Command { cmd, .. } => self.run_command(cmd, window, cx),
        }
        cx.notify();
    }

    pub(crate) fn run_command(&mut self, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        match cmd {
            Cmd::NewConsole => self.open_console_tab(None, window, cx),
            Cmd::Explain => {
                let id = match &self.screen {
                    Screen::Connected(c) => c.active_tab,
                    _ => None,
                };
                if let Some(id) = id {
                    self.explain_console(id, false, window, cx);
                }
            }
            Cmd::Theme => self.toggle_theme(window, cx),
            Cmd::Connections => self.open_connections_dialog(None, window, cx),
            Cmd::Disconnect => self.disconnect(cx),
            Cmd::SystemSchemas => {
                let reqs = match self.connected_mut() {
                    Some(c) => {
                        let on = !c.tree.show_system;
                        c.tree.set_show_system(on)
                    }
                    None => vec![],
                };
                self.dispatch(reqs);
            }
        }
        cx.notify();
    }

    pub(crate) fn render_palette(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.pal;
        let Some(Overlay::Palette(st)) = &self.overlay else { return div().into_any_element() };
        let input = st.input.clone();
        let hl = st.hl;
        let q = self.palette_query(cx);
        let (objects, commands) = self.palette_entries(&q);
        let empty = objects.is_empty() && commands.is_empty();
        let label = |t: &str| div().px(px(12.)).pt(px(8.)).pb(px(4.)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(p.t2).child(t.to_string());
        let mut list = div().flex().flex_col().pb(px(6.));
        let mut ix = 0usize;
        if !objects.is_empty() {
            list = list.child(label("OBJECTS").tracking_wider_hack());
            for e in objects {
                let on = ix == hl;
                let me = ix;
                let (icon, color, name, sub) = match &e {
                    Entry::Object { kind, name, sub, .. } => {
                        let (i, c) = match kind {
                            ObjectKind::Table | ObjectKind::PartitionedTable | ObjectKind::ForeignTable => ("table", p.c_table),
                            ObjectKind::View | ObjectKind::MaterializedView => ("view", p.c_view),
                            ObjectKind::Sequence => ("seq", p.c_seq),
                            ObjectKind::Function | ObjectKind::Procedure => ("fn", p.c_fn),
                            _ => ("type", p.c_type),
                        };
                        (i, c, name.clone(), sub.clone())
                    }
                    Entry::Column { name, sub, .. } => ("table", p.c_table, name.clone(), sub.clone()),
                    Entry::Command { .. } => continue,
                };
                list = list.child(self.palette_row(me, on, cx).child(crate::assets::icon(icon, 14.).text_color(color)).child(div().font_family(theme::MONO).text_size(px(12.5)).child(name)).child(div().flex_1()).child(div().text_size(px(11.)).text_color(p.t3).child(sub)));
                ix += 1;
            }
        }
        if !commands.is_empty() {
            list = list.child(label("COMMANDS"));
            for e in commands {
                let on = ix == hl;
                let Entry::Command { label: l, keys, .. } = e else { continue };
                list = list.child(
                    self.palette_row(ix, on, cx)
                        .child(crate::assets::icon("chev-r", 12.).text_color(p.accent))
                        .child(div().child(l))
                        .child(div().flex_1())
                        .when(!keys.is_empty(), |d| d.child(div().text_size(px(11.)).text_color(p.t3).child(ui::keys(keys)))),
                );
                ix += 1;
            }
        }
        if empty {
            list = list.child(div().px(px(12.)).py(px(14.)).text_color(p.t3).child("Nothing matches that search."));
        }
        let body = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(46.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .border_b_1()
                    .border_color(p.line)
                    .child(crate::assets::icon("search", 16.).text_color(p.t3))
                    .child(div().flex_1().text_size(px(14.)).child(Input::new(&input).appearance(false).cleanable(false)))
                    .child(ui::icon_button(&p, "pal-close", "x", None).on_click(cx.listener(|this, _, window, cx| this.close_overlay(window, cx)))),
            )
            .child(div().id("pal-list").max_h(px(420.)).overflow_y_scroll().restrict_scroll_to_axis().child(list));
        ui::dialog(&p, 580., body)
            .id("palette-scrim")
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.close_overlay(window, cx)))
            .into_any_element()
    }

    fn palette_row(&self, ix: usize, on: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.pal;
        div()
            .id(("pal-row", ix))
            .mx(px(6.))
            .h(px(30.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(6.))
            .cursor_pointer()
            .when(on, |d| d.bg(p.sel))
            .hover(|d| d.bg(p.sel))
            .on_click(cx.listener(move |this, _, window, cx| this.palette_choose(Some(ix), window, cx)))
    }
}

trait Tracking {
    fn tracking_wider_hack(self) -> Self;
}
impl Tracking for Div {
    /// GPUI has no letter-spacing; the 0.05em of the design is approximated by the caps themselves.
    fn tracking_wider_hack(self) -> Self {
        self
    }
}

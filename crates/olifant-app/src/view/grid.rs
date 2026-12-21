//! The results grid, shared by console results and table views. Rows are
//! virtualized: only visible rows become elements. Further pages are fetched
//! when the view nears the end of what is loaded.

use super::link::Grid;
use super::tabs::TabKind;
use super::*;
use gpui_kit::component::input::{Input, InputState};
use olifant_engine::Fetch;
use olifant_engine::value::Value;

pub(super) struct CellDraw {
    pub text: SharedString,
    pub null: bool,
    pub default: bool,
    pub numeric: bool,
    /// 0 plain, 1 number, 2 date or time: the design colours them differently.
    pub tone: u8,
    pub edited: bool,
    pub selected: bool,
    pub editor: Option<Entity<InputState>>,
}

pub(super) struct RowDraw {
    pub ix: usize,
    pub cells: Vec<CellDraw>,
    pub deleted: bool,
    pub inserted: bool,
}

const ROW_H: f32 = 28.0;

/// Colour class of a column type for the header label, as in the design.
fn type_tone(ty: &str) -> u8 {
    let t = ty.to_ascii_lowercase();
    if t.starts_with("int") || t.starts_with("float") || t.starts_with("numeric") || t == "serial" || t == "bigserial" || t == "oid" {
        1
    } else if t.starts_with("timestamp") || t.starts_with("date") || t.starts_with("time") || t.starts_with("interval") {
        2
    } else if t.starts_with("text") || t.starts_with("varchar") || t.starts_with("char") || t == "bpchar" || t == "name" {
        3
    } else {
        0
    }
}

impl AppView {
    fn grid_ref(&self, tab: u64, gix: usize) -> Option<&Grid> {
        match &self.tab(tab)?.kind {
            TabKind::Console(c) => c.link.grids.get(gix),
            TabKind::Table(t) => t.link.grids.get(gix),
            _ => None,
        }
    }

    pub(super) fn grid_mut(&mut self, tab: u64, gix: usize) -> Option<&mut Grid> {
        match &mut self.tab_mut(tab)?.kind {
            TabKind::Console(c) => c.link.grids.get_mut(gix),
            TabKind::Table(t) => t.link.grids.get_mut(gix),
            _ => None,
        }
    }

    fn grid_console(&self, tab: u64) -> Option<ConsoleId> {
        self.tab(tab)?.link()?.console
    }

    /// Total rows shown, including rows added in a table view and not yet submitted.
    fn grid_row_count(&self, tab: u64, gix: usize) -> usize {
        let loaded = self.grid_ref(tab, gix).map(|g| g.rows.len()).unwrap_or(0);
        match self.tab(tab).map(|t| &t.kind) {
            Some(TabKind::Table(t)) => loaded + t.changes.insert_count(),
            _ => loaded,
        }
    }

    pub(super) fn draw_rows(&mut self, tab: u64, gix: usize, range: std::ops::Range<usize>) -> Vec<RowDraw> {
        // Ask for the next page when the view gets near the end.
        let console = self.grid_console(tab);
        let need_more = self.grid_ref(tab, gix).is_some_and(|g| {
            !g.complete && !g.fetching && g.closed.is_none() && range.end + 40 >= g.rows.len() && !g.rows.is_empty()
        });
        if need_more
            && let (Some(c), Some(result)) = (console, self.grid_ref(tab, gix).map(|g| g.result))
        {
            if let Some(g) = self.grid_mut(tab, gix) {
                g.fetching = true;
            }
            self.handle.fetch(c, result, Fetch::Page);
        }

        let Some(g) = self.grid_ref(tab, gix) else { return vec![] };
        let table = match self.tab(tab).map(|t| &t.kind) {
            Some(TabKind::Table(t)) => Some(t),
            _ => None,
        };
        let editing = table.and_then(|t| t.edit.as_ref());
        let mut out = vec![];
        for ix in range {
            let loaded = ix < g.rows.len();
            let mut cells = Vec::with_capacity(g.columns.len());
            for col in 0..g.columns.len() {
                let selected = g.selected == Some((ix, col));
                let editor = editing.filter(|e| e.row == ix && e.col == col).map(|e| e.input.clone());
                let mut cell = CellDraw {
                    text: SharedString::default(),
                    null: false,
                    default: false,
                    numeric: false,
                    tone: 0,
                    edited: false,
                    selected,
                    editor,
                };
                if loaded {
                    let v = &g.rows[ix][col];
                    cell.numeric = v.is_numeric();
                    cell.tone = match v {
                        Value::Int(_) | Value::Float(_) | Value::Numeric(_) => 1,
                        Value::Date(_) | Value::Time(_) | Value::Timestamp(_) | Value::TimestampTz(_) => 2,
                        _ => 0,
                    };
                    match table.and_then(|t| t.changes.cell(ix as u64, col)) {
                        Some(olifant_edit::NewValue::Null) => {
                            cell.null = true;
                            cell.edited = true;
                        }
                        Some(olifant_edit::NewValue::Default) => {
                            cell.default = true;
                            cell.edited = true;
                        }
                        Some(olifant_edit::NewValue::Text(t)) => {
                            cell.text = one_line(t).into();
                            cell.edited = true;
                        }
                        None => match v.display() {
                            Some(t) => cell.text = one_line(&t).into(),
                            None => cell.null = true,
                        },
                    }
                } else if let Some(t) = table {
                    let new_row = ix - g.rows.len();
                    match t.changes.inserted_cell(new_row, col) {
                        Some(olifant_edit::NewValue::Null) => cell.null = true,
                        Some(olifant_edit::NewValue::Default) | None => cell.default = true,
                        Some(olifant_edit::NewValue::Text(s)) => cell.text = one_line(s).into(),
                    }
                    cell.edited = t.changes.inserted_cell(new_row, col).is_some();
                }
                cells.push(cell);
            }
            let deleted = loaded && table.is_some_and(|t| t.changes.is_deleted(ix as u64));
            out.push(RowDraw { ix, cells, deleted, inserted: !loaded });
        }
        out
    }

    pub(super) fn render_grid(&mut self, tab: u64, gix: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = self.pal;
        let Some(g) = self.grid_ref(tab, gix) else { return div().into_any_element() };
        let widths = g.widths.clone();
        let total_w = g.total_width();
        let scroll = g.scroll.clone();
        let headers: Vec<(String, String)> = g.columns.iter().map(|c| (c.name.clone(), c.type_name.clone())).collect();
        let n = self.grid_row_count(tab, gix);
        // A table tab sorts on the server; a console result sorts the rows loaded so far.
        let sortable = true;
        let server_sort = matches!(self.tab(tab).map(|t| &t.kind), Some(TabKind::Table(_)));
        let client_sort = self.grid_ref(tab, gix).and_then(|g| g.sort);
        let sort_marks: Vec<Option<bool>> = match self.tab(tab).map(|t| &t.kind) {
            Some(TabKind::Table(t)) => headers
                .iter()
                .map(|(name, _)| t.order.iter().find(|(c, _)| c == name).map(|(_, o)| *o == olifant_edit::Order::Asc))
                .collect(),
            _ => headers.iter().enumerate().map(|(i, _)| client_sort.filter(|(c, _)| *c == i).map(|(_, asc)| asc)).collect(),
        };

        let mut header = div().flex().h(px(ROW_H)).min_w(px(total_w)).w_full().flex_none().bg(p.panel).border_b_1().border_color(p.line);
        header = header.child(div().w(px(50.)).flex_none().border_r_1().border_color(p.line2));
        for (i, ((name, ty), w)) in headers.into_iter().zip(widths.iter().copied()).enumerate() {
            let mark = match sort_marks[i] {
                Some(true) => "↑",
                Some(false) => "↓",
                None => "",
            };
            header = header.child(
                div()
                    .id(("hdr", tab as usize * 4096 + i))
                    .relative()
                    .w(px(w))
                    .flex_none()
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_1()
                    .overflow_hidden()
                    .border_r_1()
                    .border_color(p.line)
                    .when(type_tone(&ty) == 1, |d| d.justify_end())
                    .when(sortable, |d| d.cursor_pointer().hover(|d| d.bg(p.line2)))
                    .child(div().font_weight(FontWeight::MEDIUM).whitespace_nowrap().child(name))
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_family(crate::theme::MONO)
                            .text_color(match type_tone(&ty) {
                                1 => p.c_num,
                                2 => p.c_date,
                                3 => p.green,
                                _ => p.t3,
                            })
                            .whitespace_nowrap()
                            .child(ty),
                    )
                    .when(!mark.is_empty(), |d| d.child(div().text_color(p.amber).font_weight(FontWeight::SEMIBOLD).child(mark)))
                    .when(sortable, |d| {
                        d.on_click(cx.listener(move |this, _, window, cx| {
                            if server_sort {
                                this.sort_by(tab, i, window, cx)
                            } else {
                                this.sort_loaded(tab, gix, i, cx)
                            }
                        }))
                    })
                    .child(self.col_handle(("hdr-grip", tab as usize * 4096 + i), Split::GridCol(tab, gix, i), w, false, cx)),
            );
        }

        header = header.child(div().flex_1().min_w_0());

        let list = uniform_list(
            ("grid", tab as usize * 64 + gix),
            n,
            cx.processor(move |this: &mut Self, range: std::ops::Range<usize>, _w, cx| {
                let p = this.pal;
                let widths = this.grid_ref(tab, gix).map(|g| g.widths.clone()).unwrap_or_default();
                let total_w = this.grid_ref(tab, gix).map(|g| g.total_width()).unwrap_or(0.0);
                this.draw_rows(tab, gix, range)
                    .into_iter()
                    .map(|row| {
                        let ix = row.ix;
                        let bg = if row.deleted {
                            p.bg
                        } else if row.inserted {
                            p.green_bg
                        } else {
                            p.bg
                        };
                        let mut r = div().id(("row", ix)).h(px(ROW_H)).min_w(px(total_w)).w_full().flex().flex_none().bg(bg).hover(|d| if row.deleted || row.inserted { d } else { d.bg(p.panel) }).border_b_1().border_color(p.line2).font_family(crate::theme::MONO).text_size(px(12.)).child(
                            div()
                                .w(px(50.))
                                .flex_none()
                                .px_2()
                                .border_r_1()
                                .border_color(p.line2)
                                .text_xs()
                                .text_color(p.t3)
                                .flex()
                                .items_center()
                                .justify_end()
                                .child(if row.inserted { "+".to_string() } else { (ix + 1).to_string() }),
                        );
                        for (col, (cell, w)) in row.cells.into_iter().zip(widths.iter().copied()).enumerate() {
                            let mut c = div()
                                .id(("cell", ix * 2048 + col))
                                .w(px(w))
                                .h_full()
                                .flex_none()
                                .px_2()
                                .flex()
                                .items_center()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .border_r_1()
                                .border_color(p.line2)
                                .when(cell.numeric, |d| d.justify_end())
                                .text_color(match cell.tone {
                                    1 => p.c_num,
                                    2 => p.c_date,
                                    _ => p.text,
                                })
                                .when(cell.edited && !row.deleted, |d| d.bg(p.amber_bg))
                                .when(cell.selected, |d| d.border_2().border_color(p.accent))
                                .when(row.deleted, |d| d.text_color(p.t3).line_through());
                            c = match &cell.editor {
                                Some(input) => c.child(div().w_full().child(Input::new(input))),
                                None if cell.null => c.child(div().text_color(p.t3).italic().child("NULL")),
                                None if cell.default => c.child(div().text_color(p.t3).italic().child("default")),
                                None if cell.tone == 2 => {
                                    let (main, tail) = dim_split(&cell.text);
                                    c.child(div().flex().child(main).child(div().text_color(p.t3).child(tail)))
                                }
                                None => c.child(cell.text.clone()),
                            };
                            c = c.on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                                this.grid_click(tab, gix, ix, col, ev.click_count(), window, cx)
                            }));
                            r = r.child(c);
                        }
                        r.child(div().flex_1().min_w_0())
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&scroll)
        .flex_1()
        .min_h_0();
        let mut list = list;
        list.style().restrict_scroll_to_axis = Some(true);

        let focus = self.grid_focus.clone();
        div()
            .id(("grid-box", tab as usize * 64 + gix))
            .size_full()
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .track_focus(&focus)
            .child(div().h_full().min_w(px(total_w)).w_full().flex().flex_col().child(header).child(list))
            .into_any_element()
    }

    /// Sort a console result by a column: ascending, then descending, then ascending again.
    pub(super) fn sort_loaded(&mut self, tab: u64, gix: usize, col: usize, cx: &mut Context<Self>) {
        if let Some(g) = self.grid_mut(tab, gix) {
            g.sort = match g.sort {
                Some((c, true)) if c == col => Some((col, false)),
                _ => Some((col, true)),
            };
            g.apply_sort();
        }
        cx.notify();
    }

    pub(super) fn grid_click(&mut self, tab: u64, gix: usize, row: usize, col: usize, clicks: usize, window: &mut Window, cx: &mut Context<Self>) {
        // A click inside the cell being edited belongs to its input.
        if let Some(TabKind::Table(t)) = self.tab(tab).map(|t| &t.kind)
            && t.edit.as_ref().is_some_and(|e| e.row == row && e.col == col)
        {
            return;
        }
        // Finish an open cell edit before moving on.
        if self.has_open_edit(tab) {
            self.commit_cell_edit(tab, window, cx);
        }
        let was_selected = self.grid_ref(tab, gix).is_some_and(|g| g.selected == Some((row, col)));
        if let Some(g) = self.grid_mut(tab, gix) {
            g.selected = Some((row, col));
        }
        window.focus(&self.grid_focus, cx);
        if clicks >= 2 || was_selected {
            self.begin_cell_edit(tab, gix, row, col, window, cx);
        }
        cx.notify();
    }

    /// Arrow keys, copy and the table shortcuts while the grid has focus.
    pub(super) fn grid_key(&mut self, tab: u64, gix: usize, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let m = ev.keystroke.modifiers;
        let key = ev.keystroke.key.as_str();
        let rows = self.grid_row_count(tab, gix);
        let Some(g) = self.grid_ref(tab, gix) else { return false };
        let cols = g.columns.len();
        let sel = g.selected;
        if m.secondary(cx) && key == "c" {
            if let Some((r, c)) = sel
                && let Some(text) = self.cell_text(tab, gix, r, c)
            {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            return true;
        }
        let (mut r, mut c) = sel.unwrap_or((0, 0));
        match key {
            "down" => r = (r + 1).min(rows.saturating_sub(1)),
            "up" => r = r.saturating_sub(1),
            "right" | "tab" => c = (c + 1).min(cols.saturating_sub(1)),
            "left" => c = c.saturating_sub(1),
            "pagedown" => r = (r + 20).min(rows.saturating_sub(1)),
            "pageup" => r = r.saturating_sub(20),
            "home" => c = 0,
            "end" => c = cols.saturating_sub(1),
            "enter" | "f2" => {
                if sel.is_some() {
                    self.begin_cell_edit(tab, gix, r, c, window, cx);
                }
                return true;
            }
            "delete" | "backspace" => return self.table_delete_key(tab, gix, sel, cx),
            _ => return false,
        }
        if rows == 0 || cols == 0 {
            return true;
        }
        if let Some(g) = self.grid_mut(tab, gix) {
            g.selected = Some((r, c));
            g.scroll.scroll_to_item(r, ScrollStrategy::Nearest);
        }
        cx.notify();
        true
    }

    /// The text of a cell as it would be copied: the pending value if there is one.
    pub(super) fn cell_text(&self, tab: u64, gix: usize, row: usize, col: usize) -> Option<String> {
        let g = self.grid_ref(tab, gix)?;
        if let Some(TabKind::Table(t)) = self.tab(tab).map(|t| &t.kind) {
            if row < g.rows.len() {
                match t.changes.cell(row as u64, col) {
                    Some(olifant_edit::NewValue::Text(s)) => return Some(s.clone()),
                    Some(_) => return None,
                    None => {}
                }
            } else {
                return match t.changes.inserted_cell(row - g.rows.len(), col) {
                    Some(olifant_edit::NewValue::Text(s)) => Some(s.clone()),
                    _ => None,
                };
            }
        }
        g.rows.get(row)?.get(col)?.display()
    }

    /// A strip below the grid with the full value of the selected cell.
    pub(super) fn render_value_viewer(&self, tab: u64, gix: usize, cx: &mut Context<Self>) -> Option<Div> {
        let p = self.pal;
        let g = self.grid_ref(tab, gix)?;
        let (r, c) = g.selected?;
        let col = g.columns.get(c)?;
        let value = g.rows.get(r).and_then(|row| row.get(c));
        let text = match value {
            Some(Value::Json(s)) => serde_json::from_str::<serde_json::Value>(s)
                .ok()
                .and_then(|v| serde_json::to_string_pretty(&v).ok())
                .unwrap_or_else(|| s.clone()),
            Some(v) => v.display().unwrap_or_else(|| "NULL".into()),
            None => self.cell_text(tab, gix, r, c).unwrap_or_default(),
        };
        // Short single-line values are visible in the cell already.
        if !text.contains('\n') && text.chars().count() < 80 {
            return Some(
                div()
                    .h(px(24.))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_t_1()
                    .border_color(p.line)
                    .bg(p.panel)
                    .text_xs()
                    .text_color(p.t3)
                    .child(format!("row {} · {} ({})", r + 1, col.name, col.type_name)),
            );
        }
        let copy = text.clone();
        Some(
            div()
                .max_h(px(160.))
                .flex()
                .flex_col()
                .border_t_1()
                .border_color(p.line)
                .bg(p.panel)
                .child(
                    div()
                        .px_3()
                        .py_1()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .text_color(p.t3)
                        .child(div().flex_1().child(format!("row {} · {} ({})", r + 1, col.name, col.type_name)))
                        .child(self.gbtn("copy-cell", None, "Copy", GBtn::Outline, false).on_click(cx.listener(move |_, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                        }))),
                )
                .child(
                    div()
                        .id("value-text")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll().restrict_scroll_to_axis()
                        .px_3()
                        .pb_2()
                        .font_family(crate::theme::MONO)
                        .text_xs()
                        .child(text),
                ),
        )
    }
}

/// A timestamp split into the part shown normally and the fraction and zone shown dimmed.
pub fn dim_split(s: &str) -> (String, String) {
    let cut = s.find('.').or_else(|| s.rfind(['+', 'Z']).filter(|&i| i > 10));
    match cut {
        Some(i) if s.len() > 10 => (s[..i].to_string(), s[i..].to_string()),
        _ => (s.to_string(), String::new()),
    }
}

/// Newlines would break a single-line cell.
pub(super) fn one_line(s: &str) -> String {
    let mut out: String = s.chars().take(400).map(|c| if c == '\n' || c == '\r' || c == '\t' { ' ' } else { c }).collect();
    if s.chars().count() > 400 {
        out.push('…');
    }
    out
}

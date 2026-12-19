//! Plan tabs: an EXPLAIN result as a tree table with a node detail panel.

use super::tabs::TabKind;
use super::*;
use olifant_plan::{Node, Plan};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PlanView {
    Tree,
    Text,
    Json,
}

pub(super) struct PlanTab {
    pub title: String,
    pub sql: String,
    pub plan: Plan,
    pub json: String,
    pub text: String,
    pub view: PlanView,
    /// Node id of the selection.
    pub selected: usize,
}

impl PlanTab {
    pub fn new(sql: &str, analyze: bool, json: &str) -> Result<PlanTab, String> {
        let plan = olifant_plan::parse(json).map_err(|e| e.to_string())?;
        let pretty = serde_json::from_str::<serde_json::Value>(json)
            .ok()
            .and_then(|v| serde_json::to_string_pretty(&v).ok())
            .unwrap_or_else(|| json.to_string());
        let first = sql.lines().next().unwrap_or("").chars().take(28).collect::<String>();
        let text = render_text(&plan);
        Ok(PlanTab {
            title: format!("{} · {first}", if analyze { "Analyze" } else { "Explain" }),
            sql: sql.to_string(),
            selected: plan.root.id,
            plan,
            json: pretty,
            text,
            view: PlanView::Tree,
        })
    }
}

fn ms(v: f64) -> String {
    if v >= 100.0 {
        format!("{v:.0} ms")
    } else if v >= 1.0 {
        format!("{v:.1} ms")
    } else {
        format!("{v:.3} ms")
    }
}

fn count(v: f64) -> String {
    if v >= 1e9 {
        format!("{:.1}B", v / 1e9)
    } else if v >= 1e6 {
        format!("{:.1}M", v / 1e6)
    } else if v >= 1e4 {
        format!("{:.1}k", v / 1e3)
    } else {
        format!("{v:.0}")
    }
}

fn node_title(n: &Node) -> String {
    let mut s = n.node_type.clone();
    if let Some(i) = &n.index_name {
        s.push_str(&format!(" using {i}"));
    }
    if let Some(r) = &n.relation {
        s.push_str(&format!(" on {r}"));
        if let Some(a) = &n.alias
            && a != r
        {
            s.push_str(&format!(" {a}"));
        }
    }
    s
}

/// The plan as indented text, one line per node, in the spirit of `EXPLAIN` text output.
fn render_text(plan: &Plan) -> String {
    let mut out = String::new();
    for (depth, n) in plan.flatten() {
        let pad = "      ".repeat(depth.saturating_sub(1));
        let arrow = if depth == 0 { "" } else { "->  " };
        let indent = if depth == 0 { String::new() } else { format!("{pad}  ") };
        out.push_str(&format!("{indent}{arrow}{}  (cost={:.2}..{:.2} rows={:.0})", node_title(n), n.startup_cost, n.total_cost, n.plan_rows));
        if let (Some(t), Some(r), Some(l)) = (n.actual_total_time, n.actual_rows, n.loops) {
            out.push_str(&format!(" (actual time={t:.3} rows={r:.0} loops={l:.0})"));
        }
        out.push('\n');
        for w in &n.warnings {
            out.push_str(&format!("{indent}    ! {}\n", w.describe()));
        }
    }
    if let Some(p) = plan.planning_ms {
        out.push_str(&format!("Planning Time: {p:.3} ms\n"));
    }
    if let Some(e) = plan.execution_ms {
        out.push_str(&format!("Execution Time: {e:.3} ms\n"));
    }
    out
}

impl AppView {
    fn plan_mut(&mut self, id: u64) -> Option<&mut PlanTab> {
        match &mut self.tab_mut(id)?.kind {
            TabKind::Plan(p) => Some(p),
            _ => None,
        }
    }

    pub(super) fn render_plan_tab(&mut self, id: u64, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let Some(Tab { kind: TabKind::Plan(plan_tab), .. }) = self.tab(id) else { return div() };
        let view = plan_tab.view;
        let analyzed = plan_tab.plan.analyzed;
        let sql = plan_tab.sql.clone();
        let nodes = plan_tab.plan.node_count;
        let planning = plan_tab.plan.planning_ms.map(ms);
        let execution = plan_tab.plan.execution_ms.map(ms);
        let mut warnings: Vec<String> = vec![];
        for (_, n) in plan_tab.plan.flatten() {
            for w in &n.warnings {
                warnings.push(w.describe());
            }
        }

        // Stat strip: execution, planning, nodes, each with a coloured bar, as in the design.
        let stat = |value: String, label: &str, color: Rgba| {
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .pl(px(10.))
                .pr(px(18.))
                .border_l_2()
                .border_color(color)
                .child(div().text_size(px(17.)).font_weight(FontWeight::SEMIBOLD).child(value))
                .child(div().text_size(px(12.)).text_color(p.t2).child(label.to_string()))
        };
        let mut strip = div().flex_none().px(px(12.)).py(px(10.)).flex().items_center().gap(px(4.)).border_b_1().border_color(p.line2);
        if analyzed {
            strip = strip.child(stat(execution.unwrap_or_else(|| "—".into()), "Execution", p.c_fn));
        }
        strip = strip
            .child(stat(planning.unwrap_or_else(|| "—".into()), "Planning", p.c_view))
            .child(stat(nodes.to_string(), "Nodes", p.c_table));
        strip = if let Some(first) = warnings.first().cloned() {
            let more = warnings.len() - 1;
            strip.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .ml(px(12.))
                    .h(px(36.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(6.))
                    .bg(p.amber_bg)
                    .text_color(p.amber)
                    .child(crate::assets::icon("warn", 14.).text_color(p.amber))
                    .child(div().overflow_hidden().whitespace_nowrap().child(if more > 0 { format!("{first} (+{more} more)") } else { first })),
            )
        } else if !analyzed {
            strip.child(div().ml(px(12.)).text_color(p.t3).child("Estimate only: the statement was not run."))
        } else {
            strip
        };

        let toolbar = div()
            .h(px(40.))
            .flex_none()
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                self.seg_box()
                    .child(self.seg_item(("pv-tree", id as usize), "Tree", view == PlanView::Tree).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(t) = this.plan_mut(id) {
                            t.view = PlanView::Tree;
                        }
                        cx.notify();
                    })))
                    .child(self.seg_item(("pv-text", id as usize), "Text", view == PlanView::Text).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(t) = this.plan_mut(id) {
                            t.view = PlanView::Text;
                        }
                        cx.notify();
                    })))
                    .child(self.seg_item(("pv-json", id as usize), "JSON", view == PlanView::Json).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(t) = this.plan_mut(id) {
                            t.view = PlanView::Json;
                        }
                        cx.notify();
                    }))),
            )
            .child(div().flex_1())
            .child(self.gbtn(("plan-copy", id as usize), Some("copy"), "Copy", GBtn::Ghost, false).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(Tab { kind: TabKind::Plan(t), .. }) = this.tab(id) {
                    let s = match t.view {
                        PlanView::Json => t.json.clone(),
                        _ => t.text.clone(),
                    };
                    cx.write_to_clipboard(ClipboardItem::new_string(s));
                }
            })))
            .child(self.gbtn(("plan-sql", id as usize), Some("term"), "Open SQL", GBtn::Ghost, false).on_click(cx.listener(move |this, _, window, cx| {
                this.open_console_tab(Some(sql.clone()), window, cx)
            })));

        let body: AnyElement = match view {
            PlanView::Tree => self.render_plan_tree(id, cx).into_any_element(),
            PlanView::Text | PlanView::Json => {
                let text = match self.tab(id) {
                    Some(Tab { kind: TabKind::Plan(t), .. }) => if view == PlanView::Json { t.json.clone() } else { t.text.clone() },
                    _ => String::new(),
                };
                div()
                    .id(("plan-raw", id as usize))
                    .size_full()
                    .overflow_scroll()
                    .p_3()
                    .font_family(crate::theme::MONO)
                    .text_xs()
                    .children(text.lines().map(|l| div().whitespace_nowrap().child(l.to_string()).into_any_element()).collect::<Vec<_>>())
                    .into_any_element()
            }
        };
        div().size_full().flex().flex_col().child(strip).child(toolbar).child(div().flex_1().min_h_0().child(body))
    }

    fn render_plan_tree(&mut self, id: u64, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let Some(Tab { kind: TabKind::Plan(t), .. }) = self.tab(id) else { return div() };
        let analyzed = t.plan.analyzed;
        let selected = t.selected;
        let rows: Vec<(usize, Node)> = t.plan.flatten().into_iter().map(|(d, n)| (d, Node { children: vec![], ..n.clone() })).collect();
        let detail_node = rows.iter().find(|(_, n)| n.id == selected).map(|(_, n)| n.clone());

        // Node colours as in the design: scans green, joins violet, sorts and aggregates blue, hashes orange.
        let node_color = |t: &str| -> Rgba {
            if t.contains("Scan") {
                p.c_fn
            } else if t.contains("Join") || t.contains("Nested Loop") || t.contains("Merge") {
                p.c_view
            } else if t.contains("Hash") && !t.contains("Aggregate") {
                p.c_seq
            } else {
                p.c_table
            }
        };
        let head = |label: &str, w: Option<f32>, right: bool| {
            let d = div().px(px(12.)).flex().items_center().text_color(p.t2).font_weight(FontWeight::MEDIUM).child(label.to_string());
            let d = if right { d.justify_end() } else { d };
            match w {
                Some(w) => d.w(px(w)).flex_none(),
                None => d.flex_1(),
            }
        };
        let mut table = div()
            .id(("plan-table", id as usize))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(28.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .bg(p.panel)
                    .border_b_1()
                    .border_color(p.line)
                    .child(head("Node", None, false))
                    .when(analyzed, |d| d.child(head("Self time", Some(110.), true)).child(head("Share of run", Some(220.), false)))
                    .child(head(if analyzed { "Rows" } else { "Rows (est.)" }, Some(100.), true))
                    .when(analyzed, |d| d.child(head("Estimated", Some(100.), true))),
            );
        for (depth, n) in rows {
            let nid = n.id;
            let is_sel = nid == selected;
            let share = n.share.unwrap_or(0.0).clamp(0.0, 1.0);
            let off = n.estimate_factor.is_some_and(|f| f >= olifant_plan::ESTIMATE_FACTOR_LIMIT);
            let color = node_color(&n.node_type);
            table = table.child(
                div()
                    .id(("plan-row", id as usize * 4096 + nid))
                    .h(px(28.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .cursor_pointer()
                    .when(is_sel, |d| d.bg(p.sel))
                    .hover(|d| d.bg(p.panel))
                    .border_b_1()
                    .border_color(p.line2)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .pl(px(12. + 14. * depth as f32))
                            .pr_2()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(div().size(px(8.)).flex_none().rounded(px(2.)).bg(color))
                            .child(div().font_weight(if is_sel { FontWeight::MEDIUM } else { FontWeight::NORMAL }).child(node_title(&n))),
                    )
                    .when(analyzed, |d| {
                        d.child(
                            div().w(px(110.)).flex_none().px(px(12.)).flex().justify_end().font_family(crate::theme::MONO).text_size(px(12.)).child(
                                n.self_ms.map(ms).unwrap_or_else(|| "—".into()),
                            ),
                        )
                        .child(
                            div()
                                .w(px(220.))
                                .flex_none()
                                .px(px(12.))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div().flex_1().h(px(6.)).rounded(px(3.)).bg(p.raised).child(
                                        div().h_full().rounded(px(3.)).w(relative(share as f32)).bg(if share > 0.25 { p.c_seq } else { p.accent }),
                                    ),
                                )
                                .child(div().w(px(34.)).text_size(px(12.)).text_color(p.t2).child(format!("{:.0}%", share * 100.0))),
                        )
                    })
                    .child(
                        div().w(px(100.)).flex_none().px(px(12.)).flex().justify_end().font_family(crate::theme::MONO).text_size(px(12.)).child(
                            n.actual_rows.map(count).unwrap_or_else(|| count(n.plan_rows)),
                        ),
                    )
                    .when(analyzed, |d| {
                        d.child(
                            div()
                                .w(px(100.))
                                .flex_none()
                                .px(px(12.))
                                .flex()
                                .justify_end()
                                .font_family(crate::theme::MONO)
                                .text_size(px(12.))
                                .text_color(if off { p.amber } else { p.t2 })
                                .child(count(n.plan_rows)),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(t) = this.plan_mut(id) {
                            t.selected = nid;
                        }
                        cx.notify();
                    })),
            );
        }

        let plan_w = self.plan_w;
        let mut detail = div()
            .id(("plan-detail", id as usize))
            .w(px(plan_w))
            .h_full()
            .flex_none()
            .overflow_y_scroll()
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(6.));
        match detail_node {
            Some(n) => {
                detail = detail.child(div().font_family(crate::theme::MONO).font_weight(FontWeight::SEMIBOLD).child(node_title(&n)));
                for w in &n.warnings {
                    detail = detail.child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .text_color(p.amber)
                            .child(crate::assets::icon("warn", 13.).text_color(p.amber))
                            .child(div().flex_1().min_w_0().child(w.describe())),
                    );
                }
                detail = detail.child(div().text_xs().text_color(p.t3).child(format!(
                    "cost {:.2}..{:.2} · estimated rows {}",
                    n.startup_cost,
                    n.total_cost,
                    count(n.plan_rows)
                )));
                if let Some(l) = n.loops {
                    detail = detail.child(detail_row(p, "Loops", count(l)));
                }
                if let (Some(h), Some(r)) = (n.buffers_hit, n.buffers_read) {
                    detail = detail.child(detail_row(p, "Buffers hit / read", format!("{} / {}", count(h), count(r))));
                }
                for (k, v) in &n.properties {
                    detail = detail.child(detail_row(p, k, v.clone()));
                }
            }
            None => detail = detail.child(div().text_color(p.t3).child("Select a node to see all its properties.")),
        }
        div()
            .size_full()
            .flex()
            .child(table)
            .child(self.splitter("split-plan", Split::PlanDetail, true, cx))
            .child(detail)
    }
}

fn detail_row(p: Palette, k: &str, v: String) -> Div {
    div()
        .flex()
        .gap(px(12.))
        .text_size(px(12.))
        .child(div().w(px(110.)).flex_none().text_color(p.t2).child(k.to_string()))
        .child(div().flex_1().min_w_0().font_family(crate::theme::MONO).child(v))
}

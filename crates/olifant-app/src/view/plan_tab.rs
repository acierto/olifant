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
        let warnings = plan_tab.plan.warning_count();
        let summary = format!(
            "{}{}{} nodes{}",
            plan_tab.plan.planning_ms.map(|v| format!("planning {} · ", ms(v))).unwrap_or_default(),
            plan_tab.plan.execution_ms.map(|v| format!("execution {} · ", ms(v))).unwrap_or_default(),
            plan_tab.plan.node_count,
            if warnings > 0 { format!(" · {warnings} warning{}", if warnings == 1 { "" } else { "s" }) } else { String::new() }
        );
        let sql = plan_tab.sql.clone();

        let toolbar = div()
            .h(px(40.))
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(p.line)
            .child(self.chip(("pv-tree", id as usize), "Tree", view == PlanView::Tree).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(t) = this.plan_mut(id) {
                    t.view = PlanView::Tree;
                }
                cx.notify();
            })))
            .child(self.chip(("pv-text", id as usize), "Text", view == PlanView::Text).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(t) = this.plan_mut(id) {
                    t.view = PlanView::Text;
                }
                cx.notify();
            })))
            .child(self.chip(("pv-json", id as usize), "JSON", view == PlanView::Json).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(t) = this.plan_mut(id) {
                    t.view = PlanView::Json;
                }
                cx.notify();
            })))
            .child(div().w(px(1.)).h(px(20.)).bg(p.line))
            .child(Button::new(("plan-copy", id as usize)).label("Copy").on_click(cx.listener(move |this, _, _, cx| {
                if let Some(Tab { kind: TabKind::Plan(t), .. }) = this.tab(id) {
                    let s = match t.view {
                        PlanView::Json => t.json.clone(),
                        _ => t.text.clone(),
                    };
                    cx.write_to_clipboard(ClipboardItem::new_string(s));
                }
            })))
            .child(Button::new(("plan-sql", id as usize)).label("Open SQL in console").on_click(cx.listener(move |this, _, window, cx| {
                this.open_console_tab(Some(sql.clone()), window, cx)
            })))
            .child(div().flex_1())
            .child(div().text_xs().text_color(p.t3).child(if analyzed { format!("analyzed · {summary}") } else { format!("estimate only, the statement was not run · {summary}") }));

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
                    .font_family("Menlo")
                    .text_xs()
                    .children(text.lines().map(|l| div().whitespace_nowrap().child(l.to_string()).into_any_element()).collect::<Vec<_>>())
                    .into_any_element()
            }
        };
        div().size_full().flex().flex_col().child(toolbar).child(div().flex_1().min_h_0().child(body))
    }

    fn render_plan_tree(&mut self, id: u64, cx: &mut Context<Self>) -> Div {
        let p = self.pal;
        let Some(Tab { kind: TabKind::Plan(t), .. }) = self.tab(id) else { return div() };
        let analyzed = t.plan.analyzed;
        let selected = t.selected;
        let rows: Vec<(usize, Node)> = t.plan.flatten().into_iter().map(|(d, n)| (d, Node { children: vec![], ..n.clone() })).collect();
        let detail_node = rows.iter().find(|(_, n)| n.id == selected).map(|(_, n)| n.clone());

        let head = |label: &str, w: Option<f32>| {
            let d = div().px_2().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p.t2).child(label.to_string());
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
                    .h(px(26.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .bg(p.raised)
                    .border_b_1()
                    .border_color(p.line)
                    .child(head("Node", None))
                    .when(analyzed, |d| d.child(head("Self time", Some(80.))).child(head("Share", Some(130.))))
                    .child(head("Rows actual / est.", Some(150.)))
                    .child(head("Loops", Some(60.)))
                    .child(head("Buffers hit / read", Some(130.)))
                    .child(head("", Some(28.))),
            );
        for (depth, n) in rows {
            let nid = n.id;
            let is_sel = nid == selected;
            let warn = !n.warnings.is_empty();
            let share = n.share.unwrap_or(0.0).clamp(0.0, 1.0);
            let est = n.estimate_factor;
            let rows_text = match n.actual_rows {
                Some(a) => format!("{} / {}{}", count(a), count(n.plan_rows), est.filter(|f| *f >= olifant_plan::ESTIMATE_FACTOR_LIMIT).map(|f| format!("  ×{f:.0}")).unwrap_or_default()),
                None => format!("— / {}", count(n.plan_rows)),
            };
            let buffers = match (n.buffers_hit, n.buffers_read) {
                (None, None) => "—".to_string(),
                (h, r) => format!("{} / {}", count(h.unwrap_or(0.0)), count(r.unwrap_or(0.0))),
            };
            table = table.child(
                div()
                    .id(("plan-row", id as usize * 4096 + nid))
                    .h(px(26.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .cursor_pointer()
                    .when(is_sel, |d| d.bg(p.sel))
                    .hover(|d| d.bg(p.raised))
                    .border_b_1()
                    .border_color(p.line2)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .pl(px(8. + 18. * depth as f32))
                            .pr_2()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(node_title(&n))),
                    )
                    .when(analyzed, |d| {
                        d.child(div().w(px(80.)).flex_none().px_2().child(n.self_ms.map(ms).unwrap_or_else(|| "—".into()))).child(
                            div().w(px(130.)).flex_none().px_2().flex().items_center().gap_2().child(
                                div().flex_1().h(px(8.)).rounded_sm().bg(p.line2).child(
                                    div().h_full().rounded_sm().w(relative(share as f32)).bg(if share > 0.5 { p.red } else if share > 0.2 { p.amber } else { p.accent }),
                                ),
                            )
                            .child(div().text_xs().text_color(p.t3).child(format!("{:.0}%", share * 100.0))),
                        )
                    })
                    .child(div().w(px(150.)).flex_none().px_2().child(rows_text))
                    .child(div().w(px(60.)).flex_none().px_2().child(n.loops.map(count).unwrap_or_else(|| "—".into())))
                    .child(div().w(px(130.)).flex_none().px_2().child(buffers))
                    .child(div().w(px(28.)).flex_none().text_color(p.amber).child(if warn { "⚠" } else { "" }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(t) = this.plan_mut(id) {
                            t.selected = nid;
                        }
                        cx.notify();
                    })),
            );
        }

        let plan_h = self.plan_h;
        let mut detail = div().id(("plan-detail", id as usize)).h(px(plan_h)).flex_none().overflow_y_scroll().bg(p.panel).p_3().flex().flex_col().gap_1();
        match detail_node {
            Some(n) => {
                detail = detail.child(div().font_weight(FontWeight::SEMIBOLD).child(node_title(&n)));
                for w in &n.warnings {
                    detail = detail.child(div().text_color(p.amber).child(format!("⚠ {}", w.describe())));
                }
                detail = detail.child(div().text_xs().text_color(p.t3).child(format!(
                    "cost {:.2}..{:.2} · estimated rows {}",
                    n.startup_cost,
                    n.total_cost,
                    count(n.plan_rows)
                )));
                for (k, v) in &n.properties {
                    detail = detail.child(
                        div()
                            .flex()
                            .gap_3()
                            .text_xs()
                            .child(div().w(px(200.)).flex_none().text_color(p.t3).child(k.clone()))
                            .child(div().font_family("Menlo").child(v.clone())),
                    );
                }
            }
            None => detail = detail.child(div().text_color(p.t3).child("Select a node to see all its properties.")),
        }
        div().size_full().flex().flex_col().child(table).child(self.splitter("split-plan", Split::PlanDetail, false, cx)).child(detail)
    }
}

//! Shared components of the redesign (`docs/design/ui-implementation-spec.md`, "Shared components").
//! Every screen is assembled from these; they take the palette and return plain GPUI elements.

use crate::theme::Palette;
use gpui_kit::prelude::*;
use gpui_kit::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    Ghost,
    Outline,
    Primary,
    /// Only the confirm button of a Drop dialog.
    Danger,
}

/// A 28 px button: 6 px radius, 9 px side padding, 6 px gap between a 14 px icon and the label.
pub fn button(p: &Palette, id: impl Into<ElementId>, icon: Option<&str>, label: &str, v: Variant, disabled: bool) -> Stateful<Div> {
    let filled = matches!(v, Variant::Primary | Variant::Danger);
    let fill = if v == Variant::Danger { p.red } else { p.accent };
    let icon_color = if filled { p.accent_fg } else { p.t2 };
    div()
        .id(id)
        .h(px(28.))
        .px(px(9.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(if v == Variant::Outline { p.line } else { rgba(0x00000000) })
        .text_color(match v {
            Variant::Outline => p.text,
            Variant::Ghost => p.t2,
            _ => p.accent_fg,
        })
        .when(filled, |d| d.bg(fill).font_weight(FontWeight::SEMIBOLD))
        .when(disabled, |d| d.opacity(0.45).cursor_not_allowed())
        .when(!disabled, |d| {
            d.cursor_pointer().hover(|d| if filled { d } else { d.bg(p.raised).text_color(p.text) })
        })
        .when_some(icon, |d, name| d.child(crate::assets::icon(name, 14.).text_color(icon_color)))
        .when(!label.is_empty(), |d| d.child(label.to_string()))
}

/// A 28 by 28 ghost icon button.
pub fn icon_button(p: &Palette, id: impl Into<ElementId>, icon: &str, color: Option<Rgba>) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(28.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .cursor_pointer()
        .hover(|d| d.bg(p.raised))
        .child(crate::assets::icon(icon, 14.).text_color(color.unwrap_or(p.t2)))
}

/// A 22 px fully rounded pill.
pub fn pill(p: &Palette, text: &str, fg: Rgba, bg: Rgba) -> Div {
    let _ = p;
    div()
        .h(px(22.))
        .px(px(9.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(5.))
        .rounded_full()
        .bg(bg)
        .text_color(fg)
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .child(text.to_string())
}

pub fn pill_neutral(p: &Palette, text: &str) -> Div {
    pill(p, text, p.t2, p.raised)
}

pub fn pill_amber(p: &Palette, text: &str) -> Div {
    pill(p, text, p.amber, p.amber_bg)
}

/// A 36 px square badge, 9 px radius, 16% of its colour over bg, with an 18 px icon.
pub fn badge(p: &Palette, icon: &str, color: Rgba) -> Div {
    let mut tint = color;
    tint.a = 0.16;
    let _ = p;
    div()
        .size(px(36.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(9.))
        .bg(tint)
        .child(crate::assets::icon(icon, 18.).text_color(color))
}

/// A 6 px bar, 3 px radius, raised track, accent fill. `frac` is 0..=1.
pub fn bar(p: &Palette, frac: f32, width: f32, fill: Option<Rgba>) -> Div {
    div().w(px(width)).h(px(6.)).flex_none().rounded(px(3.)).bg(p.raised).child(
        div().h_full().w(px(width * frac.clamp(0., 1.))).rounded(px(3.)).bg(fill.unwrap_or(p.accent)),
    )
}

/// A card: bg fill, 1 px line border, 10 px radius.
pub fn card(p: &Palette) -> Div {
    div().bg(p.bg).border_1().border_color(p.line).rounded(px(10.)).overflow_hidden()
}

/// A tile: a card with a 3 px coloured top edge, label, 20 px value, one line of hint and an optional bar.
pub fn tile(p: &Palette, edge: Rgba, label: &str, value: &str, hint: &str, bar_frac: Option<f32>) -> Div {
    card(p)
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(div().h(px(3.)).bg(edge))
        .child(
            div()
                .px(px(14.))
                .py(px(10.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_size(px(12.)).text_color(p.t2).child(label.to_string()))
                .child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).child(value.to_string()))
                .child(div().text_size(px(12.)).text_color(p.t3).whitespace_nowrap().overflow_hidden().child(hint.to_string()))
                .when_some(bar_frac, |d, f| d.child(div().mt(px(4.)).child(bar(p, f, 160., None)))),
        )
}

/// Info banner: selection fill, 8 px radius, 9 by 12 px padding.
pub fn banner(p: &Palette) -> Div {
    div().flex().items_center().gap(px(10.)).px(px(12.)).py(px(9.)).rounded(px(8.)).bg(p.sel).text_color(p.text)
}

/// A shortcut as the platform writes it: ⌘ and ⇧ on macOS, Ctrl and Shift elsewhere
/// (the handlers already accept Ctrl there).
pub fn keys(text: &str) -> String {
    if cfg!(target_os = "macos") {
        return text.to_string();
    }
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '⌘' => out.push_str("Ctrl+"),
            '⇧' => out.push_str("Shift+"),
            c => out.push(c),
        }
    }
    out
}

/// A bordered shortcut hint, 11 px text-3.
pub fn kbd(p: &Palette, text: &str) -> Div {
    div()
        .px(px(5.))
        .rounded(px(4.))
        .border_1()
        .border_color(p.line)
        .text_size(px(11.))
        .text_color(p.t3)
        .child(keys(text))
}

/// A 12 px weight 600 section label in text-2.
pub fn section_label(p: &Palette, text: &str) -> Div {
    div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(p.t2).child(text.to_string())
}

/// A label above a control: 12 px text-2 at weight 500.
pub fn labelled(p: &Palette, label: &str, body: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(p.t2).child(label.to_string()))
        .child(body)
}

/// A 30 px text input shell (6 px radius, 1 px line border, bg fill) around an input element.
pub fn input_box(p: &Palette) -> Div {
    div().h(px(30.)).px(px(8.)).flex().items_center().rounded(px(6.)).border_1().border_color(p.line).bg(p.bg)
}

/// The segmented control track and one option.
pub fn seg_track(p: &Palette) -> Div {
    div().flex().flex_none().items_center().p(px(2.)).rounded(px(7.)).bg(p.raised)
}

pub fn seg_option(p: &Palette, id: impl Into<ElementId>, label: &str, on: bool) -> Stateful<Div> {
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

/// A dialog over the scrim. `body` is the dialog's content; clicking the scrim runs nothing here
/// (the caller closes with Esc and its own buttons, so a stray click never discards typing).
pub fn dialog(p: &Palette, width: f32, body: impl IntoElement) -> Div {
    let panel = div()
        .w(px(width))
        .max_w_full()
        .bg(p.bg)
        .border_1()
        .border_color(p.line)
        .rounded(px(12.))
        .shadow(menu_shadow(p))
        .overflow_hidden()
        .occlude()
        .child(body);
    div().absolute().inset_0().bg(p.scrim).flex().items_start().justify_center().pt(px(72.)).child(panel)
}

/// Shadow style for menus and dialogs.
pub fn menu_shadow(p: &Palette) -> Vec<BoxShadow> {
    vec![BoxShadow { color: p.shadow.into(), offset: point(px(0.), px(16.)), blur_radius: px(48.), spread_radius: px(0.), inset: false }]
}

/// Highlights SQL text with the token colours (keywords accent, strings green, numbers amber,
/// function names purple, comments text-3). Returns one element per line.
pub fn sql_lines(p: &Palette, sql: &str) -> Vec<Div> {
    sql.lines().map(|l| sql_line(p, l)).collect()
}

const KEYWORDS: &[&str] = crate::structure::SQL_KEYWORDS;

pub fn sql_line(p: &Palette, line: &str) -> Div {
    let mut out = div().flex().flex_none().whitespace_nowrap().font_family(crate::theme::MONO).text_size(px(12.5)).min_h(px(22.)).items_center();
    let b: Vec<char> = line.chars().collect();
    let (mut i, n) = (0, b.len());
    let push = |out: Div, s: String, c: Rgba| out.child(div().text_color(c).child(s));
    while i < n {
        let c = b[i];
        if c == '-' && i + 1 < n && b[i + 1] == '-' {
            out = push(out, b[i..].iter().collect(), p.t3);
            break;
        } else if c == '\'' {
            let mut j = i + 1;
            while j < n && b[j] != '\'' {
                j += 1;
            }
            j = (j + 1).min(n);
            out = push(out, b[i..j].iter().collect(), p.green);
            i = j;
        } else if c.is_ascii_digit() {
            let mut j = i;
            while j < n && (b[j].is_ascii_digit() || b[j] == '.') {
                j += 1;
            }
            out = push(out, b[i..j].iter().collect(), p.amber);
            i = j;
        } else if c.is_alphabetic() || c == '_' {
            let mut j = i;
            while j < n && (b[j].is_alphanumeric() || b[j] == '_') {
                j += 1;
            }
            let w: String = b[i..j].iter().collect();
            let lower = w.to_lowercase();
            let color = if KEYWORDS.contains(&lower.as_str()) {
                p.accent
            } else if j < n && b[j] == '(' {
                p.purple
            } else {
                p.text
            };
            out = push(out, w, color);
            i = j;
        } else {
            let mut j = i;
            while j < n && !(b[j].is_alphanumeric() || b[j] == '_' || b[j] == '\'' || b[j] == '-') {
                j += 1;
            }
            if j == i {
                j = i + 1;
            }
            out = push(out, b[i..j].iter().collect::<String>().replace(' ', "\u{a0}"), p.text);
            i = j;
        }
    }
    out
}

/// Type family colour (spec "Data type colors"): numbers, dates and times, text, everything else.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TypeFamily {
    Number,
    Date,
    Text,
    Other,
}

pub fn type_family(data_type: &str) -> TypeFamily {
    let t = data_type.to_lowercase();
    let t = t.trim_start_matches('_');
    let base = t.split(['(', ' ', '[']).next().unwrap_or("");
    match base {
        "int" | "int2" | "int4" | "int8" | "integer" | "smallint" | "bigint" | "numeric" | "decimal" | "real" | "float" | "float4"
        | "float8" | "double" | "serial" | "bigserial" | "smallserial" | "money" | "oid" => TypeFamily::Number,
        "date" | "time" | "timetz" | "timestamp" | "timestamptz" | "interval" => TypeFamily::Date,
        "text" | "varchar" | "char" | "character" | "bpchar" | "citext" | "name" => TypeFamily::Text,
        _ => TypeFamily::Other,
    }
}

/// Colour of a type label.
pub fn type_color(p: &Palette, data_type: &str) -> Rgba {
    match type_family(data_type) {
        TypeFamily::Number => p.c_num,
        TypeFamily::Date => p.c_date,
        TypeFamily::Text => p.green,
        TypeFamily::Other => p.purple,
    }
}

/// Colour of cell text: text stays in the main colour, other families are tinted.
pub fn cell_color(p: &Palette, data_type: &str) -> Rgba {
    match type_family(data_type) {
        TypeFamily::Text => p.text,
        _ => type_color(p, data_type),
    }
}

/// Blend `over` at `alpha` onto `base` (for the status bar tint and badges).
pub fn mix(base: Rgba, over: Rgba, alpha: f32) -> Rgba {
    Rgba { r: base.r * (1. - alpha) + over.r * alpha, g: base.g * (1. - alpha) + over.g * alpha, b: base.b * (1. - alpha) + over.b * alpha, a: 1. }
}

/// The mascot tinted with a connection's colour; the eye is open when the server is reachable and a
/// closed arc when it is not.
pub fn mascot(p: &Palette, tint: Rgba, dim: f32, online: bool) -> Div {
    let dot = if dim >= 56. { 8. } else if dim >= 40. { 6. } else { 4. };
    let eye = if online {
        div().absolute().left(px(dim * 0.417 - dot / 2.)).top(px(dim * 0.396 - dot / 2.)).size(px(dot)).rounded_full().bg(p.text)
    } else {
        let w = dot + 4.;
        div().absolute().left(px(dim * 0.417 - w / 2.)).top(px(dim * 0.396 - w / 4.)).w(px(w)).h(px(w / 2.)).rounded_b(px(w / 2.)).border_b_2().border_color(p.t3)
    };
    div().relative().flex_none().size(px(dim)).child(crate::assets::icon("mascot", dim).text_color(tint)).child(eye)
}

/// A hover card with the full text of an error, used where the row has room only for a "!" mark.
pub struct ErrorTip {
    pal: Palette,
    title: SharedString,
    text: SharedString,
}

impl ErrorTip {
    pub fn view(p: Palette, title: &str, text: &str, cx: &mut App) -> AnyView {
        let (title, text) = (SharedString::from(title.to_string()), SharedString::from(text.to_string()));
        cx.new(|_| ErrorTip { pal: p, title, text }).into()
    }
}

impl Render for ErrorTip {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.pal;
        div()
            .max_w(px(420.))
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(5.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.line)
            .bg(p.bg)
            .shadow(vec![BoxShadow { color: p.shadow.into(), offset: point(px(0.), px(6.)), blur_radius: px(18.), spread_radius: px(0.), inset: false }])
            .text_size(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(crate::assets::icon("warn", 14.).text_color(p.red))
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(self.title.clone())),
            )
            .child(div().text_color(p.t2).font_family(crate::theme::MONO).text_size(px(11.5)).child(self.text.clone()))
    }
}

/// The small "Production" tag: red at 14% as fill, red text, 11 px semibold, shield icon.
pub fn production_tag(p: &Palette) -> Div {
    let mut fill = p.red;
    fill.a = 0.14;
    div()
        .h(px(18.))
        .px(px(6.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .rounded(px(4.))
        .bg(fill)
        .text_color(p.red)
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(crate::assets::icon("shield", 11.).text_color(p.red))
        .child("Production")
}

/// The neutral "Read-only" tag with a lock.
pub fn read_only_tag(p: &Palette) -> Div {
    div()
        .h(px(18.))
        .px(px(6.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .rounded(px(4.))
        .bg(p.raised)
        .text_color(p.t2)
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(crate::assets::icon("lock", 11.).text_color(p.t2))
        .child("Read-only")
}

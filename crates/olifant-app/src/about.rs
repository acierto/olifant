//! The About window: which version is running, and where it came from.

use crate::theme::{self, Palette};
use gpui_kit::prelude::*;
use gpui_kit::*;

pub const REPO: &str = "https://github.com/acierto/olifant";

pub struct AboutView {
    pal: Palette,
}

impl AboutView {
    pub fn new() -> Self {
        Self { pal: if crate::settings::load_dark() { theme::dark() } else { theme::light() } }
    }
}

fn row(p: &Palette, k: &str, v: String) -> Div {
    div()
        .flex()
        .justify_between()
        .gap_4()
        .child(div().text_color(p.t3).child(k.to_string()))
        .child(div().font_family(theme::MONO).text_color(p.text).child(v))
}

impl Render for AboutView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.pal;
        div()
            .size_full()
            .bg(p.bg)
            .text_color(p.text)
            .font_family(theme::SANS)
            .text_size(px(14.))
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .px_8()
            .py_8()
            .child(crate::assets::logo(84.))
            .child(div().text_size(px(24.)).font_weight(FontWeight::SEMIBOLD).child("Olifant"))
            .child(div().text_color(p.t2).child("The Postgres client that never forgets."))
            .child(
                div()
                    .w_full()
                    .mt_2()
                    .p_4()
                    .rounded_md()
                    .bg(p.panel)
                    .border_1()
                    .border_color(p.line)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(row(&p, "Version", env!("CARGO_PKG_VERSION").to_string()))
                    .child(row(&p, "Platform", format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)))
                    .child(row(&p, "Licence", "MIT".to_string()))
                    .child(row(&p, "Source", "github.com/acierto/olifant".to_string())),
            )
            .child(div().text_color(p.t3).text_size(px(12.5)).child("Copyright © 2026 The Olifant contributors"))
    }
}

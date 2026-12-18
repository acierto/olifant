//! Colours from the design prototype (`docs/design/ui-screens.html`), light and dark.

use gpui_kit::{Rgba, rgb, rgba};

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub bg: Rgba,
    pub panel: Rgba,
    pub raised: Rgba,
    pub line: Rgba,
    pub line2: Rgba,
    pub text: Rgba,
    pub t2: Rgba,
    pub t3: Rgba,
    pub accent: Rgba,
    pub accent_fg: Rgba,
    pub sel: Rgba,
    pub green: Rgba,
    pub green_bg: Rgba,
    pub amber: Rgba,
    pub amber_bg: Rgba,
    pub red: Rgba,
    pub purple: Rgba,
}

pub fn light() -> Palette {
    Palette {
    dark: false,
    bg: rgb(0xFFFFFF),
    panel: rgb(0xF5F6F8),
    raised: rgb(0xE7EAF0),
    line: rgb(0xD5DAE2),
    line2: rgb(0xE8EBF0),
    text: rgb(0x1B1F27),
    t2: rgb(0x4D5666),
    t3: rgb(0x5F6877),
    accent: rgb(0x1A63D6),
    accent_fg: rgb(0xFFFFFF),
    sel: rgba(0x1A63D61F),
    green: rgb(0x177A3E),
    green_bg: rgba(0x177A3E1A),
    amber: rgb(0x8A5A00),
    amber_bg: rgba(0xD696002E),
    red: rgb(0xC4332B),
    purple: rgb(0x7A3EC8),
    }
}

pub fn dark() -> Palette {
    Palette {
    dark: true,
    bg: rgb(0x0E1014),
    panel: rgb(0x14171D),
    raised: rgb(0x1C2028),
    line: rgb(0x262B36),
    line2: rgb(0x1E222B),
    text: rgb(0xE4E7EC),
    t2: rgb(0xA3ACBA),
    t3: rgb(0x8C95A4),
    accent: rgb(0x6AA7FF),
    accent_fg: rgb(0x0E1014),
    sel: rgba(0x6AA7FF29),
    green: rgb(0x62D08B),
    green_bg: rgba(0x62D08B1F),
    amber: rgb(0xF2B759),
    amber_bg: rgba(0xF2B75929),
    red: rgb(0xFF8080),
    purple: rgb(0xC59BFF),
    }
}

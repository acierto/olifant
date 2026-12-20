//! Colours from the redesign (`docs/design/ui-screens.html`, board "Redesign: Olifant client"), light and dark.

use gpui_kit::{Rgba, rgb, rgba};

/// Font families (bundled in `assets/fonts`).
pub const SANS: &str = "Inter";
pub const MONO: &str = "JetBrains Mono";

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub bg: Rgba,
    /// The design's `--surface`: sidebar, headers, toolbars.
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
    /// Tree and tab icon colours by object kind.
    pub c_db: Rgba,
    pub c_schema: Rgba,
    pub c_table: Rgba,
    pub c_view: Rgba,
    pub c_fn: Rgba,
    pub c_seq: Rgba,
    pub c_type: Rgba,
    /// Cell value colours by type.
    pub c_num: Rgba,
    pub c_date: Rgba,
    /// The connection colour strip and dot (the design's `--k-teal`).
    pub teal: Rgba,
    /// Behind dialogs and the search palette.
    pub scrim: Rgba,
    /// Dialog and menu shadow colour.
    pub shadow: Rgba,
    /// The five connection colours: teal, blue, violet, amber, red.
    pub conn: [Rgba; 12],
}

pub fn light() -> Palette {
    Palette {
        dark: false,
        bg: rgb(0xFFFFFF),
        panel: rgb(0xF4F6FB),
        raised: rgb(0xE8ECF5),
        line: rgb(0xDCE1EC),
        line2: rgb(0xEBEEF5),
        text: rgb(0x1B1F27),
        t2: rgb(0x545D6C),
        t3: rgb(0x626B7A),
        accent: rgb(0x2563EB),
        accent_fg: rgb(0xFFFFFF),
        sel: rgba(0x2563EB1F),
        green: rgb(0x177A3E),
        green_bg: rgba(0x177A3E1A),
        amber: rgb(0x8A5A00),
        amber_bg: rgba(0xE6A00033),
        red: rgb(0xC4332B),
        purple: rgb(0x7A3EC8),
        c_db: rgb(0x0891B2),
        c_schema: rgb(0xC76A00),
        c_table: rgb(0x2563EB),
        c_view: rgb(0x7C3AED),
        c_fn: rgb(0x0E9F6E),
        c_seq: rgb(0xEA580C),
        c_type: rgb(0xDB2777),
        c_num: rgb(0x1D4ED8),
        c_date: rgb(0x0F766E),
        teal: rgb(0x0E9F6E),
        scrim: rgba(0x14182861),
        shadow: rgba(0x14182838),
        conn: [rgb(0x0E9F6E), rgb(0x2563EB), rgb(0x7C3AED), rgb(0xD97706), rgb(0xDC2626), rgb(0xEA580C), rgb(0x65A30D), rgb(0x0891B2), rgb(0x4F46E5), rgb(0xDB2777), rgb(0x92400E), rgb(0x475569)],
    }
}

pub fn dark() -> Palette {
    Palette {
        dark: true,
        bg: rgb(0x0E1118),
        panel: rgb(0x141824),
        raised: rgb(0x1E2433),
        line: rgb(0x272E3F),
        line2: rgb(0x1B2130),
        text: rgb(0xE4E7EC),
        t2: rgb(0xA6AEBD),
        t3: rgb(0x8C95A6),
        accent: rgb(0x6AA7FF),
        accent_fg: rgb(0x0E1014),
        sel: rgba(0x6AA7FF2E),
        green: rgb(0x62D08B),
        green_bg: rgba(0x62D08B1F),
        amber: rgb(0xF2B759),
        amber_bg: rgba(0xF2B7592E),
        red: rgb(0xFF8080),
        purple: rgb(0xC59BFF),
        c_db: rgb(0x4FD1E8),
        c_schema: rgb(0xF2B759),
        c_table: rgb(0x6AA7FF),
        c_view: rgb(0xB794FF),
        c_fn: rgb(0x4ADE9A),
        c_seq: rgb(0xFB923C),
        c_type: rgb(0xF472B6),
        c_num: rgb(0x8AB8FF),
        c_date: rgb(0x5EEAD4),
        teal: rgb(0x34D399),
        scrim: rgba(0x0000008C),
        shadow: rgba(0x0000008C),
        conn: [rgb(0x34D399), rgb(0x6AA7FF), rgb(0xA78BFA), rgb(0xFBBF24), rgb(0xF87171), rgb(0xFB923C), rgb(0xA3E635), rgb(0x22D3EE), rgb(0x818CF8), rgb(0xF472B6), rgb(0xD6A26B), rgb(0x94A3B8)],
    }
}

/// Connection colours as the picker shows them, in the design's order: (stored index, name).
/// Indexes 0 to 4 keep the meaning older profiles saved (teal, blue, violet, amber, red).
pub const CONN_COLORS: [(usize, &str); 12] = [
    (4, "Red"),
    (5, "Orange"),
    (3, "Amber"),
    (6, "Lime"),
    (0, "Teal"),
    (7, "Cyan"),
    (1, "Blue"),
    (8, "Indigo"),
    (2, "Violet"),
    (9, "Pink"),
    (10, "Brown"),
    (11, "Slate"),
];

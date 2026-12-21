//! Icons from the design (`docs/design/ui-screens.html`) plus the toolkit's own assets.

use gpui_kit::{AssetSource, SharedString};
use std::borrow::Cow;

const ICONS: &[(&str, &str)] = &[
    ("icons/olifant-mascot.svg", include_str!("../assets/icons/mascot.svg")),
    ("icons/olifant-check.svg", include_str!("../assets/icons/check.svg")),
    ("icons/olifant-chev-d.svg", include_str!("../assets/icons/chev-d.svg")),
    ("icons/olifant-chev-r.svg", include_str!("../assets/icons/chev-r.svg")),
    ("icons/olifant-clock.svg", include_str!("../assets/icons/clock.svg")),
    ("icons/olifant-cloud.svg", include_str!("../assets/icons/cloud.svg")),
    ("icons/olifant-copy.svg", include_str!("../assets/icons/copy.svg")),
    ("icons/olifant-db.svg", include_str!("../assets/icons/db.svg")),
    ("icons/olifant-down.svg", include_str!("../assets/icons/down.svg")),
    ("icons/olifant-filter.svg", include_str!("../assets/icons/filter.svg")),
    ("icons/olifant-fn.svg", include_str!("../assets/icons/fn.svg")),
    ("icons/olifant-key.svg", include_str!("../assets/icons/key.svg")),
    ("icons/olifant-logo.svg", include_str!("../assets/icons/logo.svg")),
    ("icons/olifant-moon.svg", include_str!("../assets/icons/moon.svg")),
    ("icons/olifant-pencil.svg", include_str!("../assets/icons/pencil.svg")),
    ("icons/olifant-plan.svg", include_str!("../assets/icons/plan.svg")),
    ("icons/olifant-play.svg", include_str!("../assets/icons/play.svg")),
    ("icons/olifant-plus.svg", include_str!("../assets/icons/plus.svg")),
    ("icons/olifant-refresh.svg", include_str!("../assets/icons/refresh.svg")),
    ("icons/olifant-schema.svg", include_str!("../assets/icons/schema.svg")),
    ("icons/olifant-search.svg", include_str!("../assets/icons/search.svg")),
    ("icons/olifant-seq.svg", include_str!("../assets/icons/seq.svg")),
    ("icons/olifant-sun.svg", include_str!("../assets/icons/sun.svg")),
    ("icons/olifant-table.svg", include_str!("../assets/icons/table.svg")),
    ("icons/olifant-term.svg", include_str!("../assets/icons/term.svg")),
    ("icons/olifant-trash.svg", include_str!("../assets/icons/trash.svg")),
    ("icons/olifant-type.svg", include_str!("../assets/icons/type.svg")),
    ("icons/olifant-view.svg", include_str!("../assets/icons/view.svg")),
    ("icons/olifant-wand.svg", include_str!("../assets/icons/wand.svg")),
    ("icons/olifant-warn.svg", include_str!("../assets/icons/warn.svg")),
    ("icons/olifant-server.svg", include_str!("../assets/icons/server.svg")),
    ("icons/olifant-role.svg", include_str!("../assets/icons/role.svg")),
    ("icons/olifant-ext.svg", include_str!("../assets/icons/ext.svg")),
    ("icons/olifant-more.svg", include_str!("../assets/icons/more.svg")),
    ("icons/olifant-export.svg", include_str!("../assets/icons/export.svg")),
    ("icons/olifant-x.svg", include_str!("../assets/icons/x.svg")),
    ("icons/olifant-shield.svg", include_str!("../assets/icons/shield.svg")),
    ("icons/olifant-lock.svg", include_str!("../assets/icons/lock.svg")),
];

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, svg)) = ICONS.iter().find(|(p, _)| *p == path) {
            return Ok(Some(Cow::Borrowed(svg.as_bytes())));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut all = gpui_kit::assets::Assets.list(path)?;
        all.extend(ICONS.iter().map(|(p, _)| *p).filter(|p| p.starts_with(path)).map(SharedString::from));
        Ok(all)
    }
}

/// An icon from the design, drawn in the current text colour.
pub fn icon(name: &str, dim: f32) -> gpui_kit::Svg {
    use gpui_kit::*;
    svg().path(SharedString::from(format!("icons/olifant-{name}.svg"))).size(px(dim)).flex_none()
}

/// The Olifant logo in colour (a tinted `icon()` would flatten it to one colour).
pub fn logo(dim: f32) -> impl gpui_kit::IntoElement {
    use gpui_kit::*;
    img("icons/olifant-logo.svg").size(px(dim)).flex_none()
}

/// Inter (interface) and JetBrains Mono (SQL, identifiers, data), both SIL OFL, bundled with the app.
pub fn fonts() -> Vec<Cow<'static, [u8]>> {
    vec![
        Cow::Borrowed(include_bytes!("../assets/fonts/Inter-400.ttf") as &[u8]),
        Cow::Borrowed(include_bytes!("../assets/fonts/Inter-500.ttf") as &[u8]),
        Cow::Borrowed(include_bytes!("../assets/fonts/Inter-600.ttf") as &[u8]),
        Cow::Borrowed(include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf") as &[u8]),
        Cow::Borrowed(include_bytes!("../assets/fonts/JetBrainsMono-Medium.ttf") as &[u8]),
        Cow::Borrowed(include_bytes!("../assets/fonts/JetBrainsMono-SemiBold.ttf") as &[u8]),
        Cow::Borrowed(include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf") as &[u8]),
        Cow::Borrowed(include_bytes!("../assets/fonts/JetBrainsMono-Italic.ttf") as &[u8]),
    ]
}

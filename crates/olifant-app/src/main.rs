// No console window behind the app on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]
extern crate gpui_kit as gpui;
use gpui_kit::*;
use olifant_app::view::AppView;
use olifant_connect::{KeychainStore, ProfileStore, default_profiles_path};
use olifant_engine::Engine;
use std::sync::Arc;

actions!(olifant, [Quit, Hide, HideOthers, Minimize, Zoom, OpenWebsite, OpenIssues, About]);

const REPO: &str = "https://github.com/acierto/olifant";

/// Standard application menus (macOS menu bar), with their shortcuts.
fn install_menus(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &OpenWebsite, cx| cx.open_url(REPO));
    cx.on_action(|_: &About, cx| {
        let opts = WindowOptions {
            titlebar: Some(TitlebarOptions { title: Some("About Olifant".into()), ..Default::default() }),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(460.), px(440.)), cx))),
            is_resizable: false,
            ..Default::default()
        };
        gpui_kit::open_window(opts, cx, |_, cx| cx.new(|_| olifant_app::about::AboutView::new())).detach_and_log_err(cx);
    });
    cx.on_action(|_: &OpenIssues, cx| cx.open_url(&format!("{REPO}/issues")));
    cx.on_action(|_: &Minimize, cx| {
        if let Some(w) = cx.active_window() {
            let _ = w.update(cx, |_, window, _| window.minimize_window());
        }
    });
    cx.on_action(|_: &Zoom, cx| {
        if let Some(w) = cx.active_window() {
            let _ = w.update(cx, |_, window, _| window.zoom_window());
        }
    });
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-m", Minimize, None),
    ]);
    cx.set_menus(vec![
        Menu::new("Olifant").items([
            MenuItem::action("About Olifant", About),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Hide Olifant", Hide),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::separator(),
            MenuItem::action("Quit Olifant", Quit),
        ]),
        Menu::new("Window").items([MenuItem::action("Minimize", Minimize), MenuItem::action("Zoom", Zoom)]),
        Menu::new("Help").items([MenuItem::action("Olifant on GitHub", OpenWebsite), MenuItem::action("Report an issue", OpenIssues)]),
    ]);
}

fn main() {
    let path = default_profiles_path().expect("no config directory on this system");
    let store = ProfileStore::open(path, Arc::new(KeychainStore)).expect("could not read the profile file");
    let (engine, events) = Engine::start().expect("could not start the core runtime");
    let mut parts = Some((engine, events, store));

    gpui_kit::application().with_assets(olifant_app::assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        install_menus(cx);
        cx.text_system().add_fonts(olifant_app::assets::fonts()).expect("bundled fonts");
        let (engine, events, store) = parts.take().unwrap();
        let opts = WindowOptions {
            titlebar: Some(TitlebarOptions { title: Some("Olifant".into()), ..Default::default() }),
            ..Default::default()
        };
        gpui_kit::open_window(opts, cx, move |window, cx| {
            cx.new(|cx| AppView::new(window, cx, engine, events, store))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

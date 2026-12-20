// No console window behind the app on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]
extern crate gpui_kit as gpui;
use gpui_kit::*;
use olifant_app::view::AppView;
use olifant_connect::{KeychainStore, ProfileStore, default_profiles_path};
use olifant_engine::Engine;
use std::sync::Arc;

fn main() {
    let path = default_profiles_path().expect("no config directory on this system");
    let store = ProfileStore::open(path, Arc::new(KeychainStore)).expect("could not read the profile file");
    let (engine, events) = Engine::start().expect("could not start the core runtime");
    let mut parts = Some((engine, events, store));

    gpui_kit::application().with_assets(olifant_app::assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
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

//! Marea: Swell with its cover as a sun that sets as the song goes by.
//!
//! Everything below the interface is Swell's own code, the very files of the app: the session,
//! TIDAL, the cache, the library and the playback engine. `toolkit` stands in for the few things
//! they ask of GTK.

// The stand-in for GTK also answers for libadwaita.
extern crate gtk as adw;
use gtk::gio;

#[path = "../../src/api.rs"]
#[allow(dead_code)]
mod api;
#[path = "../../src/cache.rs"]
#[allow(dead_code)]
mod cache;
#[path = "../../src/config.rs"]
#[allow(dead_code)]
mod config;
#[path = "../../src/i18n.rs"]
#[allow(dead_code)]
mod i18n;
#[path = "../../src/library.rs"]
#[allow(dead_code)]
mod library;
#[path = "../../src/mem.rs"]
#[allow(dead_code)]
mod mem;
#[path = "../../src/model.rs"]
#[allow(dead_code)]
mod model;
#[path = "../../src/playback/mod.rs"]
#[allow(dead_code, unused_imports)]
mod playback;
#[path = "../../src/ui/pages/playlist_data.rs"]
#[allow(dead_code)]
mod playlist_data;
#[path = "../../src/runtime.rs"]
#[allow(dead_code)]
mod runtime;
#[path = "../../src/ui/pages/search_data.rs"]
#[allow(dead_code)]
mod search_data;
#[path = "../../src/session.rs"]
#[allow(dead_code)]
mod session;
#[path = "../../src/settings.rs"]
#[allow(dead_code)]
mod settings;
#[path = "../../src/tidal/mod.rs"]
#[allow(dead_code)]
mod tidal;

mod app;
mod covers;
mod draw;
mod field;
mod glue;
mod lists;
mod menu;
mod palette;
mod player;
mod playlists;
mod scene;
mod sea;
mod song;
mod songs;
mod video;
mod views;
mod water;
mod wave;

use anyhow::{Context, Result};
use app::{Marea, Mode, Start};
use gio::prelude::*;
use gpui::{
    App, AppContext, Bounds, TaskExt, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};
use std::borrow::Cow;

fn main() -> Result<()> {
    // As Swell does, while no other thread exists: see its own `main`.
    mem::configure();
    playback::exempt_loopback_from_proxies();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    i18n::init(&settings::saved_language());
    gst::init().context("could not start GStreamer")?;

    // The same name on the bus as Swell: one session, one queue and one set of media keys are
    // for one window at a time.
    let app = gio::Application::new(Some(config::APP_ID), gio::ApplicationFlags::empty());
    app.register(gio::Cancellable::NONE)
        .context("could not reach the session bus")?;
    if app.is_remote() {
        app.activate();
        if let Some(bus) = app.dbus_connection() {
            bus.flush_sync(gio::Cancellable::NONE)?;
        }
        eprintln!("Swell is already open: close it to open Marea.");
        return Ok(());
    }

    let var = |name: &str| std::env::var(format!("MAREA_{name}")).ok();
    let number = |name: &str| var(name).and_then(|v| v.parse::<f32>().ok());
    let start = Start {
        mode: match var("MODE").as_deref() {
            Some("list") => Some(Mode::List),
            Some("playing") => Some(Mode::Playing),
            Some("lyrics") => Some(Mode::Lyrics),
            _ => None,
        },
        meter: var("METER").is_some(),
    };
    let across = (number("W").unwrap_or(1360.0), number("H").unwrap_or(860.0));
    gpui_platform::application().run(move |cx| {
        glue::start(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        open(cx, app, start, across);
    });
    Ok(())
}

fn open(cx: &mut App, app: gio::Application, start: Start, across: (f32, f32)) {
    let fonts: [&[u8]; 3] = [
        include_bytes!("../assets/fonts/DelaGothicOne-Regular.ttf"),
        include_bytes!("../assets/fonts/ZenKakuGothicNew-Medium.ttf"),
        include_bytes!("../assets/fonts/ZenKakuGothicNew-Bold.ttf"),
    ];
    cx.text_system()
        .add_fonts(fonts.map(Cow::Borrowed).to_vec())
        .expect("the embedded fonts are valid");
    let bounds = Bounds::centered(None, size(px(across.0), px(across.1)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(560.0), px(560.0))),
            titlebar: Some(TitlebarOptions {
                title: Some("Swell: Marea".into()),
                ..Default::default()
            }),
            app_id: Some("swell-marea".into()),
            ..Default::default()
        },
        |window, cx| cx.new(|cx| Marea::new(start, app, window, cx)),
    )
    .detach_and_log_err(cx);
    cx.activate(true);
}

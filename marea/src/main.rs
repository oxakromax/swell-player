//! Swell: a native TIDAL client, with the cover as a sun that sets as the song goes by.
//! SPDX-License-Identifier: GPL-3.0-or-later
//!
//! This is its interface, Marea. Everything below it is in ../src: the session, TIDAL, the cache,
//! the library and the playback engine. The GTK interface in ../gtk uses the same files, and
//! `toolkit` stands in here for the few things they ask of GTK.

// No console window behind the app in Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

// The stand-in for GTK also answers for libadwaita.
extern crate gtk as adw;
#[cfg(windows)]
extern crate gtk as gdk_win32;
use gtk::gio;

#[path = "../../src/api.rs"]
#[allow(dead_code)]
mod api;
#[cfg(any(windows, target_os = "macos"))]
#[path = "../../src/bundle.rs"]
#[allow(dead_code)]
mod bundle;
#[path = "../../src/cache.rs"]
#[allow(dead_code)]
mod cache;
#[path = "../../src/config.rs"]
#[allow(dead_code)]
mod config;
#[path = "../../src/i18n.rs"]
#[allow(dead_code)]
mod i18n;
#[path = "../../src/launch.rs"]
mod launch;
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
#[path = "../../src/update/mod.rs"]
#[allow(dead_code)]
mod update;

mod app;
mod covers;
mod draw;
mod field;
mod frame;
mod glue;
mod house;
mod link;
mod lists;
mod menu;
mod order;
mod palette;
mod panel;
mod player;
mod playlists;
mod remote;
mod scene;
mod sea;
mod service;
mod side;
mod song;
mod songs;
mod updates;
mod video;
mod views;
mod water;
mod wave;

use anyhow::Result;
use app::{Mode, Start};
use gio::prelude::*;
use gpui::{App, QuitMode};
use house::House;
use std::{borrow::Cow, process::ExitCode};

const HELP: &str = "\
Usage: swell-player [LINK...]

Plays TIDAL. The links (tidal://… or https://tidal.com/…) open in the window
that is already there, if there is one.

  -h, --help       Show this help
  -V, --version    Show the version";

fn main() -> Result<ExitCode> {
    // First: before anything reads the environment or starts a thread.
    #[cfg(any(windows, target_os = "macos"))]
    bundle::setup();
    let words: Vec<_> = std::env::args_os().skip(1).collect();
    let asks = |long: &str, short: &str| words.iter().any(|word| word == long || word == short);
    if asks("--help", "-h") {
        println!("{HELP}");
        return Ok(ExitCode::SUCCESS);
    }
    if asks("--version", "-V") {
        println!("Swell {}", update::CURRENT);
        return Ok(ExitCode::SUCCESS);
    }
    #[cfg(windows)]
    launch::set_app_user_model_id();
    // While no other thread exists: see mem.rs.
    mem::configure();
    playback::exempt_loopback_from_proxies();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    #[cfg(windows)]
    launch::hold_running_mutex();
    i18n::init(&settings::saved_language());
    if asks(link::WINDOW, link::WINDOW) {
        window_alone();
        return Ok(ExitCode::SUCCESS);
    }

    // One session, one queue and one set of media keys are for one Swell at a time: a second one
    // hands its links to the first.
    let app = gio::Application::new(Some(config::APP_ID), gio::ApplicationFlags::HANDLES_OPEN);
    if let Err(err) = app.register(gio::Cancellable::NONE) {
        // Without a session bus there is nobody to share with, nor media keys on Linux.
        log::warn!("could not reach the session bus: {err}");
    }
    let files = words
        .iter()
        // Older macOS passes one of these to what is opened from the Finder.
        .filter(|word| !word.to_string_lossy().starts_with('-'))
        .map(gio::File::for_commandline_arg)
        .collect::<Vec<_>>();
    if app.is_registered() && app.is_remote() {
        if files.is_empty() {
            app.activate();
        } else {
            app.open(&files, "");
        }
        if let Some(bus) = app.dbus_connection() {
            bus.flush_sync(gio::Cancellable::NONE)?;
        }
        return Ok(ExitCode::SUCCESS);
    }
    let links = service::links(&files);
    let well = if together() {
        let (service, link) = service::join(app, links)?;
        window(link, Some(service));
        true
    } else {
        service::run(app, links)?
    };
    // On macOS nothing runs after the application ends: see `House::open`.
    service::depart();
    Ok(if well {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// Whether the window lives in the process of the player. On macOS the Dock's icon, the links
/// and the menu bar all belong to one application, which is the one with the window.
fn together() -> bool {
    cfg!(target_os = "macos") || std::env::var_os("SWELL_TOGETHER").is_some()
}

/// The process of a window, for the player that started it.
fn window_alone() {
    #[cfg(target_os = "linux")]
    let _ = std::fs::write("/proc/self/comm", "swell-window");
    // The player hears of these too, and says when to quit.
    #[cfg(unix)]
    for signal in launch::QUIT_SIGNALS {
        glib_unix::unix_signal_add_local(signal, || gtk::glib::ControlFlow::Continue);
    }
    let (link, writing) = link::inherited();
    let asks = link.asks.clone();
    window(link, None);
    // Everything it said, such as how large it was, has to arrive.
    let _ = asks.send(link::Ask::Bye);
    let _ = writing.join();
}

/// Runs the window until it is closed, or until Swell quits if the player is here too.
fn window(link: link::Link, service: Option<std::rc::Rc<service::Service>>) {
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
    let across = number("W").zip(number("H"));
    let gpui = gpui_platform::application().with_quit_mode(QuitMode::Explicit);
    // macOS hands over the links, and the clicks on the Dock's icon, in its own way.
    let (links, handed) = tokio::sync::mpsc::unbounded_channel();
    gpui.on_open_urls(move |urls| drop(links.send(urls)));
    gpui.on_reopen(House::raise);
    gpui.run(move |cx| {
        glue::start(cx);
        add_fonts(cx);
        if std::env::var_os("MAREA_PROBE").is_some() {
            probe(cx);
        }
        House::open(link, service, start, across, handed, cx);
    });
}

static DISPLAY_FONT: &[u8] = include_bytes!("../assets/fonts/DelaGothicOne-Regular.ttf");

fn add_fonts(cx: &App) {
    let fonts: [&[u8]; 3] = [
        DISPLAY_FONT,
        include_bytes!("../assets/fonts/ZenKakuGothicNew-Medium.ttf"),
        include_bytes!("../assets/fonts/ZenKakuGothicNew-Bold.ttf"),
    ];
    cx.text_system()
        .add_fonts(fonts.map(Cow::Borrowed).to_vec())
        .expect("the embedded fonts are valid");
}

fn probe(cx: &App) {
    use std::time::Instant;
    cx.spawn(async move |cx| {
        let at = Instant::now();
        let id = "30d83a8c-1db6-439d-84b4-dbfb6f03c44c";
        for (name, http) in [
            ("hickory", api::http_client()),
            (
                "system",
                reqwest::Client::builder().no_hickory_dns().build().unwrap(),
            ),
        ] {
            for url in ["https://api.tidal.com/", "https://resources.tidal.com/"] {
                let (http, now) = (http.clone(), Instant::now());
                let got =
                    runtime::spawn(
                        async move { Ok(http.get(url).send().await?.status().to_string()) },
                    )
                    .await;
                eprintln!("PROBE {name} {url} {:?} {got:?}", now.elapsed());
            }
        }
        let mut all = Vec::new();
        for n in 0..24 {
            all.push(cx.spawn(async move |cx| {
                let size = [160, 320, 640, 1280][n % 4];
                let got = runtime::spawn(async move {
                    covers::picture(&covers::Picture::Cover(id.into()), size).await
                })
                .await;
                let came = at.elapsed();
                let bytes = match got {
                    Ok(bytes) => bytes,
                    Err(err) => return eprintln!("PROBE {n} {size} {came:?} failed: {err:?}"),
                };
                let len = bytes.len();
                let ready = cx
                    .background_executor()
                    .spawn(async move {
                        let begun = at.elapsed();
                        let fine = scene::thumbnail(&bytes).is_some();
                        (begun, at.elapsed(), fine)
                    })
                    .await;
                eprintln!(
                    "PROBE {n} {size} {len} bytes {came:?} {ready:?} {:?}",
                    at.elapsed()
                );
            }));
        }
        for one in all {
            one.await;
        }
        eprintln!("PROBE done {:?}", at.elapsed());
    })
    .detach();
}

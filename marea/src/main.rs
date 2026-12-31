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
mod lists;
mod menu;
mod order;
mod palette;
mod panel;
mod player;
mod playlists;
mod scene;
mod sea;
mod side;
mod song;
mod songs;
mod updates;
mod video;
mod views;
mod water;
mod wave;

use anyhow::{Context, Result};
use app::{Mode, Start};
use gio::prelude::*;
use gpui::{App, QuitMode};
use house::House;
use std::borrow::Cow;

const HELP: &str = "\
Usage: swell-player [LINK...]

Plays TIDAL. The links (tidal://… or https://tidal.com/…) open in the window
that is already there, if there is one.

  -h, --help       Show this help
  -V, --version    Show the version";

fn main() -> Result<()> {
    // First: before anything reads the environment or starts a thread.
    #[cfg(any(windows, target_os = "macos"))]
    bundle::setup();
    let words: Vec<_> = std::env::args_os().skip(1).collect();
    let asks = |long: &str, short: &str| words.iter().any(|word| word == long || word == short);
    if asks("--help", "-h") {
        println!("{HELP}");
        return Ok(());
    }
    if asks("--version", "-V") {
        println!("Swell {}", update::CURRENT);
        return Ok(());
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
    gst::init().context("could not start GStreamer")?;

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
    let across = number("W").zip(number("H"));
    let gpui = gpui_platform::application().with_quit_mode(QuitMode::Explicit);
    // macOS hands over the links, and the clicks on the Dock's icon, in its own way.
    let (links, handed) = tokio::sync::mpsc::unbounded_channel();
    gpui.on_open_urls(move |urls| drop(links.send(urls)));
    gpui.on_reopen(House::raise);
    gpui.run(move |cx| {
        glue::start(cx);
        add_fonts(cx);
        House::open(app, start, across, handed, cx);
        House::follow(house::links(&files), cx);
    });
    // Not on macOS, where nothing runs after the application ends: see `House::depart`.
    #[cfg(not(target_os = "macos"))]
    house::depart();
    Ok(())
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

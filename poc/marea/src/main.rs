mod app;
mod draw;
mod palette;
mod sea;
mod songs;
mod views;
mod water;

use app::{Marea, Mode, Start};
use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use std::borrow::Cow;

fn start(cx: &mut App, start: Start, window_size: (f32, f32)) {
    let fonts: [&[u8]; 3] = [
        include_bytes!("../assets/fonts/DelaGothicOne-Regular.ttf"),
        include_bytes!("../assets/fonts/ZenKakuGothicNew-Medium.ttf"),
        include_bytes!("../assets/fonts/ZenKakuGothicNew-Bold.ttf"),
    ];
    cx.text_system()
        .add_fonts(fonts.map(Cow::Borrowed).to_vec())
        .expect("the embedded fonts are valid");
    let bounds = Bounds::centered(None, size(px(window_size.0), px(window_size.1)), cx);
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
        |window, cx| cx.new(|cx| Marea::new(start, window, cx)),
    )
    .detach_and_log_err(cx);
    cx.activate(true);
}

#[cfg(not(target_family = "wasm"))]
fn main() {
    let var = |name: &str| std::env::var(format!("MAREA_{name}")).ok();
    let number = |name: &str| var(name).and_then(|v| v.parse::<f32>().ok());
    let mode = match var("MODE").as_deref() {
        Some("list") => Mode::List,
        Some("lyrics") => Mode::Lyrics,
        _ => Mode::Playing,
    };
    let options = Start {
        mode,
        song: number("SONG").unwrap_or(0.0) as usize,
        seconds: number("AT").unwrap_or(0.0),
        paused: var("PAUSED").is_some(),
        pace: number("PACE").unwrap_or(1.0),
        covers: std::env::args().nth(1),
        meter: var("METER").is_some(),
    };
    let size = (number("W").unwrap_or(1360.0), number("H").unwrap_or(860.0));
    gpui_platform::application().run(move |cx| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        start(cx, options, size);
    });
}

#[cfg(target_family = "wasm")]
fn main() {
    gpui_platform::web_init();
    let options = Start {
        mode: Mode::Playing,
        song: 0,
        seconds: 24.0,
        paused: false,
        pace: 1.0,
        covers: None,
        meter: false,
    };
    gpui_platform::single_threaded_web().run(move |cx| start(cx, options, (1360.0, 860.0)));
}

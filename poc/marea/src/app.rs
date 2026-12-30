use gpui::{
    AnyElement, App, Context, FocusHandle, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, RenderImage, Role, ScrollHandle, SharedString, TextRun, Window, canvas, div,
    font, prelude::*, px,
};
use std::{collections::HashMap, sync::Arc};
use web_time::Instant;

use crate::{
    palette::Palette,
    sea::{self, Icon, Sea},
    songs::{SONGS, loudness},
};

const DISPLAY: &str = "Dela Gothic One";
const TEXT: &str = "Zen Kaku Gothic New";
const BAND: f32 = 118.0;
const WASH_SECONDS: f32 = 1.25;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    List,
    Playing,
    Lyrics,
}

const MODES: [(Mode, &str); 3] = [
    (Mode::List, "Lista"),
    (Mode::Playing, "Sonando"),
    (Mode::Lyrics, "Letra"),
];

/// A critically damped spring: it can be redirected mid-flight.
#[derive(Clone, Copy)]
struct Spring {
    at: f32,
    speed: f32,
    stiffness: f32,
}

impl Spring {
    fn new(at: f32, stiffness: f32) -> Self {
        Self {
            at,
            speed: 0.0,
            stiffness,
        }
    }

    fn step(&mut self, target: f32, dt: f32) -> bool {
        let w = self.stiffness;
        let d = self.at - target;
        let c = self.speed + w * d;
        let decay = (-w * dt).exp();
        self.at = target + (d + c * dt) * decay;
        self.speed = (self.speed - w * c * dt) * decay;
        let settled = (self.at - target).abs() < 0.001 && self.speed.abs() < 0.01;
        if settled {
            (self.at, self.speed) = (target, 0.0);
        }
        !settled
    }
}

struct Cover {
    image: Arc<RenderImage>,
    inks: Palette,
}

pub struct Start {
    pub mode: Mode,
    pub song: usize,
    pub seconds: f32,
    pub paused: bool,
    /// How fast time runs: below 1 to record smoothly without a graphics card.
    pub pace: f32,
    pub covers: Option<String>,
}

pub struct Marea {
    covers: HashMap<&'static str, Cover>,
    waves: Vec<Arc<Vec<f32>>>,
    liked: Vec<bool>,
    song: usize,
    seconds: f32,
    playing: bool,
    mode: Mode,
    /// How present each view is: list, playing, lyrics.
    views: [Spring; 3],
    swell: Spring,
    line: Spring,
    clock: f32,
    wash: Option<(usize, f32)>,
    hover: Option<f32>,
    dragging: bool,
    last: Instant,
    pace: f32,
    fits: HashMap<(usize, u32, u32), f32>,
    scroll: ScrollHandle,
    focus: FocusHandle,
}

impl Marea {
    pub fn new(start: Start, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let own = start.covers.map(read_folder).unwrap_or_default();
        let mut covers = HashMap::new();
        for (i, song) in SONGS.iter().enumerate() {
            if !covers.contains_key(song.cover) {
                let bytes = own
                    .get(i % own.len().max(1))
                    .map_or(song.bytes, Vec::as_slice);
                if let Some(cover) = decode(bytes).or_else(|| decode(song.bytes)) {
                    covers.insert(song.cover, cover);
                }
            }
        }
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let on = |m| Spring::new((start.mode == m) as u8 as f32, 7.0);
        Self {
            covers,
            waves: (0..SONGS.len()).map(|i| Arc::new(loudness(i))).collect(),
            liked: (0..SONGS.len()).map(|i| i % 3 == 0).collect(),
            song: start.song % SONGS.len(),
            seconds: start.seconds,
            playing: !start.paused,
            mode: start.mode,
            views: [on(Mode::List), on(Mode::Playing), on(Mode::Lyrics)],
            swell: Spring::new(if start.paused { 0.0 } else { 0.6 }, 2.4),
            line: Spring::new(line_at(start.song % SONGS.len(), start.seconds), 6.0),
            clock: 3.0,
            wash: None,
            hover: None,
            dragging: false,
            last: Instant::now(),
            pace: start.pace,
            fits: HashMap::new(),
            scroll: ScrollHandle::new(),
            focus,
        }
    }

    fn playhead(&self) -> f32 {
        (self.seconds / SONGS[self.song].seconds).clamp(0.0, 1.0)
    }

    fn go_to(&mut self, song: usize, cx: &mut Context<Self>) {
        let song = song % SONGS.len();
        self.playing = true;
        if song == self.song && self.wash.is_none() {
            self.seconds = 0.0;
        } else if self.wash.is_none_or(|(_, t)| t >= 0.5) {
            self.wash = Some((song, 0.0));
        } else {
            // Still covering the old song: change what arrives, not the wave.
            self.wash = self.wash.map(|(_, t)| (song, t));
        }
        cx.notify();
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        self.playing = !self.playing;
        cx.notify();
    }

    fn show(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.mode = mode;
        cx.notify();
    }

    fn seek(&mut self, to: f32, cx: &mut Context<Self>) {
        self.seconds = to.clamp(0.0, 0.999) * SONGS[self.song].seconds;
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "space" => self.toggle(cx),
            "right" => self.seek(self.playhead() + 5.0 / SONGS[self.song].seconds, cx),
            "left" => self.seek(self.playhead() - 5.0 / SONGS[self.song].seconds, cx),
            "n" => self.go_to(self.song + 1, cx),
            "p" => self.go_to(self.song + SONGS.len() - 1, cx),
            "1" => self.show(Mode::List, cx),
            "2" => self.show(Mode::Playing, cx),
            "3" => self.show(Mode::Lyrics, cx),
            _ => {}
        }
    }

    /// Moves everything forward; false when nothing is left to move.
    fn advance(&mut self, cx: &App) -> bool {
        let real = self.last.elapsed().as_secs_f32().min(0.1);
        self.last = Instant::now();
        let dt = real * self.pace;
        let mut moving = self.playing;

        if self.playing && self.wash.is_none() {
            self.seconds += dt;
            if self.seconds >= SONGS[self.song].seconds {
                self.wash = Some(((self.song + 1) % SONGS.len(), 0.0));
            }
        }
        if let Some((song, t)) = self.wash {
            let next = if cx.reduce_motion() {
                1.0
            } else {
                t + dt / WASH_SECONDS
            };
            if t < 0.5 && next >= 0.5 {
                self.song = song;
                self.seconds = 0.0;
                self.line.at = 0.0;
            }
            self.wash = (next < 1.0).then_some((song, next));
            moving = true;
        }
        for (i, spring) in self.views.iter_mut().enumerate() {
            let target = (MODES[i].0 == self.mode) as u8 as f32;
            if cx.reduce_motion() {
                *spring = Spring::new(target, spring.stiffness);
            }
            moving |= spring.step(target, dt);
        }
        let voice = {
            let wave = &self.waves[self.song];
            wave[(self.playhead() * (wave.len() - 1) as f32) as usize]
        };
        let swell = if !self.playing || cx.reduce_motion() {
            0.0
        } else {
            0.45 + voice * 0.75
        };
        moving |= self.swell.step(swell, dt);
        moving |= self.line.step(line_at(self.song, self.seconds), dt);
        if !cx.reduce_motion() {
            self.clock += dt * self.swell.at.min(1.0);
        }
        moving
    }

    /// The largest size at which a title fits, without breaking a word.
    fn fit(&mut self, w: f32, h: f32, largest: f32, window: &Window) -> f32 {
        let key = (self.song, w as u32, h as u32);
        if let Some(size) = self.fits.get(&key) {
            return *size;
        }
        let title = SONGS[self.song].title;
        let run = |len| TextRun {
            len,
            font: font(DISPLAY),
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let text = window.text_system();
        let mut size = largest;
        while size > 18.0 {
            let words_fit = title.split_whitespace().all(|word| {
                text.shape_line(word.into(), px(size), &[run(word.len())], None)
                    .width()
                    <= px(w)
            });
            let lines = text
                .shape_text(
                    title.into(),
                    px(size),
                    &[run(title.len())],
                    Some(px(w)),
                    None,
                )
                .map_or(1, |l| {
                    l.iter()
                        .map(|l| l.wrap_boundaries().len() + 1)
                        .sum::<usize>()
                });
            if words_fit && lines as f32 * size * 1.08 <= h {
                break;
            }
            size -= 2.0;
        }
        self.fits.insert(key, size);
        size
    }
}

fn read_folder(path: String) -> Vec<Vec<u8>> {
    let mut files: Vec<_> = std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|f| f.path())
        .collect();
    files.sort();
    files
        .iter()
        .filter_map(|f| std::fs::read(f).ok())
        .filter(|b| decode(b).is_some())
        .collect()
}

fn decode(bytes: &[u8]) -> Option<Cover> {
    let mut picture = image::load_from_memory(bytes).ok()?.into_rgba8();
    let small = image::imageops::thumbnail(&picture, 56, 56);
    let pixels: Vec<[u8; 3]> = small.pixels().map(|p| [p[0], p[1], p[2]]).collect();
    for pixel in picture.pixels_mut() {
        pixel.0.swap(0, 2); // GPUI wants BGRA.
    }
    Some(Cover {
        image: Arc::new(RenderImage::new(vec![image::Frame::new(picture)])),
        inks: Palette::from_pixels(&pixels),
    })
}

/// Which lyric line is being sung.
fn line_at(song: usize, seconds: f32) -> f32 {
    let song = &SONGS[song];
    let count = song.lyrics.len();
    ((seconds / song.seconds * count as f32) as usize).min(count - 1) as f32
}

fn clock(seconds: f32) -> SharedString {
    let s = seconds.max(0.0) as u32;
    format!("{}:{:02}", s / 60, s % 60).into()
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// Views fade in the second half of their way in, so two never overlap.
fn presence(spring: f32) -> f32 {
    (spring * 2.0 - 1.0).clamp(0.0, 1.0)
}

fn layer(paint: impl FnOnce(&mut Window) + 'static) -> AnyElement {
    canvas(|_, _, _| {}, move |_, _, window, _| paint(window))
        .absolute()
        .size_full()
        .into_any_element()
}

fn at(x: f32, y: f32) -> gpui::Div {
    div().absolute().left(px(x)).top(px(y))
}

impl Render for Marea {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.advance(cx) {
            window.request_animation_frame();
        }
        let view = window.viewport_size();
        // A browser can report an empty window while it is being laid out.
        let (w, h) = (
            view.width.as_f32().max(320.0),
            view.height.as_f32().max(320.0),
        );
        let [list, playing, lyrics] = self.views.map(|s| s.at);
        // After the wash the new sea comes up from below the window.
        let risen = match self.wash {
            Some((_, t)) if t >= 0.5 => ease_out((t - 0.5) * 2.0),
            _ => 1.0,
        };
        let sunk = (1.0 - risen) * h * 0.6;

        let song = &SONGS[self.song];
        let inks = self.covers[song.cover].inks;
        let image = self.covers[song.cover].image.clone();
        let (text, foam) = (inks.text.color(), inks.foam.color());

        let base = h - BAND + sunk * 0.5;
        let level = list * (h - BAND - 74.0) + playing * h * 0.53 + lyrics * h * 0.47 + sunk;
        let sea = Sea {
            w,
            h,
            level,
            base,
            clock: self.clock,
            swell: self.swell.at,
            inks,
        };
        let wave = self.waves[self.song].clone();
        let playhead = self.playhead();

        // The cover: hung on the list, afloat while playing, a buoy for lyrics.
        let wide = w >= 940.0;
        let side = 48.0;
        let column = (w * 0.27).clamp(230.0, 380.0);
        let float = (h * 0.46).min(w * 0.31);
        let buoy = float * 0.5;
        let hung = if wide {
            (side, 104.0, column)
        } else {
            (-column - 60.0, 104.0, column)
        };
        let bob = |size: f32, x: f32, sink: f32| {
            h * sink - size + sea.lift(2, x + size / 2.0) * 1.2 + sea.lift(1, x) * 0.5
        };
        let (px_, bx) = (w - side - float - w * 0.03, w - side - buoy - w * 0.02);
        let spot = |f: fn((f32, f32, f32)) -> f32| {
            list * f(hung)
                + playing * f((px_, bob(float, px_, 0.725), float))
                + lyrics * f((bx, bob(buoy, bx, 0.655), buoy))
        };
        let (cover_x, cover_y, cover_size) = (spot(|c| c.0), spot(|c| c.1) + sunk, spot(|c| c.2));

        let mut root = div()
            .id("marea")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(inks.sky.color())
            .font_family(TEXT)
            .font_weight(FontWeight::MEDIUM)
            .text_color(text);

        // ---- The list of songs --------------------------------------------
        let shown = presence(list) * risen;
        if shown > 0.0 {
            let left = if wide {
                side + column + 56.0
            } else {
                side - 16.0
            };
            let minutes = (SONGS.iter().map(|s| s.seconds).sum::<f32>() / 60.0) as u32;
            let rows = SONGS.iter().enumerate().map(|(i, s)| {
                let current = i == self.song;
                let curve = self.waves[i].clone();
                let played = if current { playhead } else { 0.0 };
                let (on, off) = (text, text.opacity(if current { 0.3 } else { 0.2 }));
                div()
                    .id(i)
                    .role(Role::Button)
                    .aria_label(format!("{}, {}", s.title, s.artists))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_4()
                    .h(px(62.0))
                    .px_4()
                    .cursor_pointer()
                    .hover(|r| r.bg(text.opacity(0.08)))
                    .on_click(cx.listener(move |this, _, _, cx| this.go_to(i, cx)))
                    .child({
                        let image = self.covers[s.cover].image.clone();
                        canvas(
                            |_, _, _| {},
                            move |b, _, window, _| sea::paint_cover(b, image, 0.0, window),
                        )
                        .size(px(44.0))
                        .flex_none()
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(17.0))
                                    .line_height(px(24.0))
                                    .font_weight(FontWeight::BOLD)
                                    .when(current, |t| {
                                        t.font_family(DISPLAY).font_weight(FontWeight::NORMAL)
                                    })
                                    .child(s.title),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(14.0))
                                    .line_height(px(20.0))
                                    .opacity(0.8)
                                    .child(s.artists),
                            ),
                    )
                    .when(w > 720.0, |row| {
                        row.child(
                            canvas(
                                |_, _, _| {},
                                move |b, _, window, _| {
                                    sea::paint_silhouette(b, &curve, played, on, off, window)
                                },
                            )
                            .w(px((w * 0.13).min(190.0)))
                            .h(px(30.0))
                            .flex_none(),
                        )
                    })
                    .child(
                        div()
                            .w(px(44.0))
                            .flex_none()
                            .text_right()
                            .text_size(px(15.0))
                            .child(clock(s.seconds)),
                    )
            });
            root = root.child(
                at(left, 92.0 + (1.0 - shown) * 40.0)
                    .id("songs")
                    .role(Role::List)
                    .right(px(side - 16.0))
                    .bottom_0()
                    .pb(px(BAND + 96.0))
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .opacity(shown)
                    .children(rows),
            );
            if wide {
                root = root.child(
                    at(side, 104.0 + column + 24.0)
                        .w(px(column))
                        .opacity(shown)
                        .child(
                            div()
                                .font_family(DISPLAY)
                                .text_size(px((column * 0.115).min(40.0)))
                                .line_height(gpui::relative(1.08))
                                .child("Costa de madrugada"),
                        )
                        .child(
                            div()
                                .mt_3()
                                .text_size(px(15.0))
                                .opacity(0.8)
                                .child(format!("{} canciones, {minutes} minutos", SONGS.len())),
                        ),
                );
            }
        }

        // ---- The song's name, as large as it can be ------------------------
        let shown = presence(playing) * risen;
        if shown > 0.0 {
            let room = px_ - side - 48.0;
            let tall = h * 0.53 - 92.0 - 86.0;
            let size = self.fit(room, tall, (h * 0.15).min(128.0), window);
            root = root.child(
                at(side, 84.0)
                    .w(px(room))
                    .h(px(h * 0.53 - 84.0 - 36.0))
                    .flex()
                    .flex_col()
                    .justify_end()
                    .opacity(shown)
                    .child(
                        div()
                            .font_family(DISPLAY)
                            .text_size(px(size))
                            .line_height(gpui::relative(1.08))
                            .child(song.title),
                    )
                    .child(
                        div()
                            .mt(px(8.0 + size * 0.14))
                            .text_size(px(20.0))
                            .line_height(px(26.0))
                            .font_weight(FontWeight::BOLD)
                            .line_clamp(2)
                            .text_ellipsis()
                            .child(song.artists),
                    ),
            );
        }

        // ---- The sea, with the cover between its waves ---------------------
        let (back, middle, near) = (sea.clone(), sea.clone(), sea.clone());
        root = root
            .child(layer(move |window| back.paint_back(0..2, window)))
            .child(layer(move |window| {
                sea::paint_cover(
                    sea::rect(cover_x, cover_y, cover_size, cover_size),
                    image,
                    0.0,
                    window,
                )
            }))
            .child(layer(move |window| middle.paint_back(2..4, window)));

        // ---- Lyrics: sung lines above water, the rest still under it --------
        let shown = presence(lyrics) * risen;
        if shown > 0.0 {
            let size = (w * 0.036).clamp(24.0, 50.0);
            let gap = size * 1.75;
            let surface = h * 0.47;
            for (i, line) in song.lyrics.iter().enumerate() {
                let away = i as f32 - self.line.at;
                let y = surface - size * 1.95
                    + away * gap
                    + if away > 0.0 {
                        size * 1.75 * away.min(1.0)
                    } else {
                        0.0
                    };
                if y < 60.0 || y > base - size {
                    continue;
                }
                let under = away.clamp(0.0, 1.0);
                let fade = if away < 0.0 {
                    1.0 - (-away * 0.55).min(0.75)
                } else {
                    1.0 - ((away - 1.0).max(0.0) * 0.3).min(0.7)
                };
                let sway = (self.clock * 1.3 + i as f32).sin() * 5.0 * under;
                let ink = if under > 0.5 {
                    inks.legible_on(sea.ink(sea.wave_at(y + size * 0.6)))
                        .color()
                } else {
                    text
                };
                let near_top = ((y - 60.0) / 50.0).clamp(0.0, 1.0);
                root = root.child(
                    at(side + sway, y)
                        .id(("line", i))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.seek((i as f32 + 0.02) / SONGS[this.song].lyrics.len() as f32, cx)
                        }))
                        .whitespace_nowrap()
                        .font_family(DISPLAY)
                        .text_size(px(size * (1.0 - 0.22 * away.abs().min(1.0))))
                        .line_height(px(size * 1.2))
                        .text_color(ink)
                        .opacity(
                            shown
                                * fade
                                * near_top
                                * (1.0 - 0.9 * (1.0 - (under * 2.0 - 1.0).abs())),
                        )
                        .child(*line),
                );
            }
        }

        // ---- The song's own wave, which is also the seek bar ---------------
        let ghost = self.hover.filter(|_| self.wash.is_none());
        let curve = wave.clone();
        let crest = |to: f32| base - sea.song_height(&wave, to, playhead);
        let (now_x, now_y) = (playhead * w, crest(playhead));
        root = root.child(layer(move |window| {
            near.paint_song(&curve, playhead, ghost, window);
            sea::paint_marker(
                now_x,
                now_y - 14.0,
                near.base + 4.0,
                near.inks.foam.color(),
                window,
            );
        }));
        let label = |to: f32, seconds: f32, strong: bool| {
            at((to * w - 26.0).clamp(8.0, w - 60.0), crest(to) - 42.0)
                .w(px(52.0))
                .h(px(26.0))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(14.0))
                .font_weight(FontWeight::BOLD)
                .bg(if strong { inks.front } else { inks.accent }.color())
                .text_color(if strong { inks.foam } else { inks.front }.color())
                .child(clock(seconds))
        };
        root = root.child(label(playhead, self.seconds, true).opacity(risen));
        if let Some(to) = ghost.filter(|to| (to - playhead).abs() * w > 56.0) {
            root = root.child(label(to, to * song.seconds, false));
        }
        root = root.child(
            at(0.0, base - 78.0)
                .id("song-wave")
                .role(Role::Slider)
                .aria_label("Posición de la canción")
                .w_full()
                .h(px(92.0))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                        this.dragging = true;
                        this.seek(e.position.x.as_f32() / w, cx);
                    }),
                )
                .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                    let to = e.position.x.as_f32() / w;
                    this.dragging &= e.pressed_button == Some(MouseButton::Left);
                    this.hover = Some(to);
                    if this.dragging {
                        this.seek(to, cx);
                    }
                    cx.notify();
                }))
                .on_hover(cx.listener(|this, over: &bool, _, cx| {
                    if !over {
                        this.hover = None;
                        cx.notify();
                    }
                })),
        );

        // ---- Controls -------------------------------------------------------
        let button = |id: &'static str, name: &'static str, icon: Icon, size: f32| {
            let main = matches!(icon, Icon::Play | Icon::Pause);
            let ink = if main { inks.front.color() } else { foam };
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(name)
                .size(px(size))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .when(main, |b| b.bg(foam))
                .hover(|b| b.bg(foam.opacity(if main { 0.88 } else { 0.16 })))
                .child(
                    canvas(
                        |_, _, _| {},
                        move |b, _, window, _| sea::paint_icon(icon, b, ink, window),
                    )
                    .size(px(size * 0.44)),
                )
        };
        let liked = self.liked[self.song];
        let named = 1.0 - presence(playing);
        root = root.child(
            at(0.0, base + 16.0)
                .w_full()
                .h(px(BAND - 28.0))
                .px(px(side - 8.0))
                .flex()
                .items_center()
                .gap_2()
                .text_color(foam)
                .opacity(risen)
                .child(
                    button("previous", "Anterior", Icon::Previous, 48.0).on_click(
                        cx.listener(|this, _, _, cx| this.go_to(this.song + SONGS.len() - 1, cx)),
                    ),
                )
                .child(
                    if self.playing {
                        button("play", "Pausar", Icon::Pause, 60.0)
                    } else {
                        button("play", "Reproducir", Icon::Play, 60.0)
                    }
                    .on_click(cx.listener(|this, _, _, cx| this.toggle(cx))),
                )
                .child(
                    button("next", "Siguiente", Icon::Next, 48.0)
                        .on_click(cx.listener(|this, _, _, cx| this.go_to(this.song + 1, cx))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .ml_4()
                        .opacity(named)
                        .child(
                            div()
                                .truncate()
                                .text_size(px(17.0))
                                .line_height(px(24.0))
                                .font_weight(FontWeight::BOLD)
                                .child(song.title),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(14.0))
                                .line_height(px(20.0))
                                .opacity(0.85)
                                .child(song.artists),
                        ),
                )
                .child(
                    button(
                        "like",
                        if liked {
                            "Quitar de favoritos"
                        } else {
                            "Añadir a favoritos"
                        },
                        Icon::Heart(liked),
                        48.0,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.liked[this.song] = !this.liked[this.song];
                        cx.notify();
                    })),
                )
                .when(w > 640.0, |bar| {
                    bar.child(
                        div()
                            .flex_none()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::BOLD)
                            .child(song.format),
                    )
                })
                .child(
                    div()
                        .ml_4()
                        .flex_none()
                        .text_size(px(15.0))
                        .child(clock(song.seconds)),
                ),
        );

        // ---- Views ----------------------------------------------------------
        let wave_clock = self.clock;
        root = root
            .child(
                at(side, 34.0)
                    .font_family(DISPLAY)
                    .text_size(px(24.0))
                    .line_height(px(32.0))
                    .child("Swell"),
            )
            .child(
                at(0.0, 30.0)
                    .left_auto()
                    .right(px(side - 12.0))
                    .flex()
                    .gap_2()
                    .children(MODES.map(|(mode, name)| {
                        let current = mode == self.mode;
                        div()
                            .id(name)
                            .role(Role::Tab)
                            .aria_label(name)
                            .relative()
                            .h(px(44.0))
                            .px_3()
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(16.0))
                            .font_weight(FontWeight::BOLD)
                            .hover(|t| t.bg(text.opacity(0.08)))
                            .on_click(cx.listener(move |this, _, _, cx| this.show(mode, cx)))
                            .child(name)
                            .when(current, |tab| {
                                tab.child(
                                    canvas(
                                        |_, _, _| {},
                                        move |b, _, window, _| {
                                            sea::paint_underline(b, wave_clock, text, window)
                                        },
                                    )
                                    .absolute()
                                    .left_3()
                                    .right_3()
                                    .bottom(px(2.0))
                                    .h(px(8.0)),
                                )
                            })
                    })),
            );

        if let Some((next, t)) = self.wash.filter(|(_, t)| *t < 0.5) {
            let inks = self.covers[SONGS[next].cover].inks;
            let wash = Sea { inks, ..sea };
            root = root.child(layer(move |window| wash.paint_wash(t * 2.0, window)));
        }
        root
    }
}

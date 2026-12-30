//! What the player is doing, how it moves from one moment to the next, and when to draw it.

use gpui::{
    Context, Entity, FocusHandle, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, RenderImage, Role, ScrollHandle, Task, Window, canvas, div, fill, prelude::*,
    px,
};
use std::{collections::HashMap, sync::Arc};
use web_time::Instant;

use crate::{
    draw::rect,
    palette::Palette,
    sea::{Art, BAND, Drop, Sea},
    songs::{SONGS, loudness},
    views::{self, Controls, Heading, SIDE, Shown, Songs, Tabs, at, clock, keep, tell},
    water::Water,
};

const CHANGE_SECONDS: f32 = 2.2;
/// A sea nobody is touching needs no more than about 60 pictures a second, whatever the screen
/// can show: on faster ones every other refresh is skipped.
const AMBIENT_SECONDS: f32 = 0.0124;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    List,
    Playing,
    Lyrics,
}

pub const MODES: [(Mode, &str); 3] = [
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
    mirrored: Arc<RenderImage>,
    /// For the list: the card reads one pixel in seven of the whole cover, which looks torn.
    small: Arc<RenderImage>,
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
    /// Shows how many pictures a second are being drawn.
    pub meter: bool,
}

/// Pictures drawn in the last second.
#[derive(Default)]
struct Meter {
    shown: bool,
    since: Option<Instant>,
    drawn: u32,
    rate: f32,
}

pub struct Marea {
    covers: HashMap<&'static str, Cover>,
    /// The sea of the covers in use: the current one and the next.
    waters: HashMap<&'static str, Water>,
    carving: HashMap<&'static str, Task<()>>,
    curves: Vec<Arc<Vec<f32>>>,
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
    /// The song that is coming, and how far the change has got, 0 to 1.
    change: Option<(usize, f32)>,
    drops: Vec<Drop>,
    hover: Option<f32>,
    dragging: bool,
    /// Whether a next picture has been asked for.
    awake: bool,
    last: Instant,
    pace: f32,
    meter: Meter,
    songs_view: Entity<Songs>,
    heading: Entity<Heading>,
    controls: Entity<Controls>,
    tabs: Entity<Tabs>,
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
        let song = start.song % SONGS.len();
        let key = SONGS[song].cover;
        let inks = covers[key].inks;
        let curves: Vec<_> = (0..SONGS.len()).map(|i| Arc::new(loudness(i))).collect();
        let shown = Shown {
            w: 0.0,
            h: 0.0,
            song,
            presence: 0.0,
            inks,
        };
        let marea = cx.weak_entity();
        let on = |m| Spring::new((start.mode == m) as u8 as f32, 5.5);
        let mut this = Self {
            waters: HashMap::from([(key, Water::carve(&inks))]),
            carving: HashMap::new(),
            liked: (0..SONGS.len()).map(|i| i % 3 == 0).collect(),
            song,
            seconds: start.seconds,
            playing: !start.paused,
            mode: start.mode,
            views: [on(Mode::List), on(Mode::Playing), on(Mode::Lyrics)],
            swell: Spring::new(if start.paused { 0.0 } else { 0.6 }, 2.4),
            line: Spring::new(line_at(song, start.seconds), 6.0),
            clock: 3.0,
            change: None,
            drops: Vec::new(),
            hover: None,
            dragging: false,
            awake: false,
            last: Instant::now(),
            pace: start.pace,
            meter: Meter {
                shown: start.meter,
                ..Default::default()
            },
            songs_view: cx.new(|_| Songs {
                shown,
                played: 0,
                marea: marea.clone(),
                covers: covers.iter().map(|(k, c)| (*k, c.small.clone())).collect(),
                curves: curves.clone(),
                scroll: ScrollHandle::new(),
            }),
            heading: cx.new(|_| Heading {
                shown,
                fits: HashMap::new(),
            }),
            controls: cx.new(|_| Controls {
                shown,
                playing: false,
                liked: false,
                marea: marea.clone(),
            }),
            tabs: cx.new(|_| Tabs {
                shown,
                mode: start.mode,
                marea,
            }),
            covers,
            curves,
            focus,
        };
        cx.observe_window_bounds(window, |this, window, cx| {
            this.tell_views(window, cx);
            cx.notify();
        })
        .detach();
        this.tell_views(window, cx);
        this.wake(window, cx);
        this
    }

    // ---- What can be asked of it ----------------------------------------------

    pub fn go_to(&mut self, song: usize, window: &mut Window, cx: &mut Context<Self>) {
        let song = song % SONGS.len();
        self.playing = true;
        match self.change {
            // Until the old sun has set, only what rises next changes.
            Some((_, t)) => self.change = Some((song, if t < 0.5 { t } else { 0.0 })),
            None if song == self.song => self.seconds = 0.0,
            None => self.change = Some((song, 0.0)),
        }
        self.prepare(song, cx);
        self.wake(window, cx);
    }

    /// Two quick presses skip two songs, not one.
    fn heading_to(&self) -> usize {
        self.change.map_or(self.song, |(song, _)| song)
    }

    pub fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go_to(self.heading_to() + 1, window, cx);
    }

    pub fn previous(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go_to(self.heading_to() + SONGS.len() - 1, window, cx);
    }

    pub fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.playing = !self.playing;
        self.wake(window, cx);
    }

    pub fn like(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.liked[self.song] = !self.liked[self.song];
        self.wake(window, cx);
    }

    pub fn show(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = mode;
        self.wake(window, cx);
    }

    pub fn seek(&mut self, to: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.seconds = to.clamp(0.0, 0.999) * SONGS[self.song].seconds;
        self.wake(window, cx);
    }

    fn nudge(&mut self, seconds: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.seek(
            self.playhead() + seconds / SONGS[self.song].seconds,
            window,
            cx,
        );
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "space" => self.toggle(window, cx),
            "right" => self.nudge(5.0, window, cx),
            "left" => self.nudge(-5.0, window, cx),
            "n" => self.next(window, cx),
            "p" => self.previous(window, cx),
            "1" => self.show(Mode::List, window, cx),
            "2" => self.show(Mode::Playing, window, cx),
            "3" => self.show(Mode::Lyrics, window, cx),
            "f" => {
                self.meter.shown = !self.meter.shown;
                self.wake(window, cx);
            }
            _ => {}
        }
    }

    /// One ring for every few points the pointer travels over the water.
    fn touch(&mut self, x: f32, y: f32, window: &mut Window, cx: &mut Context<Self>) {
        let near = self
            .drops
            .last()
            .is_some_and(|d| d.age < 0.12 || (d.x - x).abs() + (d.y - y).abs() < 26.0);
        if self.drops.len() < 8 && !near && !cx.reduce_motion() {
            self.drops.push(Drop { x, y, age: 0.0 });
            self.wake(window, cx);
        }
    }

    // ---- Time ---------------------------------------------------------------------

    /// Asks for pictures until nothing is left to move.
    fn wake(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if !self.awake {
            self.awake = true;
            self.last = Instant::now();
            cx.on_next_frame(window, Self::tick);
        }
    }

    /// Runs once per refresh of the screen, before anything is drawn.
    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let passed = self.last.elapsed().as_secs_f32();
        let touched = self.change.is_some()
            || self.dragging
            || !self.drops.is_empty()
            || self.views.iter().any(|v| v.speed != 0.0);
        if !touched && passed < AMBIENT_SECONDS {
            cx.on_next_frame(window, Self::tick);
            return;
        }
        self.last = Instant::now();
        self.awake = self.advance(passed * self.pace, cx);
        self.tell_views(window, cx);
        cx.notify();
        if self.awake {
            cx.on_next_frame(window, Self::tick);
        }
    }

    fn playhead(&self) -> f32 {
        (self.seconds / SONGS[self.song].seconds).clamp(0.0, 1.0)
    }

    /// Moves everything forward; false when nothing is left to move.
    fn advance(&mut self, passed: f32, cx: &mut Context<Self>) -> bool {
        // The song goes on behind a hidden window, but nothing leaps when it comes back.
        let dt = passed.min(0.1);
        let still = cx.reduce_motion();
        let mut moving = self.playing;
        if let Some((song, t)) = self.change {
            let next = if still { 1.0 } else { t + dt / CHANGE_SECONDS };
            let ready = self.waters.contains_key(SONGS[song].cover);
            if t < 0.5 && next >= 0.5 && !ready {
                // The new sea is still being carved: hold the dusk a little longer.
                self.change = Some((song, 0.499));
            } else {
                if t < 0.5 && next >= 0.5 {
                    self.song = song;
                    self.seconds = 0.0;
                    self.line = Spring::new(0.0, self.line.stiffness);
                    self.prepare(song + 1, cx);
                }
                self.change = (next < 1.0).then_some((song, next));
            }
            moving = true;
        } else if self.playing {
            self.seconds += passed;
            if self.seconds >= SONGS[self.song].seconds {
                let next = (self.song + 1) % SONGS.len();
                self.change = Some((next, 0.0));
                self.prepare(next, cx);
            }
        }
        for (i, spring) in self.views.iter_mut().enumerate() {
            let target = (MODES[i].0 == self.mode) as u8 as f32;
            if still {
                *spring = Spring::new(target, spring.stiffness);
            }
            moving |= spring.step(target, dt);
        }
        let voice = {
            let curve = &self.curves[self.song];
            curve[(self.playhead() * (curve.len() - 1) as f32) as usize]
        };
        let swell = if !self.playing || still {
            0.0
        } else {
            0.45 + voice * 0.75
        };
        moving |= self.swell.step(swell, dt);
        moving |= self.line.step(line_at(self.song, self.seconds), dt);
        if !still {
            self.clock += dt * self.swell.at.min(1.0);
        }
        for drop in &mut self.drops {
            drop.age += dt;
        }
        self.drops.retain(|d| d.age < Drop::LIFE);
        moving || !self.drops.is_empty()
    }

    /// Has a song's sea carved away from the window's thread, and forgets the ones not in use.
    fn prepare(&mut self, song: usize, cx: &mut Context<Self>) {
        let key = SONGS[song % SONGS.len()].cover;
        if self.waters.contains_key(key) || self.carving.contains_key(key) {
            return;
        }
        let inks = self.covers[key].inks;
        let carved = cx.background_spawn(async move { Water::carve(&inks) });
        let task = cx.spawn(async move |this, cx| {
            let water = carved.await;
            let _ = this.update(cx, |this, cx| {
                this.waters.insert(key, water);
                this.carving.remove(key);
                let near = [this.song, this.heading_to(), this.song + 1]
                    .map(|i| SONGS[i % SONGS.len()].cover);
                let old: Vec<_> = this
                    .waters
                    .keys()
                    .filter(|k| **k != key && !near.contains(*k))
                    .copied()
                    .collect();
                for water in old.iter().filter_map(|k| this.waters.remove(k)) {
                    for picture in water.pictures() {
                        cx.drop_image(picture, None);
                    }
                }
            });
        });
        self.carving.insert(key, task);
    }

    /// How far the sun is below its place while the song changes: 1 is fully set.
    fn set(&self) -> f32 {
        let Some((_, t)) = self.change else {
            return 0.0;
        };
        let t = 1.0 - (t * 2.0 - 1.0).abs();
        t * t * (3.0 - 2.0 * t)
    }

    /// How much of the new song's colours has arrived. They come as dusk falls.
    fn dusk(&self) -> Option<(usize, f32)> {
        self.change.filter(|(_, t)| *t < 0.5).map(|(song, t)| {
            let t = ((t - 0.25) / 0.25).clamp(0.0, 1.0);
            (song, t * t * (3.0 - 2.0 * t))
        })
    }

    fn inks(&self) -> Palette {
        let here = self.covers[SONGS[self.song].cover].inks;
        self.dusk().map_or(here, |(song, t)| {
            here.mix(&self.covers[SONGS[song].cover].inks, t)
        })
    }

    // ---- Picture --------------------------------------------------------------------

    fn sea(&self, window: &Window) -> Sea {
        let view = window.viewport_size();
        // A browser can report an empty window while it is being laid out.
        let (w, h) = (
            view.width.as_f32().max(320.0),
            view.height.as_f32().max(320.0),
        );
        let [list, now, lyrics] = self.views.map(|s| s.at);
        let base = h - BAND;
        let column = views::column_width(w, h);
        // On whole pixels, or the water's rows would blur into each other.
        let level = (list * (base - 92.0) + now * h * 0.57 + lyrics * h * 0.46).round();
        let (big, small) = ((h * 0.36).min(w * 0.24), (h * 0.2).min(w * 0.14));
        // The sun goes down as the song goes by.
        let sinking = -0.62 + 0.9 * self.playhead();
        let hung = if views::wide(w) {
            SIDE + column / 2.0
        } else {
            -column
        };
        let radius = (list * column / 2.0 + now * big + lyrics * small).max(8.0);
        let x = list * hung + now * w * 0.7 + lyrics * w * 0.83;
        let y = list * (100.0 + column / 2.0)
            + now * (h * 0.57 + big * sinking)
            + lyrics * (h * 0.46 + small * sinking);
        let away = (level - (y - radius) + 12.0).max(0.0);
        Sea {
            w,
            h,
            level,
            base,
            clock: self.clock,
            swell: self.swell.at.clamp(0.0, 1.3),
            calm: lyrics.clamp(0.0, 1.0),
            playhead: self.playhead(),
            sun: (x, y + self.set() * away),
            radius,
            round: (now + lyrics).clamp(0.0, 1.0),
            glow: (now + lyrics * 0.8).clamp(0.0, 1.0),
            inks: self.inks(),
        }
    }

    /// Words leave before the sun does and come back after it.
    fn risen(&self) -> f32 {
        (1.0 - self.set() * 1.6).max(0.0)
    }

    /// Passes on what each view shows; the ones it does not change keep their drawing.
    fn tell_views(&mut self, window: &Window, cx: &mut Context<Self>) {
        let view = window.viewport_size();
        let risen = self.risen();
        let [list, now, _] = self.views.map(|s| presence(s.at));
        let shown = |presence| Shown {
            w: view.width.as_f32().max(320.0),
            h: view.height.as_f32().max(320.0),
            song: self.song,
            presence,
            inks: self.inks(),
        };
        if list > 0.0 {
            let played = (self.playhead() * 40.0) as u32;
            tell(&self.songs_view, shown(list * risen), |v| &mut v.shown, cx);
            tell(&self.songs_view, played, |v| &mut v.played, cx);
        }
        if now > 0.0 {
            tell(&self.heading, shown(now * risen), |v| &mut v.shown, cx);
        }
        let named = shown((1.0 - now) * risen);
        let liked = self.liked[self.song];
        tell(&self.controls, named, |v| &mut v.shown, cx);
        tell(&self.controls, self.playing, |v| &mut v.playing, cx);
        tell(&self.controls, liked, |v| &mut v.liked, cx);
        tell(&self.tabs, shown(1.0), |v| &mut v.shown, cx);
        tell(&self.tabs, self.mode, |v| &mut v.mode, cx);
    }

    fn art(&self, song: usize) -> Option<Art> {
        let cover = &self.covers[SONGS[song].cover];
        Some(Art {
            cover: cover.image.clone(),
            mirrored: cover.mirrored.clone(),
            water: self.waters.get(SONGS[song].cover)?.clone(),
        })
    }

    fn count(&mut self) -> f32 {
        let since = *self.meter.since.get_or_insert_with(Instant::now);
        self.meter.drawn += 1;
        let passed = since.elapsed().as_secs_f32();
        if passed >= 1.0 {
            self.meter.rate = self.meter.drawn as f32 / passed;
            self.meter.drawn = 0;
            self.meter.since = Some(Instant::now());
            if self.meter.shown {
                eprintln!("{:.1} pictures a second", self.meter.rate);
            }
        }
        self.meter.rate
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
    let listed = image::imageops::thumbnail(&picture, 88, 88);
    let image = |p| Arc::new(RenderImage::new(vec![image::Frame::new(p)]));
    let mut mirrored = image::imageops::flip_vertical(&picture);
    for pixel in mirrored.pixels_mut() {
        pixel[3] = (pixel[3] as f32 * 0.82) as u8;
    }
    Some(Cover {
        image: image(picture),
        mirrored: image(mirrored),
        small: image(listed),
        inks: Palette::from_pixels(&pixels),
    })
}

/// Which lyric line is being sung.
fn line_at(song: usize, seconds: f32) -> f32 {
    let song = &SONGS[song];
    let count = song.lyrics.len();
    ((seconds / song.seconds * count as f32) as usize).min(count - 1) as f32
}

/// Views fade in the second half of their way in, so two never overlap.
fn presence(spring: f32) -> f32 {
    (spring * 2.0 - 1.0).clamp(0.0, 1.0)
}

fn layer(paint: impl FnOnce(&mut Window) + 'static) -> gpui::Div {
    div()
        .absolute()
        .size_full()
        .child(canvas(|_, _, _| {}, move |_, _, window, _| paint(window)).size_full())
}

impl Render for Marea {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sea = self.sea(window);
        let Sea {
            w,
            h,
            level,
            base,
            playhead,
            inks,
            ..
        } = sea;
        let risen = self.risen();
        let [list, now, words] = self.views.map(|s| presence(s.at));
        let ghost = self.hover.filter(|_| self.change.is_none());
        let curve = self.curves[self.song].clone();

        let mut root = div()
            .id("marea")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, window, cx| {
                let (x, y) = (e.position.x.as_f32(), e.position.y.as_f32());
                if y > level + 6.0 && y < base - 80.0 {
                    this.touch(x, y, window, cx);
                }
            }))
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(inks.sky.color())
            .font_family(views::TEXT)
            .font_weight(FontWeight::MEDIUM)
            .text_color(inks.text.color());

        // ---- The picture -----------------------------------------------------
        if let Some(art) = self.art(self.song) {
            let paint = |part: fn(&Sea, &Art, &mut Window)| {
                let (sea, art) = (sea.clone(), art.clone());
                layer(move |window| part(&sea, &art, window))
            };
            let sky = sea.sun.1 - sea.radius < level;
            let glow = |part| paint(part).opacity(sea.glow);
            root = root
                .when(sky && sea.glow > 0.0, |r| r.child(glow(Sea::paint_glow)))
                .when(sky, |r| r.child(paint(Sea::paint_sun)))
                .child(paint(Sea::paint_surface))
                .when(sea.glow > 0.0, |r| r.child(glow(Sea::paint_mirrored_glow)))
                .child(paint(Sea::paint_mirrored_sun));
        }
        if let Some((song, t)) = self.dusk().filter(|(_, t)| *t > 0.0)
            && let Some(art) = self.art(song)
        {
            // The new sea comes in over the old one, whose sun is already gone.
            let sea = Sea {
                sun: (sea.sun.0, -h * 4.0),
                ..sea.clone()
            };
            root = root.child(
                layer(move |window| {
                    sea.paint_surface(&art, window);
                    sea.paint_mirrored_sun(&art, window);
                })
                .opacity(t),
            );
        }
        {
            let (sea, drops, curve) = (sea.clone(), self.drops.clone(), curve.clone());
            root = root.child(layer(move |window| {
                sea.paint_sparks(window);
                sea.paint_drops(&drops, window);
                sea.paint_song(&curve, ghost, window);
            }));
        }

        // ---- Words -------------------------------------------------------------
        if list * risen > 0.0 {
            root = root.child(keep(&self.songs_view));
        }
        if now * risen > 0.0 {
            root = root.child(keep(&self.heading));
        }
        if words * risen > 0.0 {
            let line = self.line.at;
            root = root.children(views::lyrics(&sea, self.song, line, words * risen, cx));
        }

        // ---- The song's wave is the seek bar --------------------------------------
        let crest = |to: f32| base - sea.song_height(&curve, to);
        let (now_x, now_y) = (playhead * w, crest(playhead));
        let foam = inks.foam.color();
        root = root.child(
            layer(move |window| {
                let x = (now_x - 1.0).clamp(0.0, w - 2.0);
                window.paint_quad(fill(
                    rect(x, now_y - 14.0, 2.0, base + 4.0 - now_y + 14.0),
                    foam,
                ));
            })
            .opacity(risen),
        );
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
            root = root.child(label(to, to * SONGS[self.song].seconds, false));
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
                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                        this.dragging = true;
                        this.seek(e.position.x.as_f32() / w, window, cx);
                    }),
                )
                .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, window, cx| {
                    let to = e.position.x.as_f32() / w;
                    this.dragging &= e.pressed_button == Some(MouseButton::Left);
                    this.hover = Some(to);
                    if this.dragging {
                        this.seek(to, window, cx);
                    }
                    cx.notify();
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, _| this.dragging = false),
                )
                .on_hover(cx.listener(|this, over: &bool, _, cx| {
                    if !over {
                        this.hover = None;
                        this.dragging = false;
                        cx.notify();
                    }
                })),
        );

        root = root.child(keep(&self.controls)).child(keep(&self.tabs));
        let rate = self.count();
        if self.meter.shown {
            root = root.child(
                at(SIDE + 92.0, 40.0)
                    .text_size(px(14.0))
                    .line_height(px(22.0))
                    .child(format!("{rate:.0} cuadros por segundo")),
            );
        }
        root
    }
}

//! Everything drawn by hand: waves, the song's own wave, and the icons.

use gpui::{
    Background, Bounds, ContentMask, Corners, Hsla, PathBuilder, Pixels, Point, RenderImage,
    Window, fill, point, px, size,
};
use std::{f32::consts::TAU, sync::Arc};

use crate::palette::{Ink, Palette};

pub const BACK_WAVES: usize = 4;

fn pt(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds {
        origin: pt(x, y),
        size: size(px(w), px(h)),
    }
}

/// One moment of the sea, in window coordinates.
#[derive(Clone)]
pub struct Sea {
    pub w: f32,
    pub h: f32,
    /// Height of the horizon.
    pub level: f32,
    /// Where the song's wave stands.
    pub base: f32,
    /// Seconds of movement so far; stops while paused.
    pub clock: f32,
    /// 0 is a flat calm, 1 is a song at full voice.
    pub swell: f32,
    pub inks: Palette,
}

struct Wave {
    y: f32,
    height: f32,
    length: f32,
    phase: f32,
}

impl Sea {
    fn wave(&self, i: usize) -> Wave {
        let near = i as f32 / (BACK_WAVES - 1) as f32;
        let depth = (self.base - 34.0 - self.level).max(24.0);
        let drift = [0.16, -0.21, 0.27, -0.34][i];
        Wave {
            y: self.level + depth * near.powf(1.25) * 0.86,
            height: (9.0 + 15.0 * near)
                * (0.35 + 0.65 * self.swell)
                * (depth / 220.0).clamp(0.45, 1.0),
            length: 250.0 + 170.0 * near,
            phase: self.clock * drift * 2.2 + i as f32 * 1.9,
        }
    }

    pub fn ink(&self, i: usize) -> Ink {
        let Palette {
            sky, mid, front, ..
        } = self.inks;
        match i {
            0 => sky.mix(mid, 0.55),
            1 => mid,
            2 => mid.mix(front, 0.42),
            _ => mid.mix(front, 0.74),
        }
    }

    /// The nearest wave that covers height `y`.
    pub fn wave_at(&self, y: f32) -> usize {
        (0..BACK_WAVES)
            .rev()
            .find(|i| self.wave(*i).y <= y)
            .unwrap_or(0)
    }

    /// How far a float at `x` is lifted by wave `i`.
    pub fn lift(&self, i: usize, x: f32) -> f32 {
        let w = self.wave(i);
        -w.height * 0.8 * (x / w.length * TAU + w.phase).cos()
    }

    /// Trochoidal like real swell: sharp crests, wide troughs.
    fn crest(&self, wave: &Wave, dy: f32, squash: f32) -> Vec<Point<Pixels>> {
        let k = TAU / wave.length;
        let mut points = Vec::new();
        let mut x = -60.0;
        while x < self.w + 70.0 {
            let set = 1.0 + 0.4 * (x * 0.0031 - wave.phase * 0.4).sin();
            let a = wave.height * set * squash;
            let turn = k * x + wave.phase;
            points.push(pt(x - a * 0.95 * turn.sin(), wave.y + dy - a * turn.cos()));
            x += 9.0;
        }
        points
    }

    pub fn paint_back(&self, which: std::ops::Range<usize>, window: &mut Window) {
        for i in which {
            let wave = self.wave(i);
            let ink = self.ink(i);
            body(
                &self.crest(&wave, 0.0, 1.0),
                self.h,
                ink.color().into(),
                window,
            );
            // Contour lines under the crest, as a woodcut would carve them.
            let light = if i == 1 {
                self.inks.accent
            } else {
                ink.mix(self.inks.foam, 0.5)
            };
            let gap = 7.0 + 3.0 * i as f32;
            for (n, thick) in [2.6, 1.7, 1.0].into_iter().enumerate() {
                let n = n as f32 + 1.0;
                stroke(
                    &self.crest(&wave, gap * n, 1.0 - 0.13 * n),
                    thick,
                    light.color().opacity(0.95 - 0.22 * n),
                    window,
                );
            }
        }
    }

    /// Height of the song's wave above its base, at 0..1 of the song.
    pub fn song_height(&self, loudness: &[f32], at: f32, playhead: f32) -> f32 {
        let f = at.clamp(0.0, 1.0) * (loudness.len() - 1) as f32;
        let (i, t) = (f as usize, f.fract());
        let value = loudness[i] + (loudness[(i + 1).min(loudness.len() - 1)] - loudness[i]) * t;
        let near = (-((at - playhead) * self.w / 46.0).powi(2)).exp();
        let beat = (self.clock * TAU * 1.9).sin() * 0.5 + 0.5;
        value * 66.0
            + near * self.swell * (4.0 + 7.0 * beat)
            + (at * 60.0 + self.clock * 2.0).sin() * 1.6 * self.swell
    }

    /// The song itself: its loudness is the wave, and the played part is inked.
    pub fn paint_song(
        &self,
        loudness: &[f32],
        playhead: f32,
        ghost: Option<f32>,
        window: &mut Window,
    ) {
        let steps = (self.w / 6.0) as usize;
        let points: Vec<_> = (0..=steps)
            .map(|i| {
                let at = i as f32 / steps as f32;
                pt(
                    at * self.w,
                    self.base - self.song_height(loudness, at, playhead),
                )
            })
            .collect();
        let x = playhead * self.w;
        let part = |from: f32, to: f32, ink: Hsla, window: &mut Window| {
            let mask = ContentMask {
                bounds: rect(from, 0.0, (to - from).max(0.0), self.h),
            };
            window.with_content_mask(Some(mask), |window| {
                body(&points, self.h, ink.into(), window)
            });
        };
        let ahead = self.inks.sky.mix(self.inks.mid, 0.28);
        part(x, self.w, ahead.color(), window);
        part(0.0, x, self.inks.accent.color(), window);
        if let Some(ghost) = ghost {
            let gx = ghost * self.w;
            part(
                x.min(gx),
                x.max(gx),
                self.inks.accent.mix(ahead, 0.5).color(),
                window,
            );
        }

        // The nearest wave: controls float on it.
        let near = Wave {
            y: self.base,
            height: 5.0 * (0.3 + 0.7 * self.swell),
            length: 520.0,
            phase: self.clock * 0.5,
        };
        body(
            &self.crest(&near, 0.0, 1.0),
            self.h,
            self.inks.front.color().into(),
            window,
        );
    }

    /// The new song's ink washing over the old one.
    pub fn paint_wash(&self, progress: f32, window: &mut Window) {
        let front = Wave {
            y: self.h + 60.0 - (self.h + 140.0) * progress,
            height: 34.0,
            length: 460.0,
            phase: progress * 5.0,
        };
        let under = Wave {
            y: front.y - 26.0,
            phase: progress * -4.0,
            length: 380.0,
            height: 30.0,
        };
        body(
            &self.crest(&under, 0.0, 1.0),
            self.h,
            self.inks.accent.color().into(),
            window,
        );
        body(
            &self.crest(&front, 0.0, 1.0),
            self.h,
            self.inks.sky.color().into(),
            window,
        );
    }
}

fn smooth(builder: &mut PathBuilder, points: &[Point<Pixels>]) {
    for pair in points.windows(2) {
        let middle = pt(
            (pair[0].x + pair[1].x).as_f32() / 2.0,
            (pair[0].y + pair[1].y).as_f32() / 2.0,
        );
        builder.curve_to(middle, pair[0]);
    }
    if let Some(last) = points.last() {
        builder.line_to(*last);
    }
}

fn body(top: &[Point<Pixels>], bottom: f32, ink: Background, window: &mut Window) {
    let (Some(first), Some(last)) = (top.first(), top.last()) else {
        return;
    };
    let mut b = PathBuilder::fill();
    b.move_to(*first);
    smooth(&mut b, top);
    b.line_to(point(last.x, px(bottom + 2.0)));
    b.line_to(point(first.x, px(bottom + 2.0)));
    b.close();
    if let Ok(path) = b.build() {
        window.paint_path(path, ink);
    }
}

fn stroke(points: &[Point<Pixels>], width: f32, ink: Hsla, window: &mut Window) {
    let Some(first) = points.first() else { return };
    let mut b = PathBuilder::stroke(px(width));
    b.move_to(*first);
    smooth(&mut b, points);
    if let Ok(path) = b.build() {
        window.paint_path(path, ink);
    }
}

/// A track's loudness as a small silhouette for its row.
pub fn paint_silhouette(
    b: Bounds<Pixels>,
    loudness: &[f32],
    played: f32,
    on: Hsla,
    off: Hsla,
    window: &mut Window,
) {
    let (x, y) = (b.origin.x.as_f32(), b.origin.y.as_f32());
    let (w, h) = (b.size.width.as_f32(), b.size.height.as_f32());
    let mut top = vec![pt(x, y + h)];
    top.extend((0..=40).map(|i| {
        let at = i as f32 / 40.0;
        let v = loudness[(at * (loudness.len() - 1) as f32) as usize];
        pt(x + at * w, y + h - 2.0 - v * (h - 2.0))
    }));
    top.push(pt(x + w, y + h));
    let split = x + w * played;
    for (from, to, ink) in [(split, x + w, off), (x, split, on)] {
        let mask = ContentMask {
            bounds: rect(from, y, (to - from).max(0.0), h),
        };
        window.with_content_mask(Some(mask), |window| {
            body(&top, y + h - 2.0, ink.into(), window)
        });
    }
}

/// The small wave under the current view's name.
pub fn paint_underline(b: Bounds<Pixels>, clock: f32, ink: Hsla, window: &mut Window) {
    let (x, y) = (
        b.origin.x.as_f32(),
        b.origin.y.as_f32() + b.size.height.as_f32() / 2.0,
    );
    let points: Vec<_> = (0..=(b.size.width.as_f32() / 2.0) as usize)
        .map(|i| {
            pt(
                x + i as f32 * 2.0,
                y + (i as f32 * 0.42 + clock * 2.0).sin() * 2.4,
            )
        })
        .collect();
    stroke(&points, 2.5, ink, window);
}

pub fn paint_cover(b: Bounds<Pixels>, image: Arc<RenderImage>, radius: f32, window: &mut Window) {
    // Only fails without room in the GPU's atlas; the next frame tries again.
    let _ = window.paint_image(b, b, Corners::all(px(radius)), image, 0, false);
}

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Play,
    Pause,
    Previous,
    Next,
    Heart(bool),
}

pub fn paint_icon(icon: Icon, b: Bounds<Pixels>, ink: Hsla, window: &mut Window) {
    let c = b.center();
    let (cx, cy, s) = (c.x.as_f32(), c.y.as_f32(), b.size.width.as_f32() / 24.0);
    let p = |x: f32, y: f32| pt(cx + (x - 12.0) * s, cy + (y - 12.0) * s);
    let mut shape = |points: &[(f32, f32)]| {
        let mut path = PathBuilder::fill();
        path.add_polygon(
            &points.iter().map(|(x, y)| p(*x, *y)).collect::<Vec<_>>(),
            true,
        );
        if let Ok(path) = path.build() {
            window.paint_path(path, ink);
        }
    };
    match icon {
        Icon::Play => shape(&[(7.0, 3.5), (20.5, 12.0), (7.0, 20.5)]),
        Icon::Pause => {
            shape(&[(5.5, 4.0), (10.0, 4.0), (10.0, 20.0), (5.5, 20.0)]);
            shape(&[(14.0, 4.0), (18.5, 4.0), (18.5, 20.0), (14.0, 20.0)]);
        }
        Icon::Previous => {
            shape(&[(19.0, 5.0), (8.0, 12.0), (19.0, 19.0)]);
            shape(&[(5.0, 5.0), (7.6, 5.0), (7.6, 19.0), (5.0, 19.0)]);
        }
        Icon::Next => {
            shape(&[(5.0, 5.0), (16.0, 12.0), (5.0, 19.0)]);
            shape(&[(16.4, 5.0), (19.0, 5.0), (19.0, 19.0), (16.4, 19.0)]);
        }
        Icon::Heart(full) => {
            let mut path = if full {
                PathBuilder::fill()
            } else {
                PathBuilder::stroke(px(2.0 * s))
            };
            path.move_to(p(12.0, 20.0));
            path.cubic_bezier_to(p(12.0, 7.0), p(-3.0, 10.5), p(6.0, -0.5));
            path.cubic_bezier_to(p(12.0, 20.0), p(18.0, -0.5), p(27.0, 10.5));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, ink);
            }
        }
    }
}

/// The hairline from the pointer or the playhead down to the song's wave.
pub fn paint_marker(x: f32, top: f32, bottom: f32, ink: Hsla, window: &mut Window) {
    window.paint_quad(fill(rect(x - 1.0, top, 2.0, (bottom - top).max(0.0)), ink));
}

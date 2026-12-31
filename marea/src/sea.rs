//! The picture behind everything: the cover as a sun, the water it sets in, and the song's wave.
//!
//! It is made only of things GPUI hands to the graphics card in bulk: thin rows of a few
//! textures, rounded rectangles and a handful of curves. No shader of our own is needed, so it
//! draws the same on Vulkan, Metal, DirectX and in a browser.

use gpui::{
    Background, Bounds, ContentMask, Corners, Hsla, PathBuilder, Pixels, Point, RenderImage,
    Window, fill, linear_color_stop, linear_gradient, px,
};
use std::{f32::consts::TAU, sync::Arc};

use crate::{
    draw::{bands, body, pt, rect},
    palette::{Ink, Palette},
    water::{self, Water},
    wave,
};

/// Height of the nearest wave, which holds the controls.
pub const BAND: f32 = 118.0;
/// The water is wider than the window by this much on each side, to slide without a gap.
const SPARE: f32 = 90.0;
/// The water is drawn in rows this tall, thinner at the horizon, where the waves are.
const ROWS: (f32, f32) = (2.0, 4.0);
const HORIZON: f32 = 48.0;

/// The pointer wets a finger: a ring that opens on the water.
#[derive(Clone, Copy)]
pub struct Drop {
    pub x: f32,
    pub y: f32,
    pub age: f32,
}

impl Drop {
    pub const LIFE: f32 = 1.8;
}

/// One moment of the picture, in window coordinates.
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
    /// How much the water steps back for the lyrics.
    pub calm: f32,
    pub playhead: f32,
    /// Where the song beats, and how many of its seconds have gone by.
    pub beat: Arc<Vec<u8>>,
    pub seconds: f32,
    pub sun: (f32, f32),
    pub radius: f32,
    /// 0 is the square cover of the list, 1 is a sun.
    pub round: f32,
    /// How strong the light around the sun is.
    pub glow: f32,
    pub inks: Palette,
}

/// The parts that are textures.
#[derive(Clone)]
pub struct Art {
    pub cover: Arc<RenderImage>,
    /// The cover upside down, as the water shows it.
    pub mirrored: Arc<RenderImage>,
    pub water: Water,
}

impl Sea {
    /// The square around the sun, or around its reflection, and the radius of its corners.
    fn disc(&self, y: f32) -> (Bounds<Pixels>, Pixels) {
        let r = self.radius;
        (
            rect(self.sun.0 - r, y - r, r * 2.0, r * 2.0),
            px(r * self.round),
        )
    }

    fn halo(&self, y: f32) -> Bounds<Pixels> {
        let r = self.radius * water::GLOW * (1.0 + 0.025 * self.swell * (self.clock * 1.7).sin());
        rect(self.sun.0 - r, y - r, r * 2.0, r * 2.0)
    }

    fn in_the_sky(&self, window: &mut Window, paint: impl FnOnce(&mut Window)) {
        let bounds = rect(0.0, 0.0, self.w, self.level + 1.0);
        window.with_content_mask(Some(ContentMask { bounds }), paint);
    }

    pub fn paint_glow(&self, art: &Art, window: &mut Window) {
        self.in_the_sky(window, |window| {
            image(self.halo(self.sun.1), px(0.0), &art.water.glow, window)
        });
    }

    pub fn paint_sun(&self, art: &Art, window: &mut Window) {
        let (bounds, corner) = self.disc(self.sun.1);
        self.in_the_sky(window, |window| image(bounds, corner, &art.cover, window));
    }

    fn force(&self) -> f32 {
        0.55 + 0.45 * self.swell.min(1.2)
    }

    /// Where the last row of water is: the nearest wave hides the rest.
    fn foot(&self) -> f32 {
        self.base + 8.0
    }

    /// One sheet of water, sliding `far` as it comes near. Each pass over the water is one
    /// layer, and the rows of a layer never overlap, so the graphics card draws it in one go.
    fn paint_sheet(&self, which: f32, far: f32, sheet: &Arc<RenderImage>, window: &mut Window) {
        let tall = (self.h - self.level).max(self.h * 0.43);
        let force = self.force();
        window.paint_layer(|window| {
            self.rows(self.level, self.foot(), window, |y, depth, window| {
                let dx = water::slide(depth, self.clock, which) * (3.0 + far * depth) * force;
                let dy = (water::distance(depth) * 0.8 - self.clock * 0.9 + which).sin()
                    * (0.4 + 5.0 * depth)
                    * force;
                // Never above the first row: the horizon stays a straight line.
                let top = (self.level + dy.min(y - self.level)).max(self.level - 8.0);
                let bounds = rect(dx - SPARE, top, self.w + SPARE * 2.0, tall + 10.0);
                image(bounds, px(0.0), sheet, window);
            });
        });
    }

    /// Something in the sky as the water shows it, each row pushed aside by the swell.
    fn paint_reflection(
        &self,
        bounds: Bounds<Pixels>,
        corner: Pixels,
        picture: &Arc<RenderImage>,
        window: &mut Window,
    ) {
        let force = self.force();
        let from = bounds.top().as_f32().max(self.level);
        let to = bounds.bottom().as_f32().min(self.foot());
        window.paint_layer(|window| {
            self.rows(from, to, window, |y, depth, window| {
                let slide = water::slide(depth, self.clock * 1.6, 2.0);
                let mut bounds = bounds;
                bounds.origin.x += px(slide * (3.0 + 46.0 * depth) * force);
                // Nothing is drawn beside the disc: see-through pixels cost as much as others.
                let far = (y - bounds.center().y.as_f32()).abs() - ROWS.1;
                let reach = bounds.size.width.as_f32() / 2.0;
                let half = (reach * reach - far.max(0.0).powi(2)).max(0.0).sqrt() + 2.0;
                let half = if self.round < 1.0 { reach } else { half };
                let x = bounds.center().x.as_f32();
                let disc = rect(x - half, y, half * 2.0, ROWS.1);
                window.with_content_mask(Some(ContentMask { bounds: disc }), |window| {
                    image(bounds, corner, picture, window);
                });
            });
        });
    }

    fn mirrored_sun(&self) -> f32 {
        self.level + (self.level - self.sun.1) / 0.94
    }

    pub fn paint_surface(&self, art: &Art, window: &mut Window) {
        self.paint_sheet(0.0, 34.0, &art.water.sheet, window);
    }

    pub fn paint_mirrored_glow(&self, art: &Art, window: &mut Window) {
        let halo = self.halo(self.mirrored_sun());
        self.paint_reflection(halo, px(0.0), &art.water.glow, window);
    }

    /// The sun's reflection, under the crests of the second sheet, which tear it.
    pub fn paint_mirrored_sun(&self, art: &Art, window: &mut Window) {
        let (bounds, corner) = self.disc(self.mirrored_sun());
        self.paint_reflection(bounds, corner, &art.mirrored, window);
        self.paint_sheet(1.0, -46.0, &art.water.crests, window);
        if self.calm > 0.0 {
            // Still water, so that the lyrics can be read on it.
            let veil = |depth: f32, at: f32| {
                let ink = self.inks.water(depth).color();
                linear_color_stop(ink.opacity(0.72 * self.calm), at)
            };
            let bounds = rect(0.0, self.level, self.w, self.foot() - self.level);
            let ink = linear_gradient(180.0, veil(0.1, 0.0), veil(0.7, 1.0));
            window.paint_quad(fill(bounds, ink));
        }
    }

    /// Runs `paint` once per row from `top` to `bottom`, clipped to that row.
    fn rows(
        &self,
        top: f32,
        bottom: f32,
        window: &mut Window,
        mut paint: impl FnMut(f32, f32, &mut Window),
    ) {
        let room = (self.h - self.level).max(self.h * 0.43);
        // Whole pixels from the horizon down, so that two rows never share one.
        let mut y = self.level;
        while y < bottom {
            let tall = if y - self.level < HORIZON {
                ROWS.0
            } else {
                ROWS.1
            };
            if y + tall > top {
                let depth = ((y - self.level) / room).clamp(0.0, 1.0);
                let bounds = rect(0.0, y, self.w, tall);
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    paint(y, depth, window)
                });
            }
            y += tall;
        }
    }

    /// Light on the crests under the sun.
    pub fn paint_sparks(&self, window: &mut Window) {
        let strength = self.glow * (1.0 - 0.72 * self.calm);
        if strength <= 0.01 {
            return;
        }
        let room = self.h - self.level;
        let foam = self.inks.brightest().color();
        window.paint_layer(|window| {
            for (deep, side, phase) in water::sparks() {
                let depth = 0.03 + 0.6 * deep;
                let shine = (self.clock * (1.1 + side) + phase).sin() * (0.6 + 0.4 * self.swell);
                if shine < 0.25 {
                    continue;
                }
                let spread = self.radius * (0.35 + 0.8 * depth);
                let x = self.sun.0
                    + (side - 0.5) * 2.0 * spread
                    + water::slide(depth, self.clock, 1.0) * 30.0 * depth;
                let (wide, tall) = ((6.0 + 60.0 * depth) * shine, 1.4 + 4.0 * depth);
                let bounds = rect(x - wide / 2.0, self.level + depth * room, wide, tall);
                let ink = foam.opacity(strength * (0.9 - 0.7 * (side - 0.5).abs()));
                window.paint_quad(fill(bounds, ink).corner_radii(px(tall / 2.0)));
            }
        });
    }

    pub fn paint_drops(&self, drops: &[Drop], window: &mut Window) {
        for drop in drops {
            let depth = ((drop.y - self.level) / (self.h - self.level)).clamp(0.0, 1.0);
            let left = 1.0 - drop.age / Drop::LIFE;
            for (n, late) in [0.0, 0.22, 0.44].into_iter().enumerate() {
                let age = drop.age - late;
                if age <= 0.0 {
                    continue;
                }
                let rx = 8.0 + age * 105.0;
                let ry = rx * (0.2 + 0.2 * depth);
                let ink = if n == 1 {
                    self.inks.water(depth).mix(self.inks.front, 0.4)
                } else {
                    self.inks.crest(depth)
                };
                ellipse(
                    drop.x,
                    drop.y,
                    rx,
                    ry,
                    (1.0 + 2.4 * depth) * left + 0.4,
                    ink.color().opacity(left),
                    window,
                );
            }
        }
    }

    /// Height of the song's wave above its base, at 0..1 of the song.
    pub fn song_height(&self, loudness: &[f32], at: f32) -> f32 {
        let f = at.clamp(0.0, 1.0) * (loudness.len() - 1) as f32;
        let (i, t) = (f as usize, f.fract());
        let value = loudness[i] + (loudness[(i + 1).min(loudness.len() - 1)] - loudness[i]) * t;
        // Each beat lifts the water where the song goes, and runs away from there in waves.
        let far = ((at - self.playhead) * self.w).abs();
        let near = (-(far / 46.0).powi(2)).exp();
        let beat = wave::beat_at(&self.beat, self.seconds - far / 300.0);
        value * 66.0
            + self.swell.min(1.0) * (4.0 * near + 23.0 * beat * (-far / 320.0).exp())
            + (at * 60.0 + self.clock * 2.0).sin() * 1.6 * self.swell
    }

    /// The song itself: its loudness is the wave, and the played part is inked.
    pub fn paint_song(&self, loudness: &[f32], ghost: Option<f32>, window: &mut Window) {
        let steps = (self.w / 10.0) as usize;
        let points: Vec<_> = (0..=steps)
            .map(|i| {
                let at = i as f32 / steps as f32;
                pt(at * self.w, self.base - self.song_height(loudness, at))
            })
            .collect();
        let x = self.playhead * self.w;
        let foot = self.base + 8.0;
        let part = |from: f32, to: f32, ink: Hsla, window: &mut Window| {
            let mask = ContentMask {
                bounds: rect(from, 0.0, (to - from).max(0.0), self.h),
            };
            window.with_content_mask(Some(mask), |window| body(&points, foot, ink.into(), window));
        };
        let ahead = self.inks.sky.mix(self.inks.mid, 0.28);
        part(x, self.w, ahead.color(), window);
        part(0.0, x, self.inks.accent.color(), window);
        if let Some(to) = ghost.map(|ghost| ghost * self.w) {
            let ink = self.inks.accent.mix(ahead, 0.5).color();
            part(x.min(to), x.max(to), ink, window);
        }
        // Lines under the crest, as a woodcut would carve them. They are one filled shape: having
        // GPUI trace strokes costs ten times more than handing it their outline.
        let lines = [(7.0, 2.4), (14.5, 1.7), (23.0, 1.1)];
        bands(
            &points,
            &lines,
            self.inks.foam.color().opacity(0.45),
            window,
        );

        // The nearest wave: controls float on it.
        let a = 5.0 * (0.3 + 0.7 * self.swell);
        let near: Vec<_> = (0..=(self.w / 40.0) as usize + 2)
            .map(|i| {
                let x = i as f32 * 40.0 - 20.0;
                let long = (x / 520.0 * TAU + self.clock * 0.5).cos();
                let short = (x / 210.0 * TAU - self.clock * 0.8).sin();
                pt(x, self.base - a * long - a * 0.4 * short)
            })
            .collect();
        let front = self.inks.front.color();
        body(&near, self.base + 14.0, Background::from(front), window);
        window.paint_quad(fill(
            rect(0.0, self.base + 13.0, self.w, self.h - self.base),
            front,
        ));
    }

    /// The ink that reads on the water at height `y`.
    pub fn text_on_water(&self, y: f32) -> Ink {
        let depth = (y - self.level) / (self.h - self.level);
        self.inks.text_on_water(depth.clamp(0.0, 1.0))
    }
}

fn image(bounds: Bounds<Pixels>, corner: Pixels, image: &Arc<RenderImage>, window: &mut Window) {
    // Only fails without room in the GPU's atlas; the next frame tries again.
    let _ = window.paint_image(
        bounds,
        bounds,
        Corners::all(corner),
        image.clone(),
        0,
        false,
    );
}

/// A small picture: square for records, round for people.
pub fn paint_cover(b: Bounds<Pixels>, round: bool, cover: &Arc<RenderImage>, window: &mut Window) {
    let corner = if round { b.size.width / 2.0 } else { px(0.0) };
    image(b, corner, cover, window);
}

fn ellipse(x: f32, y: f32, rx: f32, ry: f32, thick: f32, ink: Hsla, window: &mut Window) {
    let k = 0.552_284_8;
    let p = |a: f32, b: f32| -> Point<Pixels> { pt(x + a * rx, y + b * ry) };
    let mut path = PathBuilder::stroke(px(thick));
    path.move_to(p(1.0, 0.0));
    path.cubic_bezier_to(p(0.0, 1.0), p(1.0, k), p(k, 1.0));
    path.cubic_bezier_to(p(-1.0, 0.0), p(-k, 1.0), p(-1.0, k));
    path.cubic_bezier_to(p(0.0, -1.0), p(-1.0, -k), p(-k, -1.0));
    path.cubic_bezier_to(p(1.0, 0.0), p(k, -1.0), p(1.0, -k));
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, ink);
    }
}

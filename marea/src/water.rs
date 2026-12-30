//! The surface of the sea, carved once per cover and then only slid about by the graphics card.
//!
//! Working the water out pixel by pixel on every frame costs whole processor cores. Its shapes
//! change slowly, though, so two sheets of it are drawn once, when a cover is first needed, and
//! `sea.rs` moves them in thin rows. Where the sheets cross, new shapes appear.

use gpui::RenderImage;
use std::{f32::consts::TAU, sync::Arc};

use crate::palette::Palette;

const WIDE: usize = 2048;
const TALL: usize = 560;
/// The sheets are drawn for a window about this wide, and stretched to others.
const SPAN: f32 = 1540.0;

#[derive(Clone)]
pub struct Water {
    /// The whole surface.
    pub sheet: Arc<RenderImage>,
    /// Only the crests and troughs of a second one, to lie over what the first mirrors.
    pub crests: Arc<RenderImage>,
    /// The rings of light around the sun, `GLOW` times as wide as it.
    pub glow: Arc<RenderImage>,
}

/// Rings of light around the sun, from the outermost in: how far out, and how strong.
const RINGS: [(f32, f32); 4] = [(2.55, 0.07), (1.95, 0.11), (1.52, 0.16), (1.22, 0.24)];
pub const GLOW: f32 = 2.56;

/// One of the swells that add up to the surface.
struct Swell {
    along: f32,
    away: f32,
    height: f32,
}

const fn swell(along: f32, away: f32, height: f32) -> Swell {
    Swell {
        along,
        away,
        height,
    }
}

const SWELLS: [Swell; 6] = [
    swell(0.31, 1.55, 0.34),
    swell(-0.52, 2.30, 0.27),
    swell(1.10, 3.10, 0.19),
    swell(-1.70, 4.30, 0.13),
    swell(2.90, 6.10, 0.10),
    swell(-4.60, 8.20, 0.07),
];

/// A camera low over the water: far rows are far apart.
pub fn distance(depth: f32) -> f32 {
    1.0 / (depth * 0.9 + 0.035)
}

fn soft(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

impl Water {
    pub fn carve(inks: &Palette) -> Self {
        let mut sheet = vec![0; WIDE * TALL * 4];
        let mut crests = vec![0; WIDE * TALL * 4];
        for y in 0..TALL {
            let depth = (y as f32 + 0.5) / TALL as f32;
            let ink = inks.water(depth);
            let body = ink.srgb();
            let dark = ink.mix(inks.front, 0.34).srgb();
            let light = inks.crest(depth).srgb();
            let line = ink.mix(inks.foam, 0.75).srgb();
            let row = y * WIDE * 4..(y + 1) * WIDE * 4;
            let grain = |x: usize| {
                let n = (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263);
                let n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
                ((n >> 24) & 15) as f32 / 15.0 * 0.014 - 0.007
            };
            surface(depth, 3.0, |x, high, edge| {
                let c = mix(body, dark, 1.0 - soft(-0.24 - edge, -0.24 + edge, high));
                let c = mix(c, light, soft(0.2 - edge, 0.2 + edge, high));
                let c = mix(c, line, soft(0.43 - edge, 0.43 + edge, high));
                put(&mut sheet[row.clone()], x, c.map(|c| c + grain(x)), 1.0);
            });
            surface(depth, 61.0, |x, high, edge| {
                let trough = 1.0 - soft(-0.3 - edge, -0.3 + edge, high);
                let crest = soft(0.27 - edge, 0.27 + edge, high);
                let c = mix(dark, light, crest);
                let c = mix(c, line, soft(0.47 - edge, 0.47 + edge, high));
                put(&mut crests[row.clone()], x, c, trough.max(crest) * 0.92);
            });
        }
        Self {
            sheet: picture(sheet, WIDE, TALL),
            crests: picture(crests, WIDE, TALL),
            glow: glow(inks.accent.srgb()),
        }
    }

    pub fn pictures(self) -> [Arc<RenderImage>; 3] {
        [self.sheet, self.crests, self.glow]
    }
}

/// One picture costs the graphics card a quarter of what four see-through discs do.
fn glow(ink: [f32; 3]) -> Arc<RenderImage> {
    const SIDE: usize = 1024;
    let mut pixels = vec![0; SIDE * SIDE * 4];
    let radius = SIDE as f32 / 2.0 / GLOW;
    for (y, row) in pixels
        .as_chunks_mut::<{ SIDE * 4 }>()
        .0
        .iter_mut()
        .enumerate()
    {
        for x in 0..SIDE {
            let from = |i: usize| i as f32 + 0.5 - SIDE as f32 / 2.0;
            let far = from(x).hypot(from(y));
            let through: f32 = RINGS
                .iter()
                .map(|(out, light)| 1.0 - light * (radius * out - far + 0.5).clamp(0.0, 1.0))
                .product();
            put(row, x, ink, 1.0 - through);
        }
    }
    picture(pixels, SIDE, SIDE)
}

/// Calls `each` with the height of the surface, and how blurred its edges must be, along a row.
fn surface(depth: f32, clock: f32, mut each: impl FnMut(usize, f32, f32)) {
    let z = distance(depth);
    let step = z / 235.0 * SPAN / WIDE as f32;
    let mut turns = [(0.0, 0.0, 0.0, 0.0, 0.0); 6];
    let mut busy = 0.0;
    for (k, (turn, s)) in turns.iter_mut().zip(&SWELLS).enumerate() {
        // Swells finer than the pixels would only be noise: fade them out.
        let down = s.away * 1.6 * z * z * 0.9 / TALL as f32;
        let across = s.along.abs() * step;
        let size = s.height * (1.0 - soft(0.7, 2.2, down.max(across)));
        busy += size * down.max(across);
        let phase = s.along * -0.5 * WIDE as f32 * step
            + s.away * z * 1.6
            + clock * (0.9 + 0.4 * k as f32)
            + k as f32 * 1.7;
        let (sin, cos) = phase.sin_cos();
        let (by_sin, by_cos) = (s.along * step).sin_cos();
        *turn = (sin, cos, by_sin, by_cos, size);
    }
    for x in 0..WIDE {
        let mut high = 0.0;
        // Every swell turns by the same angle from one pixel to the next, so its sine is
        // carried forward with a rotation instead of being computed again.
        for (sin, cos, by_sin, by_cos, size) in &mut turns {
            high += *sin * *size;
            (*sin, *cos) = (
                *sin * *by_cos + *cos * *by_sin,
                *cos * *by_cos - *sin * *by_sin,
            );
        }
        each(x, high, 0.01 + busy * 0.35);
    }
}

/// GPUI wants blue first.
fn put(row: &mut [u8], x: usize, [r, g, b]: [f32; 3], alpha: f32) {
    let bytes = [b, g, r, alpha].map(|c| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
    row[x * 4..x * 4 + 4].copy_from_slice(&bytes);
}

fn picture(pixels: Vec<u8>, w: usize, h: usize) -> Arc<RenderImage> {
    let picture = image::RgbaImage::from_raw(w as u32, h as u32, pixels)
        .expect("the buffer was made for this size");
    Arc::new(RenderImage::new(vec![image::Frame::new(picture)]))
}

/// How far the rows at `depth` have slid at `clock`, for one of the three things that slide.
pub fn slide(depth: f32, clock: f32, which: f32) -> f32 {
    let z = distance(depth);
    0.62 * (z * (1.1 + 0.35 * which) + clock * (0.62 + 0.23 * which) + which * 2.1).sin()
        + 0.38 * (z * 2.3 - clock * (0.9 - 0.2 * which) + which).sin()
}

/// Sparks on the path of light: where each lies, how large it is and when it shows.
pub fn sparks() -> impl Iterator<Item = (f32, f32, f32)> {
    (0..54).map(|i| {
        let n = i as f32;
        let part = |k: f32| (n * k).fract();
        (part(0.618_034), part(0.754_877_7), part(0.569_840_3) * TAU)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn palette() -> Palette {
        Palette::from_pixels(&[[242, 230, 208], [239, 86, 56], [66, 145, 139], [18, 42, 74]])
    }

    #[test]
    fn the_sheet_is_opaque_and_the_crests_let_the_sun_through() {
        let water = Water::carve(&palette());
        let alpha = |i: &RenderImage| {
            let bytes = i.as_bytes(0).unwrap();
            bytes
                .iter()
                .skip(3)
                .step_by(4)
                .map(|a| *a as f32 / 255.0)
                .sum::<f32>()
                / (bytes.len() / 4) as f32
        };
        assert_eq!(alpha(&water.sheet), 1.0);
        let covered = alpha(&water.crests);
        assert!((0.1..0.6).contains(&covered), "{covered}");
    }

    #[test]
    fn rows_never_slide_past_the_spare_width() {
        for i in 0..5000 {
            let far = slide(i as f32 / 5000.0, i as f32 * 0.37, (i % 3) as f32);
            assert!(far.abs() <= 1.0, "{far}");
        }
    }

    #[test]
    fn text_on_the_water_reads() {
        let inks = palette();
        for d in 0..=6 {
            let depth = d as f32 / 10.0;
            let ink = inks.text_on_water(depth);
            assert!(ink.contrast(inks.water(depth)) >= 3.0, "at {depth}");
        }
    }
}

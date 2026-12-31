//! What a cover becomes: the sun, its reflection, its inks and its water.

use gpui::RenderImage;
use std::sync::Arc;

use crate::{palette::Palette, water::Water};

#[derive(Clone)]
pub struct Scene {
    pub full: Arc<RenderImage>,
    /// For where the sun is small: the card does not average the pixels it skips.
    pub half: Arc<RenderImage>,
    pub mirrored: Arc<RenderImage>,
    /// How wide `full` is.
    pub side: f32,
    pub inks: Palette,
    pub water: Water,
}

impl Scene {
    /// Slow: not for the window's thread.
    pub fn of(bytes: &[u8]) -> Option<Self> {
        Some(Self::from(
            image::load_from_memory(bytes).ok()?.into_rgba8(),
        ))
    }

    /// For songs without a cover, and for when nothing plays: a plain sun at dawn.
    pub fn plain() -> Self {
        const SIDE: u32 = 256;
        let ink = |x: u32, y: u32| match (x * 8 / SIDE, y * 8 / SIDE) {
            (0..5, 0..5) => [244, 232, 210],
            (_, 0..5) => [238, 92, 66],
            (0..3, _) => [122, 170, 168],
            _ => [18, 58, 76],
        };
        let mut scene = Self::from(image::RgbaImage::from_fn(SIDE, SIDE, |x, y| {
            let [r, g, b] = ink(x, y);
            image::Rgba([r, g, b, 255])
        }));
        let sun = image::RgbaImage::from_fn(SIDE, SIDE, |_, y| {
            let t = y as f32 / SIDE as f32;
            let c = |a: f32, b: f32| (a + (b - a) * t) as u8;
            image::Rgba([c(94.0, 62.0), c(134.0, 82.0), c(248.0, 232.0), 255])
        });
        scene.mirrored = reflection(&sun);
        scene.full = picture(sun);
        scene.half = scene.full.clone();
        scene
    }

    fn from(mut cover: image::RgbaImage) -> Self {
        let tiny = image::imageops::thumbnail(&cover, 56, 56);
        let pixels: Vec<[u8; 3]> = tiny.pixels().map(|p| [p[0], p[1], p[2]]).collect();
        let inks = Palette::from_pixels(&pixels);
        for pixel in cover.pixels_mut() {
            pixel.0.swap(0, 2); // GPUI wants BGRA.
        }
        let (w, h) = cover.dimensions();
        let half = image::imageops::thumbnail(&cover, (w / 2).max(1), (h / 2).max(1));
        Self {
            mirrored: reflection(&half),
            half: picture(half),
            full: picture(cover),
            side: w as f32,
            inks,
            water: Water::carve(&inks),
        }
    }

    /// Whether they are the very same pictures.
    pub fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.full, &other.full)
    }

    /// The same without its largest picture: what is kept while nobody looks.
    pub fn light(&self) -> Self {
        Self {
            full: self.half.clone(),
            side: self.side / 2.0,
            ..self.clone()
        }
    }

    pub fn pictures(self) -> impl Iterator<Item = Arc<RenderImage>> {
        [self.full, self.half, self.mirrored]
            .into_iter()
            .chain(self.water.pictures())
    }
}

fn reflection(cover: &image::RgbaImage) -> Arc<RenderImage> {
    let mut mirrored = image::imageops::flip_vertical(cover);
    for pixel in mirrored.pixels_mut() {
        pixel[3] = (pixel[3] as f32 * 0.82) as u8;
    }
    picture(mirrored)
}

fn picture(pixels: image::RgbaImage) -> Arc<RenderImage> {
    Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
}

/// A small picture for a row.
pub fn thumbnail(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let mut cover = image::load_from_memory(bytes).ok()?.into_rgba8();
    for pixel in cover.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(picture(image::imageops::thumbnail(&cover, 88, 88)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plain_scene_can_be_read() {
        let inks = Scene::plain().inks;
        assert!(inks.text.contrast(inks.sky) >= 6.9);
        assert!(inks.foam.contrast(inks.front) >= 6.9);
    }

    #[test]
    fn what_is_not_a_picture_is_refused() {
        assert!(Scene::of(b"<html>").is_none());
    }
}

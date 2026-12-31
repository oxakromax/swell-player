//! Turns a cover into the five inks the whole window is printed with.

use gpui::{Hsla, Rgba};

/// A colour in Oklab, where mixing and distances match what the eye sees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink {
    l: f32,
    a: f32,
    b: f32,
}

impl Ink {
    fn from_srgb8(px: [u8; 3]) -> Self {
        let [r, g, b] = px.map(|c| {
            let c = c as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        });
        let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        Self {
            l: 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
            a: 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
            b: 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
        }
    }

    fn linear(self) -> [f32; 3] {
        let l = (self.l + 0.396_337_78 * self.a + 0.215_803_76 * self.b).powi(3);
        let m = (self.l - 0.105_561_35 * self.a - 0.063_854_17 * self.b).powi(3);
        let s = (self.l - 0.089_484_18 * self.a - 1.291_485_5 * self.b).powi(3);
        [
            4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
            -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s,
            -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
        ]
        .map(|c| c.clamp(0.0, 1.0))
    }

    /// Red, green and blue as a screen takes them, 0 to 1.
    pub fn srgb(self) -> [f32; 3] {
        self.linear().map(|c| {
            if c <= 0.003_130_8 {
                c * 12.92
            } else {
                1.055 * c.powf(1.0 / 2.4) - 0.055
            }
        })
    }

    pub fn color(self) -> Hsla {
        let [r, g, b] = self.srgb();
        Rgba { r, g, b, a: 1.0 }.into()
    }

    pub fn mix(self, other: Self, t: f32) -> Self {
        Self {
            l: self.l + (other.l - self.l) * t,
            a: self.a + (other.a - self.a) * t,
            b: self.b + (other.b - self.b) * t,
        }
    }

    fn chroma(self) -> f32 {
        self.a.hypot(self.b)
    }

    fn distance(self, o: Self) -> f32 {
        ((self.l - o.l).powi(2) + (self.a - o.a).powi(2) + (self.b - o.b).powi(2)).sqrt()
    }

    fn luminance(self) -> f32 {
        let [r, g, b] = self.linear();
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// WCAG contrast ratio.
    pub fn contrast(self, o: Self) -> f32 {
        let (a, b) = (self.luminance(), o.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// The same hue, made lighter or darker until it reads on `ground`.
    fn readable_on(mut self, ground: Self, ratio: f32) -> Self {
        let step = if ground.luminance() > 0.18 {
            -0.02
        } else {
            0.02
        };
        for _ in 0..50 {
            if self.contrast(ground) >= ratio {
                break;
            }
            self.l = (self.l + step).clamp(0.0, 1.0);
            self.a *= 0.97;
            self.b *= 0.97;
        }
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// Paper: the ground of the whole window.
    pub sky: Ink,
    /// Text on the sky.
    pub text: Ink,
    /// The body of the sea.
    pub mid: Ink,
    /// The nearest wave, which holds the controls.
    pub front: Ink,
    /// Text on the nearest wave.
    pub foam: Ink,
    /// What has already sounded.
    pub accent: Ink,
}

/// The text between two papers. From a light one to a dark one it would cross the paper's own
/// colour and vanish, so there it is whichever of the two reads better, helped a little if neither does.
fn written(from: (Ink, Ink), to: (Ink, Ink), paper: Ink, t: f32) -> Ink {
    if (from.0.l > from.1.l) == (to.0.l > to.1.l) {
        return from.1.mix(to.1, t);
    }
    let better = if from.1.contrast(paper) >= to.1.contrast(paper) {
        from.1
    } else {
        to.1
    };
    better.readable_on(paper, 3.0)
}

impl Palette {
    /// The water's own colour at `depth`: 0 on the horizon, 1 at our feet.
    pub fn water(&self, depth: f32) -> Ink {
        // Under a dark sky the sea is dark too, whatever ink the cover would lend it.
        let night = ((0.55 - self.sky.l) * 5.0).clamp(0.0, 1.0);
        let mid = self.mid.mix(self.sky, 0.62 * night);
        let far = self.sky.mix(mid, 0.55);
        let near = mid.mix(self.front, 0.72 - 0.6 * night);
        if depth < 0.3 {
            far.mix(mid, depth / 0.3)
        } else {
            mid.mix(near, (depth - 0.3) / 0.7)
        }
    }

    /// What light on the water is drawn with.
    pub fn brightest(&self) -> Ink {
        if self.foam.l > self.text.l {
            self.foam
        } else {
            self.text
        }
    }

    /// The lit side of a swell.
    pub fn crest(&self, depth: f32) -> Ink {
        let light = if self.sky.l < 0.5 { self.mid } else { self.sky };
        self.water(depth).mix(light, 0.62 - 0.28 * depth)
    }

    /// Text on the water: light or dark for the whole sea, so that two lines never differ, and
    /// each then pushed until it reads where it lies.
    pub fn text_on_water(&self, depth: f32) -> Ink {
        let (light, dark) = if self.foam.l > self.text.l {
            (self.foam, self.text)
        } else {
            (self.text, self.foam)
        };
        let white = Ink {
            l: 1.0,
            a: 0.0,
            b: 0.0,
        };
        let pale = (0..5).all(|d| white.contrast(self.water(d as f32 * 0.15)) >= 3.4);
        let ground = self.water(depth);
        let mut ink = if pale { light } else { dark };
        for _ in 0..50 {
            if ink.contrast(ground) >= 4.5 {
                break;
            }
            ink.l = (ink.l + if pale { 0.02 } else { -0.02 }).clamp(0.0, 1.0);
            ink.a *= 0.95;
            ink.b *= 0.95;
        }
        ink
    }

    pub fn mix(&self, o: &Self, t: f32) -> Self {
        let (sky, front) = (self.sky.mix(o.sky, t), self.front.mix(o.front, t));
        Self {
            sky,
            text: written((self.sky, self.text), (o.sky, o.text), sky, t),
            mid: self.mid.mix(o.mid, t),
            front,
            foam: written((self.front, self.foam), (o.front, o.foam), front, t),
            accent: self.accent.mix(o.accent, t),
        }
    }

    /// The same inks the other way round, for what stands before the sky and the sea.
    pub fn turned(&self) -> Self {
        Self {
            sky: self.front,
            text: self.foam,
            front: self.foam,
            foam: self.front,
            ..*self
        }
    }

    /// `pixels` is RGB, already reduced to a small thumbnail.
    pub fn from_pixels(pixels: &[[u8; 3]]) -> Self {
        let inks: Vec<Ink> = pixels.iter().map(|p| Ink::from_srgb8(*p)).collect();
        let clusters = cluster(&inks, 7);
        let total = inks.len() as f32;

        let pick = |score: &dyn Fn(Ink, f32) -> f32| {
            clusters
                .iter()
                .map(|(ink, n)| (*ink, score(*ink, *n as f32 / total)))
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(ink, _)| ink)
                .unwrap_or(Ink {
                    l: 0.9,
                    a: 0.0,
                    b: 0.0,
                })
        };

        let sky = pick(&|ink, share| share * (0.55 + ink.l));
        let front = pick(&|ink, share| (ink.l - sky.l).abs() * (0.5 + share.min(0.25)))
            .readable_on(sky, 5.0);
        let accent = pick(&|ink, share| {
            let apart = ink.distance(sky).min(ink.distance(front));
            (ink.chroma() + 0.02) * apart.min(0.3) * (0.4 + share.sqrt())
        });
        let mid = pick(&|ink, share| {
            let apart = ink
                .distance(sky)
                .min(ink.distance(front))
                .min(ink.distance(accent) * 1.4);
            apart.min(0.25) * (0.3 + share.sqrt())
        });
        Self {
            sky,
            text: front.readable_on(sky, 7.0),
            mid,
            front,
            foam: sky.readable_on(front, 7.0),
            accent: accent.readable_on(front, 2.4),
        }
    }
}

fn cluster(inks: &[Ink], k: usize) -> Vec<(Ink, usize)> {
    let Some(first) = inks.first() else {
        return Vec::new();
    };
    // Farthest-point seeding: deterministic, and keeps small vivid areas.
    let mut centres = vec![*first];
    while centres.len() < k {
        let nearest = |i: &Ink| {
            centres
                .iter()
                .map(|c| c.distance(*i))
                .fold(f32::MAX, f32::min)
        };
        let far = inks
            .iter()
            .copied()
            .max_by(|a, b| nearest(a).total_cmp(&nearest(b)));
        centres.extend(far);
    }
    let mut counts = vec![0; k];
    for _ in 0..10 {
        let mut sums = vec![(0.0, 0.0, 0.0, 0usize); k];
        for ink in inks {
            let at = (0..k)
                .min_by(|a, b| {
                    centres[*a]
                        .distance(*ink)
                        .total_cmp(&centres[*b].distance(*ink))
                })
                .unwrap_or(0);
            let s = &mut sums[at];
            *s = (s.0 + ink.l, s.1 + ink.a, s.2 + ink.b, s.3 + 1);
        }
        for (i, (l, a, b, n)) in sums.into_iter().enumerate() {
            counts[i] = n;
            if n > 0 {
                let n = n as f32;
                centres[i] = Ink {
                    l: l / n,
                    a: a / n,
                    b: b / n,
                };
            }
        }
    }
    let floor = inks.len() / 33;
    centres
        .into_iter()
        .zip(counts)
        .filter(|(_, n)| *n > floor)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_always_readable() {
        // Awkward covers: one flat grey, near-black, and two close pastels.
        let covers: [Vec<[u8; 3]>; 3] = [
            vec![[128, 128, 128]; 400],
            vec![[8, 8, 10]; 400],
            (0..400)
                .map(|i| {
                    if i % 2 == 0 {
                        [250, 220, 225]
                    } else {
                        [225, 235, 250]
                    }
                })
                .collect(),
        ];
        for cover in covers {
            let p = Palette::from_pixels(&cover);
            assert!(p.text.contrast(p.sky) >= 4.5, "{p:?}");
            assert!(p.foam.contrast(p.front) >= 4.5, "{p:?}");
        }
    }

    /// The list stays while the songs change, so its text must not cross the paper's colour.
    #[test]
    fn text_is_readable_between_two_songs() {
        let covers = [[8, 8, 10], [250, 248, 244], [60, 20, 90], [240, 200, 60]];
        let all = covers.map(|c| Palette::from_pixels(&vec![c; 400]));
        for (a, b) in all.iter().flat_map(|a| all.iter().map(move |b| (a, b))) {
            for t in 0..=20 {
                let p = a.mix(b, t as f32 / 20.0);
                assert!(p.text.contrast(p.sky) >= 2.5, "{t}: {p:?}");
                assert!(p.foam.contrast(p.front) >= 2.5, "{t}: {p:?}");
            }
        }
    }
}

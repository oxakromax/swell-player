//! Small drawings shared by the views: silhouettes, underlines and icons.

use gpui::{
    Background, Bounds, ContentMask, Hsla, PathBuilder, Pixels, Point, Window, point, px, size,
};

pub fn pt(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds {
        origin: pt(x, y),
        size: size(px(w), px(h)),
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

pub fn body(top: &[Point<Pixels>], bottom: f32, ink: Background, window: &mut Window) {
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

/// Lines that follow `top`, each so far under it and so thick.
pub fn bands(top: &[Point<Pixels>], lines: &[(f32, f32)], ink: Hsla, window: &mut Window) {
    let mut b = PathBuilder::fill();
    for (deep, thick) in lines {
        let at = |by: f32| top.iter().map(move |p| point(p.x, p.y + px(by)));
        let edge: Vec<_> = at(*deep).collect();
        let back: Vec<_> = at(deep + thick).rev().collect();
        let (Some(first), Some(turn)) = (edge.first(), back.first()) else {
            return;
        };
        b.move_to(*first);
        smooth(&mut b, &edge);
        b.line_to(*turn);
        smooth(&mut b, &back);
        b.close();
    }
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
pub fn paint_underline(b: Bounds<Pixels>, ink: Hsla, window: &mut Window) {
    let (x, y) = (
        b.origin.x.as_f32(),
        b.origin.y.as_f32() + b.size.height.as_f32() / 2.0,
    );
    let points: Vec<_> = (0..=(b.size.width.as_f32() / 2.0) as usize)
        .map(|i| pt(x + i as f32 * 2.0, y + (i as f32 * 0.42).sin() * 2.4))
        .collect();
    stroke(&points, 2.5, ink, window);
}

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Play,
    Pause,
    Previous,
    Next,
    Heart(bool),
    Search,
    Back,
    More,
    Plus,
    Cross,
    Shuffle(bool),
    /// Whether it repeats, and whether only this song.
    Repeat(bool, bool),
    Home,
    Compass,
    Clock,
    Disc,
    Person,
    Waves,
    Menu,
    /// A window with a menu at its side.
    Side,
    /// Lines, one of which plays.
    Queue,
    Bin,
    /// Whether there is sound.
    Volume(bool),
    Sort,
    Check,
    /// To the next thing.
    Onward,
    /// The window's own: a last ripple on the horizon.
    Minimize,
    /// Whether the window is large already.
    Maximize(bool),
}

/// A closed curve around a centre, as points.
fn ring(x: f32, y: f32, r: f32) -> Vec<(f32, f32)> {
    let turn = |i| std::f32::consts::TAU * i as f32 / 36.0;
    let on = |i| (x + turn(i).cos() * r, y + turn(i).sin() * r);
    (0..36).map(on).collect()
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
    // A thin ring is a strip between two circles.
    let hoop = |r: f32, thick: f32| {
        let (mut out, mut inside) = (ring(12.0, 12.0, r), ring(12.0, 12.0, r - thick));
        out.push(out[0]);
        inside.push(inside[0]);
        out.extend(inside.into_iter().rev());
        out
    };
    match icon {
        Icon::Home => {
            shape(&[(12.0, 2.0), (22.5, 11.5), (1.5, 11.5)]);
            shape(&[(4.5, 11.5), (19.5, 11.5), (19.5, 21.0), (4.5, 21.0)]);
        }
        Icon::Compass => {
            shape(&hoop(10.5, 2.2));
            shape(&[(17.0, 7.0), (13.6, 13.6), (7.0, 17.0), (10.4, 10.4)]);
        }
        Icon::Clock => {
            shape(&hoop(10.5, 2.2));
            shape(&[(10.9, 6.0), (13.1, 6.0), (13.1, 13.2), (10.9, 13.2)]);
            shape(&[(13.0, 11.0), (17.4, 14.6), (16.0, 16.3), (11.4, 12.7)]);
        }
        Icon::Disc => {
            shape(&hoop(10.5, 6.2));
            shape(&ring(12.0, 12.0, 1.8));
        }
        Icon::Person => {
            shape(&ring(12.0, 7.2, 5.0));
            shape(&[
                (2.5, 22.0),
                (3.4, 17.6),
                (6.6, 14.6),
                (12.0, 13.6),
                (17.4, 14.6),
                (20.6, 17.6),
                (21.5, 22.0),
            ]);
        }
        Icon::Waves => {
            for y in [6.0, 12.0, 18.0] {
                let crest = |i: i32| {
                    let x = 2.0 + i as f32;
                    (x, y + (x * 0.63).sin() * 1.8)
                };
                let mut wave: Vec<_> = (0..=20).map(crest).collect();
                wave.extend((0..=20).rev().map(crest).map(|(x, y)| (x, y + 2.4)));
                shape(&wave);
            }
        }
        Icon::Minimize => {
            let crest = |i: i32| {
                let x = 2.0 + i as f32;
                (x, 11.0 + ((x - 2.0) * 0.314).sin() * 2.2)
            };
            let mut wave: Vec<_> = (0..=20).map(crest).collect();
            wave.extend((0..=20).rev().map(crest).map(|(x, y)| (x, y + 2.6)));
            shape(&wave);
        }
        Icon::Maximize(large) => {
            // Four bars around a square.
            let mut square = |x: f32, y: f32, s: f32| {
                let t = 2.4;
                shape(&[(x, y), (x + s, y), (x + s, y + t), (x, y + t)]);
                let low = y + s - t;
                shape(&[(x, low), (x + s, low), (x + s, y + s), (x, y + s)]);
                shape(&[(x, y + t), (x + t, y + t), (x + t, low), (x, low)]);
                let far = x + s - t;
                shape(&[(far, y + t), (x + s, y + t), (x + s, low), (far, low)]);
            };
            if large {
                square(3.0, 8.0, 13.0);
                shape(&[(8.0, 3.0), (21.0, 3.0), (21.0, 5.4), (8.0, 5.4)]);
                shape(&[(18.6, 5.4), (21.0, 5.4), (21.0, 16.0), (18.6, 16.0)]);
            } else {
                square(4.0, 4.0, 16.0);
            }
        }
        Icon::Menu | Icon::Sort => {
            for (i, y) in [5.0, 11.0, 17.0].into_iter().enumerate() {
                let less = if matches!(icon, Icon::Sort) { 5.5 } else { 0.0 };
                let to = 21.5 - less * i as f32;
                shape(&[(2.5, y), (to, y), (to, y + 2.4), (2.5, y + 2.4)]);
            }
        }
        Icon::Side => {
            shape(&[(1.5, 3.5), (22.5, 3.5), (22.5, 5.7), (1.5, 5.7)]);
            shape(&[(1.5, 18.3), (22.5, 18.3), (22.5, 20.5), (1.5, 20.5)]);
            shape(&[(20.3, 5.7), (22.5, 5.7), (22.5, 18.3), (20.3, 18.3)]);
            shape(&[(1.5, 5.7), (9.0, 5.7), (9.0, 18.3), (1.5, 18.3)]);
        }
        Icon::Queue => {
            shape(&[(2.0, 1.5), (9.5, 6.0), (2.0, 10.5)]);
            for (y, from) in [(4.9, 12.5), (12.6, 2.0), (19.0, 2.0)] {
                shape(&[(from, y), (22.0, y), (22.0, y + 2.3), (from, y + 2.3)]);
            }
        }
        Icon::Bin => {
            shape(&[(9.0, 1.5), (15.0, 1.5), (15.0, 4.0), (9.0, 4.0)]);
            shape(&[(3.0, 4.0), (21.0, 4.0), (21.0, 6.4), (3.0, 6.4)]);
            shape(&[(4.8, 8.2), (19.2, 8.2), (18.0, 22.5), (6.0, 22.5)]);
        }
        Icon::Volume(on) => {
            shape(&[(1.5, 8.5), (6.0, 8.5), (6.0, 15.5), (1.5, 15.5)]);
            shape(&[(6.0, 8.5), (12.0, 3.0), (12.0, 21.0), (6.0, 15.5)]);
            if on {
                for r in [5.5, 10.0] {
                    let on = |r: f32, i: i32| {
                        let turn = i as f32 * 0.11;
                        (11.5 + turn.cos() * r, 12.0 + turn.sin() * r)
                    };
                    let mut arc: Vec<_> = (-8..=8).map(|i| on(r, i)).collect();
                    arc.extend((-8..=8).rev().map(|i| on(r - 2.2, i)));
                    shape(&arc);
                }
            } else {
                shape(&[(15.0, 7.9), (16.5, 6.4), (23.5, 15.1), (22.0, 16.6)]);
                shape(&[(22.0, 6.4), (23.5, 7.9), (16.5, 16.6), (15.0, 15.1)]);
            }
        }
        Icon::Check => shape(&[
            (3.0, 12.5),
            (5.2, 10.3),
            (9.6, 14.7),
            (19.0, 5.0),
            (21.2, 7.2),
            (9.6, 19.1),
        ]),
        Icon::Onward => shape(&[
            (8.0, 2.5),
            (17.5, 12.0),
            (8.0, 21.5),
            (5.5, 19.0),
            (12.5, 12.0),
            (5.5, 5.0),
        ]),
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
        Icon::Back => shape(&[
            (16.0, 2.5),
            (18.5, 5.0),
            (11.5, 12.0),
            (18.5, 19.0),
            (16.0, 21.5),
            (6.5, 12.0),
        ]),
        Icon::More => {
            for x in [4.0, 12.0, 20.0] {
                let dot = Bounds::centered_at(p(x, 12.0), size(px(4.6 * s), px(4.6 * s)));
                window.paint_quad(gpui::fill(dot, ink).corner_radii(px(2.3 * s)));
            }
        }
        Icon::Plus => {
            shape(&[(10.6, 3.0), (13.4, 3.0), (13.4, 21.0), (10.6, 21.0)]);
            shape(&[(3.0, 10.6), (10.6, 10.6), (10.6, 13.4), (3.0, 13.4)]);
            shape(&[(13.4, 10.6), (21.0, 10.6), (21.0, 13.4), (13.4, 13.4)]);
        }
        Icon::Cross => {
            shape(&[(6.5, 4.5), (19.5, 17.5), (17.5, 19.5), (4.5, 6.5)]);
            shape(&[(17.5, 4.5), (19.5, 6.5), (6.5, 19.5), (4.5, 17.5)]);
        }
        Icon::Search => {
            shape(&[(14.4, 16.8), (16.8, 14.4), (22.4, 20.0), (20.0, 22.4)]);
            let mut path = PathBuilder::stroke(px(2.6 * s));
            let k = 7.0 * 0.552_284_8;
            path.move_to(p(17.0, 10.0));
            path.cubic_bezier_to(p(10.0, 17.0), p(17.0, 10.0 + k), p(10.0 + k, 17.0));
            path.cubic_bezier_to(p(3.0, 10.0), p(10.0 - k, 17.0), p(3.0, 10.0 + k));
            path.cubic_bezier_to(p(10.0, 3.0), p(3.0, 10.0 - k), p(10.0 - k, 3.0));
            path.cubic_bezier_to(p(17.0, 10.0), p(10.0 + k, 3.0), p(17.0, 10.0 - k));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, ink);
            }
        }
        // Both are inked as solid shapes: thin while off, thick and with a dot under them when on.
        Icon::Shuffle(on) | Icon::Repeat(on, _) => {
            let t = if on { 1.5 } else { 1.0 };
            let bar = |from: (f32, f32), to: (f32, f32)| {
                let (dx, dy) = (to.0 - from.0, to.1 - from.1);
                let long = dx.hypot(dy);
                let (nx, ny) = (-dy / long * t, dx / long * t);
                [
                    (from.0 + nx, from.1 + ny),
                    (to.0 + nx, to.1 + ny),
                    (to.0 - nx, to.1 - ny),
                    (from.0 - nx, from.1 - ny),
                ]
            };
            if matches!(icon, Icon::Shuffle(_)) {
                shape(&bar((2.0, 6.0), (7.0, 6.0)));
                shape(&bar((6.6, 5.6), (14.4, 16.4)));
                shape(&bar((14.0, 16.0), (18.5, 16.0)));
                shape(&bar((2.0, 16.0), (7.0, 16.0)));
                shape(&bar((6.6, 16.4), (9.4, 12.6)));
                shape(&bar((11.6, 9.4), (14.4, 5.6)));
                shape(&bar((14.0, 6.0), (18.5, 6.0)));
                shape(&[(17.5, 2.0), (23.0, 6.0), (17.5, 10.0)]);
                shape(&[(17.5, 12.0), (23.0, 16.0), (17.5, 20.0)]);
            } else {
                shape(&bar((3.0, 11.0), (3.0, 4.0)));
                shape(&bar((3.0 - t, 5.0), (17.5, 5.0)));
                shape(&bar((21.0, 9.0), (21.0, 16.0)));
                shape(&bar((21.0 + t, 15.0), (6.5, 15.0)));
                shape(&[(16.5, 1.0), (22.0, 5.0), (16.5, 9.0)]);
                shape(&[(7.5, 11.0), (2.0, 15.0), (7.5, 19.0)]);
                if let Icon::Repeat(_, true) = icon {
                    shape(&bar((12.0, 7.6), (12.0, 12.6)));
                }
            }
            if on {
                shape(&[(10.2, 21.8), (13.8, 21.8), (13.8, 24.6), (10.2, 24.6)]);
            }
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

/// Points down to what a name opens.
pub fn paint_chevron(b: Bounds<Pixels>, ink: Hsla, window: &mut Window) {
    let (x, y) = (b.origin.x.as_f32(), b.origin.y.as_f32());
    let (w, h) = (b.size.width.as_f32(), b.size.height.as_f32());
    let mut path = PathBuilder::fill();
    let p = |px: f32, py: f32| pt(x + px * w, y + py * h);
    path.add_polygon(
        &[
            p(0.0, 0.3),
            p(0.13, 0.17),
            p(0.5, 0.55),
            p(0.87, 0.17),
            p(1.0, 0.3),
            p(0.5, 0.82),
        ],
        true,
    );
    if let Ok(path) = path.build() {
        window.paint_path(path, ink);
    }
}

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

//! Everything with words on it. Each view is drawn again only when what it shows changes, so
//! while a song plays the sea moves behind text that nobody lays out twice.

use gpui::{
    AnyElement, App, Context, Entity, FontWeight, RenderImage, Role, ScrollHandle, SharedString,
    TextRun, WeakEntity, Window, canvas, div, font, prelude::*, px,
};
use std::{collections::HashMap, sync::Arc};

use crate::{
    app::{MODES, Marea, Mode},
    draw::{self, Icon},
    palette::Palette,
    sea::{self, BAND, Sea},
    songs::SONGS,
};

pub const DISPLAY: &str = "Dela Gothic One";
pub const TEXT: &str = "Zen Kaku Gothic New";
pub const SIDE: f32 = 48.0;

/// What a view shows. The view is drawn again only when one of these differs.
#[derive(Clone, Copy, PartialEq)]
pub struct Shown {
    pub w: f32,
    pub h: f32,
    pub song: usize,
    /// 0 is gone, 1 is fully there.
    pub presence: f32,
    pub inks: Palette,
}

pub fn at(x: f32, y: f32) -> gpui::Div {
    div().absolute().left(px(x)).top(px(y))
}

pub fn clock(seconds: f32) -> SharedString {
    let s = seconds.max(0.0) as u32;
    format!("{}:{:02}", s / 60, s % 60).into()
}

/// The list's left column, small enough for the playlist's name to fit under the cover.
pub fn column_width(w: f32, h: f32) -> f32 {
    (w * 0.27).min(h - 465.0).clamp(150.0, 360.0)
}

pub fn wide(w: f32) -> bool {
    w >= 940.0
}

/// A view of its own, filling the window, that keeps its last drawing.
pub fn keep<V: Render>(view: &Entity<V>) -> AnyElement {
    view.clone()
        .cached(gpui::StyleRefinement::default().absolute().size_full())
        .into_any_element()
}

// ---- The list of songs ------------------------------------------------------

pub struct Songs {
    pub shown: Shown,
    /// How much of the current song's silhouette is inked, in fortieths.
    pub played: u32,
    pub marea: WeakEntity<Marea>,
    pub covers: HashMap<&'static str, Arc<RenderImage>>,
    pub curves: Vec<Arc<Vec<f32>>>,
    pub scroll: ScrollHandle,
}

impl Render for Songs {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Shown {
            w,
            h,
            song,
            presence,
            inks,
        } = self.shown;
        let text = inks.text.color();
        let column = column_width(w, h);
        let left = if wide(w) {
            SIDE + column + 56.0
        } else {
            SIDE - 16.0
        };
        let minutes = (SONGS.iter().map(|s| s.seconds).sum::<f32>() / 60.0) as u32;
        let rows = SONGS.iter().enumerate().map(|(i, s)| {
            let current = i == song;
            let curve = self.curves[i].clone();
            let played = if current {
                self.played as f32 / 40.0
            } else {
                0.0
            };
            let (on, off) = (text, text.opacity(if current { 0.3 } else { 0.2 }));
            let cover = self.covers[s.cover].clone();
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
                .on_click(cx.listener(move |this, _, window, cx| {
                    let _ = this.marea.update(cx, |m, cx| m.go_to(i, window, cx));
                }))
                .child(
                    canvas(
                        |_, _, _| {},
                        move |b, _, window, _| sea::paint_cover(b, &cover, window),
                    )
                    .size(px(44.0))
                    .flex_none(),
                )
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
                                draw::paint_silhouette(b, &curve, played, on, off, window)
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
        div()
            .size_full()
            .opacity(presence)
            .child(
                at(left, 92.0)
                    .id("songs")
                    .role(Role::List)
                    .right(px(SIDE - 16.0))
                    .bottom(px(BAND + 98.0))
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows),
            )
            .when(wide(w), |view| {
                view.child(
                    at(SIDE, 100.0 + column + 22.0)
                        .w(px(column))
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
                )
            })
    }
}

// ---- The song's name, as large as it can be -----------------------------------

pub struct Heading {
    pub shown: Shown,
    pub fits: HashMap<(usize, u32, u32), f32>,
}

impl Heading {
    /// The largest size at which a title fits, without breaking a word.
    fn fit(&mut self, w: f32, h: f32, largest: f32, window: &Window) -> f32 {
        let key = (self.shown.song, w as u32, h as u32);
        if let Some(size) = self.fits.get(&key) {
            return *size;
        }
        let title = SONGS[self.shown.song].title;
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

impl Render for Heading {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Shown {
            w,
            h,
            song,
            presence,
            inks,
        } = self.shown;
        let song = &SONGS[song];
        // Beside where the sun stands once it has arrived, so that lines never reflow.
        let room = w * 0.7 - (h * 0.36).min(w * 0.24) - SIDE - 30.0;
        let size = self.fit(room, h * 0.57 - 188.0, (h * 0.15).min(128.0), window);
        div().size_full().child(
            at(SIDE, 80.0)
                .w(px(room))
                .h(px(h * 0.57 - 80.0 - 30.0))
                .flex()
                .flex_col()
                .justify_end()
                .opacity(presence)
                .text_color(inks.text.color())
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
        )
    }
}

// ---- Lyrics: sung lines above the water, the rest still on it --------------------

pub fn lyrics(
    sea: &Sea,
    song: usize,
    line: f32,
    presence: f32,
    cx: &mut Context<Marea>,
) -> Vec<AnyElement> {
    let song = &SONGS[song];
    let size = (sea.w * 0.036).clamp(24.0, 48.0);
    let count = song.lyrics.len() as f32;
    song.lyrics
        .iter()
        .enumerate()
        .filter_map(|(i, words)| {
            let away = i as f32 - line;
            let under = away.clamp(0.0, 1.0);
            let y = sea.level - size * 1.7 + away * size * 1.7 + size * 0.65 * under;
            if y < 58.0 || y > sea.base - 112.0 - size {
                return None;
            }
            let fade = if away < 0.0 {
                1.0 - (-away * 0.4).min(0.45)
            } else {
                1.0
            };
            let top = ((y - 58.0) / 40.0).clamp(0.0, 1.0);
            // It crosses the surface unseen, so it is never read on both grounds.
            let crossing = ((under * 2.0 - 1.0).abs() * 2.5 - 0.6).clamp(0.0, 1.0);
            let ink = if under > 0.5 {
                sea.text_on_water(y + size * 0.6)
            } else {
                sea.inks.text
            };
            let sway = (sea.clock * 1.3 + i as f32).sin() * 5.0 * under;
            // Whole sizes only: each new size is a new set of letters to draw.
            let real = (size * (0.8 + 0.2 * (1.0 - away.abs()).max(0.0))).round();
            Some(
                at(SIDE + sway, y)
                    .id(("line", i))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.seek((i as f32 + 0.02) / count, window, cx)
                    }))
                    .whitespace_nowrap()
                    .font_family(DISPLAY)
                    .text_size(px(real))
                    .line_height(px(size * 1.2))
                    .text_color(ink.color())
                    .opacity(presence * fade * top * crossing)
                    .child(*words)
                    .into_any_element(),
            )
        })
        .collect()
}

// ---- Controls ---------------------------------------------------------------------

pub struct Controls {
    pub shown: Shown,
    pub playing: bool,
    pub liked: bool,
    pub marea: WeakEntity<Marea>,
}

type Act = fn(&mut Marea, &mut Window, &mut Context<Marea>);

impl Controls {
    fn button(
        &self,
        name: &'static str,
        icon: Icon,
        size: f32,
        act: Act,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (front, foam) = (self.shown.inks.front.color(), self.shown.inks.foam.color());
        let main = matches!(icon, Icon::Play | Icon::Pause);
        let ink = if main { front } else { foam };
        div()
            .id(name)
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
            .on_click(cx.listener(move |this, _, window, cx| {
                let _ = this.marea.update(cx, |m, cx| act(m, window, cx));
            }))
            .child(
                canvas(
                    |_, _, _| {},
                    move |b, _, window, _| draw::paint_icon(icon, b, ink, window),
                )
                .size(px(size * 0.44)),
            )
            .into_any_element()
    }
}

impl Render for Controls {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Shown {
            w,
            h,
            song,
            presence,
            inks,
        } = self.shown;
        let song = &SONGS[song];
        let (play, icon) = if self.playing {
            ("Pausar", Icon::Pause)
        } else {
            ("Reproducir", Icon::Play)
        };
        let like = if self.liked {
            "Quitar de favoritos"
        } else {
            "Añadir a favoritos"
        };
        div().size_full().child(
            at(0.0, h - BAND + 16.0)
                .w_full()
                .h(px(BAND - 28.0))
                .px(px(SIDE - 8.0))
                .flex()
                .items_center()
                .gap_2()
                .text_color(inks.foam.color())
                .child(self.button("Anterior", Icon::Previous, 48.0, Marea::previous, cx))
                .child(self.button(play, icon, 60.0, Marea::toggle, cx))
                .child(self.button("Siguiente", Icon::Next, 48.0, Marea::next, cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .ml_4()
                        .opacity(presence)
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
                .child(self.button(like, Icon::Heart(self.liked), 48.0, Marea::like, cx))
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
        )
    }
}

// ---- The name of the player and its three views -------------------------------------

pub struct Tabs {
    pub shown: Shown,
    pub mode: Mode,
    pub marea: WeakEntity<Marea>,
}

impl Render for Tabs {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = self.shown.inks.text.color();
        div()
            .size_full()
            .text_color(text)
            .child(
                at(SIDE, 34.0)
                    .font_family(DISPLAY)
                    .text_size(px(24.0))
                    .line_height(px(32.0))
                    .child("Swell"),
            )
            .child(
                at(0.0, 30.0)
                    .left_auto()
                    .right(px(SIDE - 12.0))
                    .flex()
                    .gap_2()
                    .children(MODES.map(|(mode, name)| {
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
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let _ = this.marea.update(cx, |m, cx| m.show(mode, window, cx));
                            }))
                            .child(name)
                            .when(mode == self.mode, |tab| {
                                tab.child(
                                    canvas(
                                        |_, _, _| {},
                                        move |b, _, window, _| {
                                            draw::paint_underline(b, text, window)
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
            )
    }
}

/// Changes what a view shows, and has it drawn again only if that changed anything.
pub fn tell<V: 'static, T: PartialEq>(
    view: &Entity<V>,
    now: T,
    field: impl Fn(&mut V) -> &mut T,
    cx: &mut App,
) {
    view.update(cx, |view, cx| {
        let old = field(view);
        if *old != now {
            *old = now;
            cx.notify();
        }
    });
}

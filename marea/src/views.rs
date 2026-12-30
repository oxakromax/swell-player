//! Everything with words on it. Each view is drawn again only when what it shows changes, so
//! while a song plays the sea moves behind text that nobody lays out twice.

use gpui::{
    AnyElement, App, Context, Div, Entity, FontWeight, Hsla, Role, SharedString, Stateful,
    StyledText, TextRun, WeakEntity, Window, canvas, div, font, prelude::*, px,
};
use std::{collections::HashMap, sync::Arc};

use crate::{
    app::{MODES, Marea, Mode},
    draw::{self, Icon},
    i18n::tr,
    lists::Door,
    palette::Palette,
    sea::{BAND, Sea},
    settings::Repeat,
    song::{Song, Words, fold},
};

pub const DISPLAY: &str = "Dela Gothic One";
pub const TEXT: &str = "Zen Kaku Gothic New";
pub const SIDE: f32 = 48.0;

/// What a view shows. The view is drawn again only when one of these differs.
#[derive(Clone, PartialEq)]
pub struct Shown {
    pub w: f32,
    pub h: f32,
    pub song: Arc<Song>,
    /// 0 is gone, 1 is fully there.
    pub presence: f32,
    pub inks: Palette,
}

pub fn at(x: f32, y: f32) -> gpui::Div {
    div().absolute().left(px(x)).top(px(y))
}

pub fn clock(seconds: f32) -> SharedString {
    crate::model::format_duration(seconds.max(0.0) as u64).into()
}

/// The list's left column, small enough for the playlist's name to fit under the cover.
pub fn column_width(w: f32, h: f32) -> f32 {
    (w * 0.27).min(h - 490.0).clamp(150.0, 360.0)
}

pub fn roomy(w: f32) -> bool {
    w >= 940.0
}

/// A view of its own, filling the window, that keeps its last drawing.
pub fn keep<V: Render>(view: &Entity<V>) -> AnyElement {
    view.clone()
        .cached(gpui::StyleRefinement::default().absolute().size_full())
        .into_any_element()
}

/// A round button with nothing around it.
pub fn icon_button(name: &'static str, icon: Icon, size: f32, ink: Hsla) -> Stateful<Div> {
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
        .hover(|b| b.bg(ink.opacity(0.12)))
        .child(
            canvas(
                |_, _, _| {},
                move |b, _, window, _| draw::paint_icon(icon, b, ink, window),
            )
            .size(px(size * 0.46)),
        )
}

/// A song's artists, each of which leads to their page. GPUI's own `InteractiveText` misses
/// the clicks that are over before the next frame.
fn artists(song: &Arc<Song>, marea: &WeakEntity<Marea>) -> AnyElement {
    let names = StyledText::new(song.artists.clone());
    if !song.is_real() {
        return names.into_any_element();
    }
    let (at, song, marea) = (names.layout().clone(), song.clone(), marea.clone());
    let link = div()
        .id("artists")
        .role(Role::Link)
        .aria_label(song.artists.clone())
        .min_w_0()
        .cursor_pointer()
        .on_click(move |click, window, cx| {
            let Ok(letter) = at.index_for_position(click.position()) else {
                return; // Beside the names.
            };
            let mut end = 0;
            let pressed = song.info.artists.iter().find(|artist| {
                end += artist.name.len() + ", ".len();
                letter < end
            });
            if let Some(door) = pressed.and_then(Door::artist) {
                let _ = marea.update(cx, |m, cx| m.open(door, window, cx));
            }
        })
        .child(names);
    div().flex().child(link).into_any_element()
}

/// Leads from a song's title to its album, and to what else can be done with it.
fn to_album(title: Stateful<Div>, song: &Arc<Song>, marea: &WeakEntity<Marea>) -> Stateful<Div> {
    let more = marea.clone();
    let title = title.on_mouse_down(gpui::MouseButton::Right, move |_, window, cx| {
        let _ = more.update(cx, |m, cx| m.more(window, cx));
    });
    let Some(door) = Door::album_of(&song.info) else {
        return title;
    };
    let marea = marea.clone();
    title
        .role(Role::Link)
        .aria_label(format!("{}, {}", song.title, tr("Go to Album")))
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            let _ = marea.update(cx, |m, cx| m.open(door.clone(), window, cx));
        })
}

fn run(len: usize) -> TextRun {
    TextRun {
        len,
        font: font(DISPLAY),
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// How wide a text is in the large letters.
fn wide(text: &str, size: f32, window: &Window) -> f32 {
    window
        .text_system()
        .shape_line(text.to_owned().into(), px(size), &[run(text.len())], None)
        .width()
        .as_f32()
}

// ---- The song's name, as large as it can be -----------------------------------

pub struct Heading {
    pub shown: Shown,
    pub fits: HashMap<(u64, u32, u32), f32>,
    pub marea: WeakEntity<Marea>,
}

impl Heading {
    /// The largest size at which a title fits, without breaking a word.
    fn fit(&mut self, w: f32, h: f32, largest: f32, window: &Window) -> f32 {
        let key = (self.shown.song.id, w as u32, h as u32);
        if let Some(size) = self.fits.get(&key) {
            return *size;
        }
        if self.fits.len() > 60 {
            self.fits.clear();
        }
        let title = self.shown.song.title.clone();
        let text = window.text_system();
        let mut size = largest;
        while size > 18.0 {
            let words_fit = title
                .split_whitespace()
                .all(|word| wide(word, size, window) <= w);
            let lines = text
                .shape_text(
                    title.clone(),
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
        } = self.shown.clone();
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
                    to_album(div().id("title"), &song, &self.marea)
                        .font_family(DISPLAY)
                        .text_size(px(size))
                        .line_height(gpui::relative(1.08))
                        .line_clamp(((h * 0.57 - 188.0) / (size * 1.08)).max(1.0) as usize)
                        .text_ellipsis()
                        // Room for the tails of the last line's letters.
                        .pb(px(size * 0.14))
                        .child(song.title.clone()),
                )
                .child(
                    div()
                        .mt(px(8.0))
                        .text_size(px(20.0))
                        .line_height(px(26.0))
                        .font_weight(FontWeight::BOLD)
                        // What goes wrong is told whole.
                        .line_clamp(if song.is_real() { 2 } else { 5 })
                        .text_ellipsis()
                        .child(artists(&song, &self.marea)),
                ),
        )
    }
}

// ---- Lyrics: sung lines above the water, the rest still on it --------------------

/// Lyrics broken into rows that fit beside the sun, for one size of the window.
#[derive(Default)]
pub struct Verses {
    pub words: Words,
    rows: Vec<Verse>,
    /// Where each line's last row is, in letter heights from the first one.
    ends: Vec<f32>,
    room: (f32, f32),
}

struct Verse {
    line: usize,
    at: f32,
    text: SharedString,
}

/// From one line to the next, and from one row of a line to the next, in letter heights.
const APART: f32 = 1.7;
const TOGETHER: f32 = 1.16;

impl Verses {
    pub fn new(words: Words) -> Self {
        Self {
            words,
            ..Default::default()
        }
    }

    fn lay(&mut self, room: f32, size: f32, window: &Window) {
        if self.room == (room, size) {
            return;
        }
        self.room = (room, size);
        self.rows.clear();
        self.ends.clear();
        let mut at = 0.0;
        for (line, text) in self.words.lines.iter().enumerate() {
            for (i, row) in fold(text, room, |t| wide(t, size, window))
                .into_iter()
                .enumerate()
            {
                at += if i > 0 { TOGETHER } else { APART };
                let text = row.into();
                self.rows.push(Verse { line, at, text });
            }
            self.ends.push(at);
        }
    }

    /// Where the horizon crosses the lyrics when `line`, which can be between two, is sung.
    fn horizon(&self, line: f32) -> f32 {
        let end = |i: i32| match usize::try_from(i) {
            Ok(i) => self
                .ends
                .get(i)
                .or(self.ends.last())
                .copied()
                .unwrap_or(0.0),
            Err(_) => 0.0,
        };
        let i = line.floor();
        end(i as i32) + (end(i as i32 + 1) - end(i as i32)) * (line - i)
    }

    pub fn show(
        &mut self,
        sea: &Sea,
        line: f32,
        presence: f32,
        window: &Window,
        cx: &mut Context<Marea>,
    ) -> Vec<AnyElement> {
        let size = (sea.w * 0.036).clamp(24.0, 48.0).round();
        let room = sea.w * 0.83 - (sea.h * 0.2).min(sea.w * 0.14) - SIDE - 24.0;
        self.lay(room, size, window);
        let horizon = self.horizon(line);
        let timed = !self.words.starts.is_empty();
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(i, row)| {
                let away = row.line as f32 - line;
                let under = away.clamp(0.0, 1.0);
                let y = sea.level - size * APART + (row.at - horizon) * size + size * 0.65 * under;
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
                let sway = (sea.clock * 1.3 + row.line as f32).sin() * 5.0 * under;
                // Whole sizes only: each new size is a new set of letters to draw.
                let real = (size * (0.8 + 0.2 * (1.0 - away.abs()).max(0.0))).round();
                let line = row.line;
                Some(
                    at(SIDE + sway, y)
                        .id(("line", i))
                        .when(timed, |row| {
                            row.cursor_pointer().on_click(cx.listener(
                                move |this, _, window, cx| this.sing_from(line, window, cx),
                            ))
                        })
                        .whitespace_nowrap()
                        .font_family(DISPLAY)
                        .text_size(px(real))
                        .line_height(px(size * TOGETHER))
                        .text_color(ink.color())
                        .opacity(presence * fade * top * crossing)
                        .child(row.text.clone())
                        .into_any_element(),
                )
            })
            .collect()
    }
}

// ---- Controls ---------------------------------------------------------------------

pub struct Controls {
    pub shown: Shown,
    pub now: Now,
    pub marea: WeakEntity<Marea>,
}

/// What the player is doing, as its buttons show it.
#[derive(Clone, Default, PartialEq)]
pub struct Now {
    pub playing: bool,
    /// Waiting for the music to come.
    pub waiting: bool,
    pub liked: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub format: SharedString,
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
        } = self.shown.clone();
        let now = self.now.clone();
        let (play, icon) = if now.playing {
            (tr("Pause"), Icon::Pause)
        } else {
            (tr("Play"), Icon::Play)
        };
        let like = if now.liked {
            tr("Remove from Favourites")
        } else {
            tr("Add to Favourites")
        };
        let repeat = match now.repeat {
            Repeat::Off => tr("Repeat: Off"),
            Repeat::All => tr("Repeat: All"),
            Repeat::One => tr("Repeat: One"),
        };
        let detail = if now.waiting {
            tr("Loading…").into()
        } else {
            now.format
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
                .child(self.button(
                    tr("Previous Track"),
                    Icon::Previous,
                    48.0,
                    Marea::previous,
                    cx,
                ))
                .child(self.button(play, icon, 60.0, Marea::toggle, cx))
                .child(self.button(tr("Next Track"), Icon::Next, 48.0, Marea::next, cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .ml_4()
                        .opacity(presence)
                        // What cannot be seen cannot be pressed either.
                        .when(presence > 0.0, |names| {
                            names
                                .child(
                                    to_album(div().id("title"), &song, &self.marea)
                                        .truncate()
                                        .text_size(px(17.0))
                                        .line_height(px(24.0))
                                        .font_weight(FontWeight::BOLD)
                                        .child(song.title.clone()),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(14.0))
                                        .line_height(px(20.0))
                                        .opacity(0.85)
                                        .child(artists(&song, &self.marea)),
                                )
                        }),
                )
                .when(song.is_real(), |bar| {
                    bar.child(self.button(like, Icon::Heart(now.liked), 48.0, Marea::like, cx))
                        .when(w > 560.0, |bar| {
                            bar.child(self.button(
                                tr("More Options"),
                                Icon::More,
                                48.0,
                                Marea::more,
                                cx,
                            ))
                        })
                })
                .when(w > 760.0, |bar| {
                    let shuffle = Icon::Shuffle(now.shuffle);
                    let again = match now.repeat {
                        Repeat::Off => Icon::Repeat(false, false),
                        Repeat::All => Icon::Repeat(true, false),
                        Repeat::One => Icon::Repeat(true, true),
                    };
                    bar.child(self.button(tr("Shuffle"), shuffle, 48.0, Marea::shuffle, cx))
                        .child(self.button(repeat, again, 48.0, Marea::repeat, cx))
                })
                .when(w > 640.0, |bar| {
                    bar.child(
                        div()
                            .flex_none()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::BOLD)
                            .child(detail),
                    )
                })
                .when(song.is_real(), |bar| {
                    bar.child(
                        div()
                            .ml_4()
                            .flex_none()
                            .text_size(px(15.0))
                            .child(clock(song.seconds)),
                    )
                }),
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
                    .child(
                        icon_button(tr("Search"), Icon::Search, 44.0, text).on_click(cx.listener(
                            |this, _, window, cx| {
                                let _ = this
                                    .marea
                                    .update(cx, |m, cx| m.open(Door::search(), window, cx));
                            },
                        )),
                    )
                    .when(roomy(self.shown.w), |tabs| {
                        let home = |this: &mut Self,
                                    _: &gpui::ClickEvent,
                                    window: &mut Window,
                                    cx: &mut Context<Self>| {
                            let open = |m: &mut Marea, cx: &mut Context<Marea>| {
                                m.open(Door::home(), window, cx)
                            };
                            let _ = this.marea.update(cx, open);
                        };
                        tabs.child(
                            icon_button(tr("Home"), Icon::Home, 44.0, text)
                                .on_click(cx.listener(home)),
                        )
                    })
                    .children(MODES.map(|(mode, name)| {
                        let name = tr(name);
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
                                let _ = this.marea.update(cx, |m, cx| m.choose(mode, window, cx));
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
                    }))
                    .child(
                        icon_button(tr("Main Menu"), Icon::Menu, 44.0, text).on_click(cx.listener(
                            |this, _, window, cx| {
                                let _ = this.marea.update(cx, |m, cx| m.main_menu(window, cx));
                            },
                        )),
                    ),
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

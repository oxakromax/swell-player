//! Everything with words on it. Each view is drawn again only when what it shows changes, so
//! while a song plays the sea moves behind text that nobody lays out twice.

use gpui::{
    AnyElement, App, Context, Div, Entity, Font, FontWeight, Hsla, Role, SharedString, Stateful,
    StyledText, TextRun, WeakEntity, Window, canvas, div, font, prelude::*, px,
};
use std::{
    cell::Cell,
    collections::HashMap,
    rc::Rc,
    sync::{Arc, LazyLock},
};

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

/// Whether the large letters have every letter of a text. They lack Korean and
/// much of Chinese, and a word half in them and half in the system's looks broken.
fn has_letters(words: &str) -> bool {
    static FACE: LazyLock<Option<ttf_parser::Face>> =
        LazyLock::new(|| ttf_parser::Face::parse(crate::DISPLAY_FONT, 0).ok());
    let Some(face) = &*FACE else {
        return true;
    };
    words
        .chars()
        .filter(|c| !c.is_ascii() && c.is_alphabetic())
        .all(|c| face.glyph_index(c).is_some())
}

/// The letters for a title that says `words`.
fn letters(words: &str) -> Font {
    if has_letters(words) {
        font(DISPLAY)
    } else {
        font(TEXT).bold()
    }
}

pub trait Titled: Styled {
    /// In the large letters, or in the bold of the small ones if those lack some of `words`.
    fn titled(self, words: &str) -> Self {
        let Font { family, weight, .. } = letters(words);
        self.font_family(family).font_weight(weight)
    }
}

impl<T: Styled> Titled for T {}
pub const SIDE: f32 = 48.0;

/// What a view shows. The view is drawn again only when one of these differs.
#[derive(Clone, PartialEq)]
pub struct Shown {
    pub w: f32,
    pub h: f32,
    /// How much of the width the queue leaves.
    pub room: f32,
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

/// How wide the menu beside the list is, and the queue.
pub const MENU: f32 = 224.0;
pub const ASIDE: f32 = 372.0;

/// The cover that rests on the sea under the menu, unless the menu needs its place.
pub fn cover_side(h: f32) -> f32 {
    if h < 740.0 {
        return 0.0;
    }
    (h * 0.17).min(MENU - 12.0).round()
}

/// Whether the menu has its own place beside the list.
pub fn roomy(w: f32) -> bool {
    w >= 940.0
}

/// How much of the width is left while the queue is open. Without room it goes over the rest.
pub fn beside_queue(w: f32) -> f32 {
    if w >= 1180.0 { w - ASIDE - 8.0 } else { w }
}

/// Says what a button does once the pointer rests on it.
struct Tip(SharedString, Hsla);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let words = if self.1.l > 0.5 {
            gpui::black()
        } else {
            gpui::white()
        };
        div().pt_2().pl_2().child(
            div()
                .px_3()
                .py_1()
                .rounded_md()
                .bg(self.1)
                .text_color(words)
                .font_family(TEXT)
                .font_weight(FontWeight::BOLD)
                .text_size(px(13.0))
                .line_height(px(18.0))
                .child(self.0.clone()),
        )
    }
}

pub fn tip(
    words: impl Into<SharedString>,
    ink: Hsla,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
    let words = words.into();
    move |_, cx| cx.new(|_| Tip(words.clone(), ink.alpha(1.0))).into()
}

/// Asks something of the window. The view that is pressed is not being changed meanwhile, so
/// it can be told what comes of it.
pub fn press(
    marea: &WeakEntity<Marea>,
    act: impl Fn(&mut Marea, &mut Window, &mut Context<Marea>) + 'static,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
    let marea = marea.clone();
    move |_, window, cx| {
        let _ = marea.update(cx, |m, cx| act(m, window, cx));
    }
}

/// Something pressed to open a page.
pub fn link_to(door: Door, marea: &WeakEntity<Marea>) -> Stateful<Div> {
    let marea = marea.clone();
    div()
        .id("link")
        .role(Role::Link)
        .aria_label(door.title.clone())
        .cursor_pointer()
        .hover(|link| link.underline())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            let _ = marea.update(cx, |m, cx| m.open(door.clone(), window, cx));
        })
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
        .tooltip(tip(name, ink))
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
pub fn artists(song: &Arc<Song>, marea: &WeakEntity<Marea>) -> AnyElement {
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
        .hover(|names| names.underline())
        .on_click(move |click, window, cx| {
            // It may be on a row that plays when it is pressed.
            cx.stop_propagation();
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

fn run(words: &str) -> TextRun {
    TextRun {
        len: words.len(),
        font: letters(words),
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
        .shape_line(text.to_owned().into(), px(size), &[run(text)], None)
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
                .shape_text(title.clone(), px(size), &[run(&title)], Some(px(w)), None)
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
            h,
            song,
            presence,
            inks,
            room: w,
            ..
        } = self.shown.clone();
        // Beside where the sun stands once it has arrived, so that lines never reflow.
        let room = w * 0.7 - (h * 0.36).min(w * 0.24) - SIDE - 30.0;
        let size = self.fit(room, h * 0.57 - 188.0, (h * 0.15).min(128.0), window);
        // Broken here, or a line could begin with the space it was broken at.
        let title = fold(&song.title, room, |t| wide(t, size, window)).join("\n");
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
                        .titled(&title)
                        .text_size(px(size))
                        .line_height(gpui::relative(1.08))
                        .line_clamp(((h * 0.57 - 188.0) / (size * 1.08)).max(1.0) as usize)
                        .text_ellipsis()
                        // Room for the tails of the last line's letters.
                        .pb(px(size * 0.14))
                        .child(title),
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
        w: f32,
        line: f32,
        presence: f32,
        window: &Window,
        cx: &mut Context<Marea>,
    ) -> Vec<AnyElement> {
        let size = (w * 0.036).clamp(24.0, 48.0).round();
        let room = w * 0.83 - (sea.h * 0.2).min(w * 0.14) - SIDE - 24.0;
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
                        .titled(&row.text)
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
    /// In hundredths; nothing is muted.
    pub volume: Option<u32>,
    /// The queue is open.
    pub queue: bool,
}

/// The volume's handle, while it is held.
struct Handle;

impl Render for Handle {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

type Act = fn(&mut Marea, &mut Window, &mut Context<Marea>);

impl Controls {
    fn button(&self, name: &'static str, icon: Icon, size: f32, act: Act) -> AnyElement {
        let (front, foam) = (self.shown.inks.front.color(), self.shown.inks.foam.color());
        let main = matches!(icon, Icon::Play | Icon::Pause);
        let ink = if main { front } else { foam };
        div()
            .id(name)
            .role(Role::Button)
            .aria_label(name)
            .tooltip(tip(name, foam))
            .size(px(size))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .when(main, |b| b.bg(foam))
            .hover(|b| b.bg(foam.opacity(if main { 0.88 } else { 0.16 })))
            .on_click(press(&self.marea, act))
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

impl Controls {
    /// How loud it is, to be pressed or dragged.
    fn slider(&self) -> AnyElement {
        let foam = self.shown.inks.foam.color();
        let full = self.now.volume.unwrap_or(0) as f32 / 100.0;
        let place = Rc::new(Cell::new(gpui::Bounds::default()));
        let seen = place.clone();
        let marea = self.marea.clone();
        let set = move |x: gpui::Pixels, b: gpui::Bounds<gpui::Pixels>, cx: &mut App| {
            let to = (x - b.left()) / b.size.width.max(px(1.0));
            let _ = marea.update(cx, |m, _| m.loud(to as f64));
        };
        let held = set.clone();
        div()
            .id("volume")
            .role(Role::Slider)
            .aria_label(tr("Volume"))
            .w(px(92.0))
            .h(px(32.0))
            .mr_2()
            .flex_none()
            .cursor_pointer()
            .on_mouse_down(
                gpui::MouseButton::Left,
                move |e: &gpui::MouseDownEvent, _, cx| set(e.position.x, place.get(), cx),
            )
            .on_drag(Handle, |_, _, _, cx| cx.new(|_| Handle))
            .on_drag_move(move |e: &gpui::DragMoveEvent<Handle>, _, cx| {
                held(e.event.position.x, e.bounds, cx)
            })
            .child(
                canvas(
                    move |b, _, _| seen.set(b),
                    move |b, _, window, _| {
                        let (x, y) = (b.left().as_f32(), b.center().y.as_f32());
                        let w = b.size.width.as_f32();
                        let line = |to: f32, ink: Hsla| {
                            gpui::fill(draw::rect(x, y - 2.0, w * to, 4.0), ink)
                                .corner_radii(px(2.0))
                        };
                        window.paint_quad(line(1.0, foam.opacity(0.3)));
                        window.paint_quad(line(full, foam));
                        let knob = draw::rect(x + (w - 12.0) * full, y - 6.0, 12.0, 12.0);
                        window.paint_quad(gpui::fill(knob, foam).corner_radii(px(6.0)));
                    },
                )
                .size_full(),
            )
            .into_any_element()
    }
}

impl Render for Controls {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Shown {
            w,
            h,
            song,
            presence,
            inks,
            ..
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
                .child(self.button(tr("Previous Track"), Icon::Previous, 48.0, Marea::previous))
                .child(self.button(play, icon, 60.0, Marea::toggle))
                .child(self.button(tr("Next Track"), Icon::Next, 48.0, Marea::next))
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
                    bar.child(self.button(like, Icon::Heart(now.liked), 48.0, Marea::like))
                        .when(w > 560.0, |bar| {
                            bar.child(self.button(
                                tr("More Options"),
                                Icon::More,
                                48.0,
                                Marea::more,
                            ))
                        })
                })
                .when(w > 860.0, |bar| {
                    let shuffle = Icon::Shuffle(now.shuffle);
                    let again = match now.repeat {
                        Repeat::Off => Icon::Repeat(false, false),
                        Repeat::All => Icon::Repeat(true, false),
                        Repeat::One => Icon::Repeat(true, true),
                    };
                    bar.child(self.button(tr("Shuffle"), shuffle, 48.0, Marea::shuffle))
                        .child(self.button(repeat, again, 48.0, Marea::repeat))
                })
                .when(w > 740.0, |bar| {
                    bar.child(
                        div()
                            .flex_none()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::BOLD)
                            .child(detail),
                    )
                })
                .when(song.is_real() && w > 640.0, |bar| {
                    bar.child(
                        div()
                            .mx_2()
                            .flex_none()
                            .text_size(px(15.0))
                            .child(clock(song.seconds)),
                    )
                })
                .when(w > 480.0, |bar| {
                    let name = match now.volume {
                        Some(_) => tr("Mute"),
                        None => tr("Unmute"),
                    };
                    let icon = Icon::Volume(now.volume.is_some_and(|v| v > 0));
                    bar.child(self.button(name, icon, 44.0, Marea::silence))
                })
                .when(w > 1040.0, |bar| bar.child(self.slider()))
                .child(
                    div()
                        .rounded_full()
                        .when(now.queue, |b| b.bg(inks.foam.color().opacity(0.2)))
                        .child(self.button(tr("Queue"), Icon::Queue, 48.0, Marea::queue)),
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
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let text = self.shown.inks.text.color();
        // While the menu is beside the list there is nothing to open.
        let hidden = !(self.mode == Mode::List && roomy(self.shown.w));
        let open = press(&self.marea, |m, _, cx| m.open_side(cx));
        // In a narrow window the search is only in the menu, which has it too.
        let narrow = self.shown.w < 560.0;
        div()
            .size_full()
            .text_color(text)
            .when(hidden, |all| {
                all.child(
                    at(if narrow { 10.0 } else { SIDE - 32.0 }, 28.0).child(
                        icon_button(tr("Show Sidebar"), Icon::Side, 44.0, text)
                            .occlude()
                            .on_click(open),
                    ),
                )
            })
            .when(self.shown.w > 620.0, |all| {
                all.child(
                    at(if hidden { SIDE + 20.0 } else { SIDE }, 34.0)
                        .font_family(DISPLAY)
                        .text_size(px(24.0))
                        .line_height(px(32.0))
                        .child("Swell"),
                )
            })
            .child(
                at(0.0, 30.0)
                    .left_auto()
                    .right(px(if narrow { 10.0 } else { SIDE - 12.0 }))
                    .flex()
                    .when(!narrow, |all| {
                        all.gap_2().child(
                            icon_button(tr("Search"), Icon::Search, 44.0, text)
                                .occlude()
                                .on_click(press(&self.marea, |m, window, cx| {
                                    m.open(Door::search(), window, cx)
                                })),
                        )
                    })
                    .children(MODES.map(|(mode, name)| {
                        let name = tr(name);
                        div()
                            .id(name)
                            .role(Role::Tab)
                            .aria_label(name)
                            .occlude()
                            .relative()
                            .h(px(44.0))
                            .px(px(if narrow { 9.0 } else { 12.0 }))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(if narrow { 14.0 } else { 16.0 }))
                            .font_weight(FontWeight::BOLD)
                            .hover(|t| t.bg(text.opacity(0.08)))
                            .on_click(press(&self.marea, move |m, window, cx| {
                                m.choose(mode, window, cx)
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
                        icon_button(tr("Main Menu"), Icon::Menu, 44.0, text)
                            .occlude()
                            .on_click(press(&self.marea, |m, window, cx| m.main_menu(window, cx))),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_change_letters_only_when_some_are_missing() {
        for words in [
            "Canciones favoritas",
            "Коллекция",
            "お気に入りの曲",
            "",
            "…",
        ] {
            assert!(has_letters(words), "{words}");
        }
        for words in ["즐겨찾는 곡", "喜欢的曲目"] {
            assert!(!has_letters(words), "{words}");
        }
    }
}

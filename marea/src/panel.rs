//! Everything that is neither the music nor a list of it: the main menu, the preferences, what is
//! written about a song, and signing in. A card over the window, one topic at a time.

mod about;
mod login;
mod preferences;

use gpui::{
    AnyElement, Context, Div, Entity, EventEmitter, FocusHandle, FontWeight, KeyDownEvent,
    MouseButton, Pixels, Point, Role, ScrollHandle, SharedString, Task, WeakEntity, Window, canvas,
    div, prelude::*, px,
};
use std::{future::Future, path::PathBuf, rc::Rc, sync::Arc, time::Duration};

use crate::{
    app::Marea,
    draw::{self, Icon},
    field::{Field, Typed},
    frame::TOP,
    house::House,
    i18n::{tr, trn},
    lists::Door,
    order::Sort,
    playback::SleepTimer,
    player::Swell,
    runtime,
    settings::{self, Settings},
    songs::Songs,
    tidal::{
        Pkce,
        models::{Artist, Credit},
    },
    views::{DISPLAY, Shown, Titled, at, icon_button},
};

const LINE: f32 = 40.0;
const HEAD: f32 = 52.0;

/// What the panel can be about.
#[derive(Clone, Debug, PartialEq)]
pub enum Topic {
    Main,
    Sort,
    Sleep,
    Preferences,
    Quality,
    Normalization,
    Crossfade,
    Output,
    Language,
    /// Asks before emptying one of the caches.
    Clear(Store),
    Blocked,
    SignOut,
    Shortcuts,
    About,
    /// How the song that plays sounds.
    Format,
    TrackCredits(u64),
    AlbumCredits(u64),
    Biography(u64),
    Review(u64),
    /// Nobody is signed in, and why.
    SignIn(Option<SharedString>),
    Browser,
    Device,
}

/// What Swell keeps on the disk.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Store {
    Covers,
    Library,
    Audio,
}

/// What had to be asked for before it could be shown.
#[derive(Clone)]
enum Known {
    /// There was nothing to ask, or the answer is on its way.
    Not,
    Failed(SharedString),
    Credits(Vec<Credit>),
    Text(SharedString),
    Artists(Vec<Artist>),
    Sizes([u64; 3]),
    Devices(Vec<String>),
    /// What to type, and where.
    Code(SharedString, SharedString),
}

/// A topic, as it was left.
struct Level {
    topic: Topic,
    known: Known,
    /// Which of the things that can be pressed the keyboard is on.
    on: Option<usize>,
    scroll: ScrollHandle,
    asking: Option<Task<()>>,
}

type Act = Rc<dyn Fn(&mut Panel, &mut Window, &mut Context<Panel>)>;

/// What stands at the end of a line that can be pressed.
enum Trail {
    None,
    Switch(bool),
    /// One of several to choose from.
    Check(bool),
    /// What is chosen now; pressing shows the rest.
    Value(SharedString),
}

enum Line {
    /// The name of what follows.
    Head(SharedString),
    Words(SharedString),
    /// Something that went wrong.
    Bad(SharedString),
    /// Large, to be read from afar.
    Big(SharedString),
    Pair(SharedString, SharedString),
    Field(Entity<Field>),
    Do {
        title: SharedString,
        more: SharedString,
        trail: Trail,
        act: Act,
    },
    /// What the card is there for, or its opposite.
    Button {
        title: SharedString,
        strong: bool,
        act: Act,
    },
}

fn act(what: impl Fn(&mut Panel, &mut Window, &mut Context<Panel>) + 'static) -> Act {
    Rc::new(what)
}

fn entry(title: impl Into<SharedString>, act: Act) -> Line {
    Line::Do {
        title: title.into(),
        more: SharedString::default(),
        trail: Trail::None,
        act,
    }
}

fn button(title: &str, strong: bool, act: Act) -> Line {
    Line::Button {
        title: bare(title),
        strong,
        act,
    }
}

fn check(title: impl Into<SharedString>, checked: bool, act: Act) -> Line {
    Line::Do {
        title: title.into(),
        more: SharedString::default(),
        trail: Trail::Check(checked),
        act,
    }
}

/// Swell's own words mark the letter that GTK underlines: "_Quit", "종료(_Q)".
fn bare(words: &str) -> SharedString {
    match words.find("(_") {
        Some(at) => {
            let after = words[at..]
                .find(')')
                .map_or("", |end| &words[at + end + 1..]);
            format!("{}{after}", &words[..at]).into()
        }
        None => words.replace('_', "").into(),
    }
}

/// The panel is done.
pub struct Done;

pub struct Panel {
    pub shown: Shown,
    swell: Option<Rc<Swell>>,
    settings: Rc<settings::Store>,
    songs: Entity<Songs>,
    marea: WeakEntity<Marea>,
    /// The topic shown is the last; the rest is what it came from.
    levels: Vec<Level>,
    /// Where it was asked for; nothing if it belongs in the middle.
    at: Option<Point<Pixels>>,
    focus: FocusHandle,
    /// The address where a browser ended up.
    redirect: Entity<Field>,
    pkce: Option<Arc<Pkce>>,
    /// It waits for an answer that cannot be left halfway.
    busy: bool,
    /// What went wrong with the last thing asked.
    wrong: Option<SharedString>,
}

impl EventEmitter<Done> for Panel {}

impl Panel {
    pub fn new(
        (topic, at): (Topic, Option<Point<Pixels>>),
        shown: Shown,
        swell: Option<Rc<Swell>>,
        songs: Entity<Songs>,
        window: &mut Window,
        cx: &mut Context<Self>,
        marea: WeakEntity<Marea>,
    ) -> Self {
        let hint = tr("Paste the address of the “Oops” page");
        let redirect = cx.new(|cx| Field::new(hint, cx).for_address());
        cx.subscribe_in(
            &redirect,
            window,
            |this, _, typed, window, cx| match typed {
                Typed::Changed => cx.notify(),
                Typed::Done => this.finish_browser(cx),
                Typed::Leave => this.back(window, cx),
            },
        )
        .detach();
        let mut this = Self {
            shown,
            swell,
            settings: cx.global::<House>().settings.clone(),
            songs,
            marea,
            levels: Vec::new(),
            at,
            focus: cx.focus_handle(),
            redirect,
            pkce: None,
            busy: false,
            wrong: None,
        };
        this.show(topic, window, cx);
        this
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        // There is nothing else to do while nobody is signed in.
        if self.swell.is_some() {
            cx.emit(Done);
        }
    }

    fn show(&mut self, topic: Topic, window: &mut Window, cx: &mut Context<Self>) {
        self.wrong = None;
        self.levels.push(Level {
            topic,
            known: Known::Not,
            on: None,
            scroll: ScrollHandle::new(),
            asking: None,
        });
        window.focus(&self.focus, cx);
        self.learn(window, cx);
        cx.notify();
    }

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.wrong = None;
        if self.levels.len() < 2 {
            return self.close(cx);
        }
        let left = self.levels.pop();
        if left.is_some_and(|level| level.topic == Topic::Browser) {
            self.pkce = None;
            self.redirect.update(cx, |field, cx| field.set("", cx));
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn level(&self) -> &Level {
        self.levels.last().expect("there is always a topic")
    }

    fn topic(&self) -> &Topic {
        &self.level().topic
    }

    fn set(&mut self, change: impl FnOnce(&mut Settings)) {
        self.settings.update(change);
        crate::glue::poke();
    }

    fn go(topic: Topic) -> Act {
        act(move |this, window, cx| this.show(topic.clone(), window, cx))
    }

    fn open(door: Door) -> Act {
        act(move |this, window, cx| {
            let door = door.clone();
            let _ = this.marea.update(cx, |m, cx| m.open(door, window, cx));
            this.close(cx);
        })
    }

    // ---- What has to be asked for ----------------------------------------------------

    /// Asks for what a topic shows, and keeps the answer if it is still the one shown.
    fn ask<T: 'static>(
        &mut self,
        answer: impl Future<Output = anyhow::Result<T>> + 'static,
        failed: &'static str,
        known: impl FnOnce(T) -> Known + 'static,
        cx: &mut Context<Self>,
    ) {
        let topic = self.topic().clone();
        let task = cx.spawn(async move |this, cx| {
            let known = match answer.await {
                Ok(answer) => known(answer),
                Err(err) => {
                    log::warn!("{failed}: {err:#}");
                    Known::Failed(failed.into())
                }
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(level) = this.levels.iter_mut().find(|l| l.topic == topic) {
                    level.known = known;
                }
                cx.notify();
            });
        });
        if let Some(level) = self.levels.last_mut() {
            level.asking = Some(task);
        }
    }

    fn learn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let api = self.swell.as_ref().map(|swell| swell.api.clone());
        match (self.topic().clone(), api) {
            (Topic::Device, _) => self.ask_for_code(cx),
            (Topic::Browser, _) => self.open_browser(window, cx),
            (Topic::Output, _) => {
                let sinks = runtime::spawn(async {
                    Ok(tokio::task::spawn_blocking(preferences::audio_sinks).await?)
                });
                self.ask(sinks, "could not list the outputs", Known::Devices, cx);
            }
            (Topic::Preferences, _) => self.measure(cx),
            (topic, Some(api)) => self.read(topic, api, cx),
            _ => {}
        }
    }

    // ---- What each topic says -------------------------------------------------------

    fn title(&self) -> SharedString {
        match self.topic() {
            Topic::Main => "Swell".into(),
            Topic::Sort => tr("Sort").into(),
            Topic::Sleep => tr("Sleep Timer").into(),
            Topic::Preferences => bare(tr("_Preferences")),
            Topic::Quality => tr("Streaming Quality").into(),
            Topic::Normalization => tr("Volume Normalisation").into(),
            Topic::Crossfade => tr("Crossfade").into(),
            Topic::Output => tr("Output Device").into(),
            Topic::Language => tr("Language").into(),
            Topic::Clear(store) => store.question().into(),
            Topic::Blocked => tr("Blocked Artists").into(),
            Topic::SignOut => tr("Sign Out?").into(),
            Topic::Shortcuts => bare(tr("_Keyboard Shortcuts")),
            Topic::About => bare(tr("_About Swell")),
            Topic::Format => tr("Audio Format").into(),
            Topic::TrackCredits(_) | Topic::AlbumCredits(_) => tr("Credits").into(),
            Topic::Biography(_) => tr("Biography").into(),
            Topic::Review(_) => tr("Review").into(),
            Topic::SignIn(_) => tr("Welcome to Swell").into(),
            Topic::Browser => tr("Sign In with Browser").into(),
            Topic::Device => tr("Use a Device Code").into(),
        }
    }

    fn lines(&self, cx: &gpui::App) -> Vec<Line> {
        match self.topic() {
            Topic::Main => self.main(),
            Topic::Sort => self.sorts(cx),
            Topic::Sleep => self.sleep(),
            Topic::Preferences => self.preferences(cx),
            Topic::Quality => self.qualities(),
            Topic::Normalization => self.normalizations(),
            Topic::Crossfade => self.crossfades(),
            Topic::Output => self.outputs(),
            Topic::Language => self.languages(),
            Topic::Clear(store) => self.clear(*store),
            Topic::Blocked => self.blocked(),
            Topic::SignOut => self.sign_out(),
            Topic::Shortcuts => about::shortcuts(),
            Topic::About => about::about(),
            Topic::Format => self.format(),
            Topic::TrackCredits(_) | Topic::AlbumCredits(_) => self.credits(),
            Topic::Biography(_) | Topic::Review(_) => self.text(),
            Topic::SignIn(why) => self.sign_in(why.clone()),
            Topic::Browser => self.browser(cx),
            Topic::Device => self.device(),
        }
    }

    fn main(&self) -> Vec<Line> {
        let to = |door: Door| entry(door.title.clone(), Self::open(door));
        let about = |title, more: SharedString, topic| Line::Do {
            title: bare(title),
            more: SharedString::default(),
            trail: Trail::Value(more),
            act: Self::go(topic),
        };
        vec![
            to(Door::home()),
            to(Door::explore()),
            to(Door::search()),
            to(Door::collection()),
            to(Door::history()),
            Line::Head(SharedString::default()),
            about(tr("Sleep Timer"), self.sleep_left(), Topic::Sleep),
            about(tr("Audio Format"), "".into(), Topic::Format),
            about(tr("_Preferences"), "".into(), Topic::Preferences),
            about(tr("_Keyboard Shortcuts"), "".into(), Topic::Shortcuts),
            about(tr("_About Swell"), "".into(), Topic::About),
            Line::Head(SharedString::default()),
            entry(bare(tr("_Sign Out…")), Self::go(Topic::SignOut)),
            entry(bare(tr("_Quit")), act(|_, _, cx| House::quit_soon(cx))),
        ]
    }

    fn sorts(&self, cx: &gpui::App) -> Vec<Line> {
        let (list, sort, down) = self.songs.read(cx).sorting();
        let by = |sort: Sort, down: bool| {
            act(move |this, _, cx| {
                this.songs
                    .update(cx, |songs, cx| songs.sort_by(sort, down, cx));
                cx.notify();
            })
        };
        let mut lines: Vec<_> = Sort::of(&list)
            .iter()
            .map(|s| check(s.name(&list), *s == sort, by(*s, s.starts_down())))
            .collect();
        lines.push(Line::Head(SharedString::default()));
        lines.push(check(tr("Ascending"), !down, by(sort, false)));
        lines.push(check(tr("Descending"), down, by(sort, true)));
        lines
    }

    /// How much is left of the sleep timer, if it runs.
    fn sleep_left(&self) -> SharedString {
        let Some(swell) = &self.swell else {
            return "".into();
        };
        match (
            swell.playback.sleep_timer(),
            swell.playback.sleep_timer_remaining(),
        ) {
            (None, _) => tr("Off").into(),
            (Some(SleepTimer::EndOfTrack), _) => tr("End of Track").into(),
            (_, left) => {
                let minutes = left.unwrap_or_default().as_secs().div_ceil(60);
                tr("{n} min").replace("{n}", &minutes.to_string()).into()
            }
        }
    }

    fn sleep(&self) -> Vec<Line> {
        let Some(swell) = &self.swell else {
            return Vec::new();
        };
        let now = swell.playback.sleep_timer();
        let minutes = |n: u64| Some(SleepTimer::After(Duration::from_secs(n * 60)));
        let choices = [
            (tr("Off"), None),
            (tr("15 Minutes"), minutes(15)),
            (tr("30 Minutes"), minutes(30)),
            (tr("45 Minutes"), minutes(45)),
            (tr("60 Minutes"), minutes(60)),
            (tr("End of Track"), Some(SleepTimer::EndOfTrack)),
        ];
        let choices = choices.into_iter().map(|(name, timer)| {
            let set = act(move |this, _, cx| {
                if let Some(swell) = &this.swell {
                    swell.ask(|p| p.set_sleep_timer(timer));
                    if let Some(words) = sleep_words(swell) {
                        swell.say(&words);
                    }
                }
                this.close(cx);
            });
            check(name, now == timer, set)
        });
        choices.collect()
    }

    // ---- The keyboard ----------------------------------------------------------------

    fn acts(&self, cx: &gpui::App) -> Vec<Act> {
        let act = |line: Line| match line {
            Line::Do { act, .. } | Line::Button { act, .. } => Some(act),
            _ => None,
        };
        self.lines(cx).into_iter().filter_map(act).collect()
    }

    fn step(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let lines = self.lines(cx);
        let pressed = |line: &Line| matches!(line, Line::Do { .. } | Line::Button { .. });
        let n = lines.iter().filter(|line| pressed(line)).count();
        window.focus(&self.focus, cx);
        let Some(level) = self.levels.last_mut() else {
            return;
        };
        if n == 0 {
            // Only words: they move.
            let by = if back { 80.0 } else { -80.0 };
            let mut at = level.scroll.offset();
            at.y = (at.y + px(by)).clamp(-level.scroll.max_offset().y, px(0.0));
            level.scroll.set_offset(at);
            return cx.notify();
        }
        let to = match (level.on, back) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        level.on = Some(to);
        let row = (lines.iter().enumerate())
            .filter(|(_, line)| pressed(line))
            .nth(to);
        if let Some((row, _)) = row {
            level.scroll.scroll_to_item(row);
        }
        cx.notify();
    }

    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let act = self
            .level()
            .on
            .and_then(|i| self.acts(cx).into_iter().nth(i));
        if let Some(act) = act {
            act(self, window, cx);
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        let typing = !self.focus.is_focused(window);
        if keys.modifiers.modified() && !keys.modifiers.shift {
            return;
        }
        match keys.key.as_str() {
            "escape" => self.back(window, cx),
            "left" | "backspace" if !typing => self.back(window, cx),
            "up" => self.step(true, window, cx),
            "down" => self.step(false, window, cx),
            "tab" => self.step(keys.modifiers.shift, window, cx),
            "enter" | "space" | "right" if !typing => self.enter(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    // ---- How it looks ----------------------------------------------------------------

    /// `i` counts the lines that can be pressed.
    fn line(&self, i: usize, line: Line, cx: &mut Context<Self>) -> AnyElement {
        let inks = &self.shown.inks;
        let (ink, ground) = (inks.foam.color(), inks.front.color());
        let on = self.level().on == Some(i);
        let words = |size: f32| {
            div()
                .px_5()
                .py(px(6.0))
                .text_size(px(size))
                .line_height(gpui::relative(1.45))
        };
        match line {
            Line::Head(name) if name.is_empty() => div()
                .h(px(13.0))
                .pt(px(6.0))
                .px_5()
                .child(div().h(px(1.0)).bg(ink.opacity(0.25)))
                .into_any_element(),
            Line::Head(name) => div()
                .px_5()
                .pt(px(18.0))
                .pb(px(4.0))
                .titled(&name)
                .text_size(px(16.0))
                .line_height(px(24.0))
                .child(name)
                .into_any_element(),
            Line::Words(text) => words(15.0).child(text).into_any_element(),
            Line::Bad(text) => words(15.0)
                .font_weight(FontWeight::BOLD)
                .child(text)
                .into_any_element(),
            Line::Big(text) => div()
                .py_3()
                .text_center()
                .font_family(DISPLAY)
                .text_size(px(38.0))
                .line_height(px(50.0))
                .child(text)
                .into_any_element(),
            Line::Pair(name, value) => div()
                .px_5()
                .py(px(5.0))
                .flex()
                .gap_4()
                .text_size(px(15.0))
                .line_height(px(21.0))
                .child(div().w(px(150.0)).flex_none().opacity(0.8).child(name))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_weight(FontWeight::BOLD)
                        .child(value),
                )
                .into_any_element(),
            Line::Field(field) => div()
                .mx_5()
                .my_2()
                .text_size(px(18.0))
                .line_height(px(28.0))
                .child(field)
                .child(
                    canvas(
                        |_, _, _| {},
                        move |b, _, window, _| draw::paint_underline(b, ink, window),
                    )
                    .w_full()
                    .h(px(8.0)),
                )
                .into_any_element(),
            Line::Button { title, strong, act } => div()
                .px_5()
                .py(px(5.0))
                .child(
                    div()
                        .id(("button", i))
                        .role(Role::Button)
                        .aria_label(title.clone())
                        .h(px(42.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .border_2()
                        .border_color(match (on, strong) {
                            (false, _) => ink.opacity(0.0),
                            (_, true) => inks.accent.color(),
                            (_, false) => ink,
                        })
                        .text_size(px(16.0))
                        .font_weight(FontWeight::BOLD)
                        .map(|b| match strong {
                            true => b.bg(ink).text_color(ground),
                            false => b.bg(ink.opacity(0.14)),
                        })
                        .when(self.busy, |b| b.opacity(0.5))
                        .when(!self.busy, |b| {
                            b.cursor_pointer()
                                .hover(|b| b.opacity(0.85))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    act(this, window, cx);
                                }))
                        })
                        .child(title),
                )
                .into_any_element(),
            Line::Do {
                title,
                more,
                trail,
                act,
            } => {
                let (role, spoken) = match &trail {
                    Trail::Switch(_) => (Role::Switch, title.clone()),
                    Trail::Check(_) => (Role::MenuItemRadio, title.clone()),
                    Trail::Value(value) => (Role::Button, format!("{title}: {value}").into()),
                    Trail::None => (Role::Button, title.clone()),
                };
                let icon = |icon, size: f32| {
                    canvas(
                        |_, _, _| {},
                        move |b, _, window, _| draw::paint_icon(icon, b, ink, window),
                    )
                    .size(px(size))
                    .flex_none()
                    .into_any_element()
                };
                let mut end = Vec::new();
                match trail {
                    Trail::None | Trail::Check(false) => {}
                    Trail::Check(true) => end.push(icon(Icon::Check, 17.0)),
                    Trail::Value(value) => {
                        end.push(
                            div()
                                .max_w(px(190.0))
                                .truncate()
                                .opacity(0.8)
                                .child(value)
                                .into_any_element(),
                        );
                        end.push(icon(Icon::Onward, 13.0));
                    }
                    Trail::Switch(on) => end.push(
                        div()
                            .w(px(46.0))
                            .h(px(26.0))
                            .p(px(4.0))
                            .flex_none()
                            .flex()
                            .when(on, |s| s.justify_end())
                            .rounded_full()
                            .bg(ink.opacity(if on { 1.0 } else { 0.3 }))
                            .child(div().size(px(18.0)).rounded_full().bg(if on {
                                ground
                            } else {
                                ink
                            }))
                            .into_any_element(),
                    ),
                }
                div()
                    .id(("line", i))
                    .role(role)
                    .aria_label(spoken)
                    .min_h(px(LINE))
                    .px_5()
                    .py(px(5.0))
                    .flex()
                    .items_center()
                    .gap_3()
                    .cursor_pointer()
                    .text_size(px(15.0))
                    .line_height(px(21.0))
                    .when(on, |line| line.bg(ink.opacity(0.18)))
                    .hover(|line| line.bg(ink.opacity(0.12)))
                    .on_click(cx.listener(move |this, _, window, cx| act(this, window, cx)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().font_weight(FontWeight::BOLD).child(title))
                            .when(!more.is_empty(), |line| {
                                line.child(
                                    div()
                                        .text_size(px(14.0))
                                        .line_height(px(19.0))
                                        .opacity(0.8)
                                        .child(more),
                                )
                            }),
                    )
                    .children(end)
                    .into_any_element()
            }
        }
    }

    fn head(&self, cx: &mut Context<Self>) -> Div {
        let ink = self.shown.inks.foam.color();
        let deep = self.levels.len() > 1;
        let shut = !deep && self.swell.is_some() && self.at.is_none();
        div()
            .min_h(px(HEAD))
            .flex_none()
            .pl(px(if deep { 8.0 } else { 20.0 }))
            .pr_2()
            .flex()
            .items_center()
            .gap_1()
            .when(deep, |head| {
                head.child(
                    icon_button(tr("Back"), Icon::Back, 38.0, ink)
                        .on_click(cx.listener(|this, _, window, cx| this.back(window, cx))),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .py_2()
                    .titled(&self.title())
                    .text_size(px(19.0))
                    .line_height(px(26.0))
                    .child(self.title()),
            )
            .when(shut, |head| {
                head.child(
                    icon_button(tr("Close"), Icon::Cross, 38.0, ink)
                        .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                )
            })
    }
}

/// What the sleep timer is going to do.
fn sleep_words(swell: &Swell) -> Option<String> {
    let left = swell.playback.sleep_timer_remaining();
    Some(match swell.playback.sleep_timer()? {
        SleepTimer::EndOfTrack => tr("Sleep timer: stops at the end of this track").to_owned(),
        SleepTimer::After(_) => {
            let minutes = left.unwrap_or_default().as_secs().div_ceil(60);
            trn(
                "Sleep timer: stops in {n} minute",
                "Sleep timer: stops in {n} minutes",
                minutes,
            )
            .replace("{n}", &minutes.to_string())
        }
    })
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Shown { w, h, inks, .. } = self.shown.clone();
        // What is only a choice opens where it was asked for.
        let small = matches!(self.topic(), Topic::Main | Topic::Sort | Topic::Sleep);
        let place = self.at.filter(|_| small);
        let wide = if small { 290.0 } else { 460.0_f32 }.min(w - 24.0);
        let mut pressed = 0;
        let lines: Vec<_> = self
            .lines(cx)
            .into_iter()
            .map(|line| {
                let i = pressed;
                pressed += matches!(line, Line::Do { .. } | Line::Button { .. }) as usize;
                self.line(i, line, cx)
            })
            .collect();
        let card = div()
            .id("panel-card")
            .role(Role::Dialog)
            .aria_label(self.title())
            .occlude()
            .w(px(wide))
            .max_h(px((h - 2.0 * TOP - 8.0).min(680.0)))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(18.0))
            .shadow_lg()
            .border_1()
            .border_color(inks.foam.color().opacity(0.3))
            .bg(inks.front.color())
            .text_color(inks.foam.color())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.head(cx))
            .child(
                div()
                    .id("lines")
                    .flex_1()
                    .min_h_0()
                    .pb_3()
                    .overflow_y_scroll()
                    .track_scroll(&self.level().scroll)
                    .children(lines),
            );
        let veil = inks.sky.color();
        at(0.0, 0.0)
            .id("panel")
            .size_full()
            .occlude()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_any_mouse_down(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                if !this.busy {
                    this.close(cx);
                }
            }))
            .map(|all| match place {
                Some(place) => {
                    let x = place.x.as_f32().min(w - wide - 12.0).max(12.0);
                    let y = place.y.as_f32();
                    // As high as there is room for it; near the bottom it opens upwards.
                    let card = card.absolute().left(px(x));
                    all.child(if y > h * 0.6 {
                        card.bottom(px((h - y).max(12.0)))
                    } else {
                        card.top(px(y.max(TOP))).max_h(px(h - y.max(TOP) - 12.0))
                    })
                }
                None => all
                    .bg(veil.opacity(0.7))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(card),
            })
    }
}

fn cache_dir() -> PathBuf {
    gtk::glib::user_cache_dir().join("swell-player")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_underlined_letter_is_not_shown() {
        assert_eq!(bare("_Quit"), "Quit");
        assert_eq!(bare("Cerrar _sesión…"), "Cerrar sesión…");
        assert_eq!(bare("終了(_Q)"), "終了");
        assert_eq!(bare("サインアウト(_O)…"), "サインアウト…");
    }
}

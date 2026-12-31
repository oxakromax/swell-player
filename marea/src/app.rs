//! What the player is doing, how it moves from one moment to the next, and when to draw it.

use gpui::{
    Context, Entity, FocusHandle, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, NavigationDirection, Role, ScrollEvent, SharedString, Task, Window, canvas,
    div, fill, prelude::*, px,
};
use std::{
    collections::HashMap,
    mem,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use crate::{
    covers,
    draw::rect,
    house::{House, Stay},
    i18n::tr,
    library::Item,
    lists::{Door, List},
    menu::{Ask, Closed, Menu, Subject},
    palette::Palette,
    panel::{Done, Panel, Topic},
    playback::{Event, PlayState},
    player::{News, Offer, Swell},
    runtime,
    scene::Scene,
    sea::{Art, BAND, Drop, Sea},
    settings::Repeat,
    side::{self, Places, Side},
    song::{Song, Words},
    songs::Songs,
    tidal,
    video::{Film, Frame},
    views::{
        self, Controls, Heading, Now, SIDE, Shown, Tabs, Titled, Verses, at, clock, keep, tell,
    },
    wave::{self, Heard},
};

const CHANGE_SECONDS: f32 = 2.2;
/// A sea nobody is touching needs no more than 60 pictures a second, whatever the screen can show.
const AMBIENT_SECONDS: f32 = 1.0 / 60.0;
/// Refreshes closer together than this are those of a screen faster than the sea.
const SWIFT_SECONDS: f32 = 0.0124;
/// How many of them in a row it takes to believe it.
const SURE: u8 = 3;
/// After this many pictures the screen is looked at again: the window may be on another one.
const NAPS: u8 = 120;
/// How long dusk waits for a cover that does not come.
const PATIENCE: f32 = 4.0;
/// How often the player is asked where the song is; in between, time just passes.
const ASK_SECONDS: f32 = 0.5;
/// How long the lyrics stay where a hand left them.
const BROWSING_SECONDS: f32 = 4.0;
/// A song skipped at once is not worth listening to in the background.
const LISTEN_AFTER: Duration = Duration::from_millis(1500);
/// Pictures asked for and not wanted for this long mean that the window cannot be seen.
const UNSEEN: Duration = Duration::from_secs(2);
/// What stands for a song's wave until it is known.
const UNKNOWN_WAVE: f32 = 0.1;
const TOAST: Duration = Duration::from_secs(4);
/// The same when there is something to press.
const OFFER: Duration = Duration::from_secs(8);
/// And when it has to be seen, by someone who may be away.
const NOTICE: Duration = Duration::from_secs(10 * 60);
/// What albums wear changes rarely.
const ALBUM_FRESH: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    List,
    Playing,
    Lyrics,
}

/// Their names are looked up in Swell's own translations.
pub const MODES: [(Mode, &str); 3] = [
    (Mode::List, "Collection"),
    (Mode::Playing, "Playing"),
    (Mode::Lyrics, "Lyrics"),
];

/// A critically damped spring: it can be redirected mid-flight.
#[derive(Clone, Copy)]
struct Spring {
    at: f32,
    speed: f32,
    stiffness: f32,
}

impl Spring {
    fn new(at: f32, stiffness: f32) -> Self {
        Self {
            at,
            speed: 0.0,
            stiffness,
        }
    }

    fn step(&mut self, target: f32, dt: f32) -> bool {
        let w = self.stiffness;
        let d = self.at - target;
        let c = self.speed + w * d;
        let decay = (-w * dt).exp();
        self.at = target + (d + c * dt) * decay;
        self.speed = (self.speed - w * c * dt) * decay;
        let settled = (self.at - target).abs() < 0.001 && self.speed.abs() < 0.01;
        if settled {
            (self.at, self.speed) = (target, 0.0);
        }
        !settled
    }
}

#[derive(Clone, Copy)]
pub struct Start {
    pub mode: Option<Mode>,
    /// Shows how many pictures a second are being drawn.
    pub meter: bool,
}

/// The song that is coming.
#[derive(Clone)]
struct Change {
    song: Arc<Song>,
    /// How far the change has got, 0 to 1. The new song is there from the middle on.
    at: f32,
    waited: f32,
}

/// Where the lyrics are while a hand moves them.
struct Browsing {
    line: f32,
    age: f32,
}

/// Pictures drawn in the last second.
#[derive(Default)]
struct Meter {
    shown: bool,
    since: Option<Instant>,
    drawn: u32,
    rate: f32,
}

/// Something said for a moment, and what can be done about it.
struct Toast {
    words: SharedString,
    offer: Option<Offer>,
    _silence: Task<()>,
}

pub struct Marea {
    swell: Option<Rc<Swell>>,
    /// The covers ready to be shown: the current one and the next.
    scenes: HashMap<SharedString, Scene>,
    coming: HashMap<SharedString, Task<()>>,
    plain: Option<Scene>,
    /// What is in the sky, and whose cover it is.
    scene: Scene,
    worn: SharedString,
    /// The album's animated cover, its last picture, and how much of it is there.
    film: Option<Film>,
    album: u64,
    frame: Option<Frame>,
    filmed: f32,
    filming: Option<Task<()>>,
    waves: HashMap<u64, Arc<Vec<f32>>>,
    listening: Option<Task<()>>,
    /// Where those songs beat.
    beats: HashMap<u64, Arc<Vec<u8>>>,
    /// The song's wave as drawn: it rises from a flat sea once it is known.
    curve: Arc<Vec<f32>>,
    raised: Spring,
    verses: Option<Verses>,
    reading: Option<Task<()>>,
    browsing: Option<Browsing>,
    song: Arc<Song>,
    /// Of the song that sounds, which may still be rising.
    seconds: f32,
    /// Where the song that is setting was left.
    left: f32,
    ask_in: f32,
    state: PlayState,
    now: Now,
    mode: Mode,
    /// How present each view is: list, playing, lyrics.
    views: [Spring; 3],
    swelling: Spring,
    line: Spring,
    clock: f32,
    change: Option<Change>,
    drops: Vec<Drop>,
    hover: Option<f32>,
    /// Where the song is being dragged to.
    dragging: Option<f32>,
    toast: Option<Toast>,
    /// What is asked over everything else.
    menu: Option<Entity<Menu>>,
    panel: Option<Entity<Panel>>,
    /// Nobody can see the window.
    asleep: bool,
    /// The cover that comes next is that of a song already here.
    returning: bool,
    _watch: Task<()>,
    /// The window's bar is pressed: if the hand moves, so does the window.
    pub gripped: bool,
    /// Whether a next picture has been asked for.
    awake: bool,
    /// The wait for the next picture, on a screen faster than the sea.
    nap: Option<Task<()>>,
    naps: u8,
    /// The next picture was not asked for at a refresh, so it says nothing about the screen.
    napped: bool,
    /// Quick refreshes seen in a row.
    swift: u8,
    last: Instant,
    meter: Meter,
    songs_view: Entity<Songs>,
    /// The queue, which stays open whatever else is shown, and how much of it is there.
    queue_view: Entity<Songs>,
    queued: bool,
    aside: Spring,
    /// The menu of pages, and whether it is open where it has no place of its own.
    side: Entity<Side>,
    siding: bool,
    heading: Entity<Heading>,
    controls: Entity<Controls>,
    tabs: Entity<Tabs>,
    focus: FocusHandle,
}

impl Marea {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let start = cx.global::<House>().start;
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // It may already be known what plays: see `settle`.
        let dressed = House::to_wear(cx);
        let plain = dressed.is_none().then(Scene::plain);
        let scene = dressed
            .or(plain.clone())
            .expect("there is one or the other");
        let song = Song::saying("Swell", tr("Loading…"));
        let shown = Shown {
            w: 0.0,
            h: 0.0,
            room: 0.0,
            song: song.clone(),
            presence: 0.0,
            inks: scene.inks,
        };
        let marea = cx.weak_entity();
        let mode = start.mode.unwrap_or(Mode::Playing);
        let on = |m| Spring::new((mode == m) as u8 as f32, 5.5);
        let mut this = Self {
            swell: None,
            scenes: HashMap::new(),
            coming: HashMap::new(),
            scene,
            plain,
            worn: SharedString::default(),
            film: None,
            album: 0,
            frame: None,
            filmed: 0.0,
            filming: None,
            waves: HashMap::new(),
            beats: HashMap::new(),
            listening: None,
            curve: Arc::new(vec![UNKNOWN_WAVE; wave::POINTS]),
            raised: Spring::new(0.0, 3.0),
            verses: None,
            reading: None,
            browsing: None,
            song,
            seconds: 0.0,
            left: 0.0,
            ask_in: 0.0,
            state: PlayState::Stopped,
            now: Now::default(),
            mode,
            views: [on(Mode::List), on(Mode::Playing), on(Mode::Lyrics)],
            swelling: Spring::new(0.0, 2.4),
            line: Spring::new(-1.0, 6.0),
            clock: 3.0,
            change: None,
            drops: Vec::new(),
            hover: None,
            dragging: None,
            toast: None,
            menu: None,
            panel: None,
            asleep: false,
            returning: false,
            _watch: Task::ready(()),
            gripped: false,
            awake: false,
            nap: None,
            naps: 0,
            napped: false,
            swift: 0,
            last: Instant::now(),
            meter: Meter {
                shown: start.meter,
                ..Default::default()
            },
            songs_view: {
                let (shown, home, marea) = (shown.clone(), focus.clone(), marea.clone());
                cx.new(|cx| Songs::new(shown, false, home, marea, window, cx))
            },
            queue_view: {
                let (shown, home, marea) = (shown.clone(), focus.clone(), marea.clone());
                cx.new(|cx| Songs::new(shown, true, home, marea, window, cx))
            },
            queued: false,
            aside: Spring::new(0.0, 9.0),
            side: cx.new(|_| Side::new(shown.clone(), marea.clone())),
            siding: false,
            heading: cx.new(|_| Heading {
                shown: shown.clone(),
                fits: HashMap::new(),
                marea: marea.clone(),
            }),
            controls: cx.new(|_| Controls {
                shown: shown.clone(),
                now: Now::default(),
                marea: marea.clone(),
            }),
            tabs: cx.new(|_| Tabs { shown, mode, marea }),
            focus,
        };
        cx.observe_window_bounds(window, |this, window, cx| {
            this.tell_views(window, cx);
            cx.notify();
        })
        .detach();
        for songs in [this.songs_view.clone(), this.queue_view.clone()] {
            cx.subscribe_in(&songs, window, |this, songs, ask: &Ask, window, cx| {
                let ask = match ask {
                    Ask::Menu(subject, at) => Ask::Menu(subject.clone(), *at),
                    Ask::NewPlaylist => Ask::NewPlaylist,
                    Ask::Panel(topic, at) => Ask::Panel(topic.clone(), *at),
                };
                this.ask_from(ask, songs.clone(), window, cx);
            })
            .detach();
        }
        // The page may have changed by itself.
        cx.observe(&this.songs_view, |this, _, cx| this.tell_side(cx))
            .detach();
        House::ask(crate::link::Ask::Focused(window.is_window_active()), cx);
        cx.observe_window_activation(window, |_, window, cx| {
            House::ask(crate::link::Ask::Focused(window.is_window_active()), cx);
        })
        .detach();
        cx.observe_window_visibility(window, |this, _, window, cx| {
            if window.is_visible() {
                this.rise(window, cx);
            } else {
                this.sleep(window, cx);
            }
        })
        .detach();
        // Not every desktop says that a window cannot be seen, but none asks it for pictures.
        this._watch = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(UNSEEN).await;
                let watched = this.update_in(cx, |this, window, cx| {
                    if this.awake && this.nap.is_none() && this.last.elapsed() > UNSEEN {
                        this.sleep(window, cx);
                    }
                });
                if watched.is_err() {
                    return;
                }
            }
        });
        this.settle(window, cx);
        this.tell_views(window, cx);
        this
    }

    /// Someone has signed in or out, or the window has just opened.
    pub fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.panel = None;
        self.toast = None;
        let stay = House::stay(cx);
        if let Stay::In(swell) = stay {
            self.swell = Some(swell.clone());
            self.songs_view
                .update(cx, |songs, cx| songs.connect(swell.clone(), cx));
            self.queue_view
                .update(cx, |songs, cx| songs.connect(swell.clone(), cx));
            self.state = swell.playback.state();
            let song = swell.playback.current();
            if song.is_none() && cx.global::<House>().start.mode.is_none() {
                self.show(Mode::List, window, cx);
            }
            self.song = Song::nothing();
            let dressed = House::dressed(cx);
            match (song.map(Song::new), dressed) {
                // It was playing before there was a window: nothing has to rise.
                (Some(song), Some((cover, scene))) if song.cover == cover => {
                    self.song = song;
                    self.wear(cover, scene, cx);
                    self.asleep = true;
                    self.rise(window, cx);
                }
                (Some(song), _) => self.follow(song, window, cx),
                (None, _) => {}
            }
            self.options(cx);
        } else {
            self.swell = None;
            for songs in [&self.songs_view, &self.queue_view] {
                songs.update(cx, |songs, cx| songs.sign_out(cx));
            }
            self.queued = false;
            self.siding = false;
            self.state = PlayState::Stopped;
            self.now = Now::default();
            self.change = None;
            self.waves.clear();
            self.song = match &stay {
                Stay::Out(_) => Song::saying("Swell", ""),
                _ => Song::saying("Swell", tr("Loading…")),
            };
            self.undress(None, cx);
            self.verses = None;
            self.show(Mode::Playing, window, cx);
            if let Stay::Out(why) = stay {
                self.open_panel(Topic::SignIn(why), None, window, cx);
            }
        }
        self.tell_lines(cx);
        self.tell_views(window, cx);
        self.wake(window, cx);
    }

    // ---- Out of sight ---------------------------------------------------------------

    /// Nobody can see the window: the music goes on, and the pictures are let go of. Only a light
    /// copy of the cover stays, so that the window comes back as it was left.
    fn sleep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asleep {
            return;
        }
        self.asleep = true;
        if self.nap.take().is_some() {
            // Nothing else was going to ask for the next picture: `wake` has to.
            self.awake = false;
        }
        if let Some(change) = self.change.take() {
            self.pass_to(change.song);
        }
        self.listening = None;
        self.drops.clear();
        let cover = self.song.cover.clone();
        let here = match self.scenes.get(&cover) {
            Some(scene) => Some(scene.light()),
            None => (self.worn == cover).then(|| self.scene.clone()),
        };
        let lost = here.is_none();
        self.undress(here.map(|scene| (cover, scene)), cx);
        if lost {
            self.prepare(&self.song.clone(), window, cx);
        }
        for songs in [&self.songs_view, &self.queue_view] {
            songs.update(cx, |songs, cx| songs.undress(cx));
        }
        crate::mem::trim_soon();
        crate::glue::poke();
    }

    /// Lets go of the covers, in memory and on the graphics card, except for one to stay in.
    fn undress(&mut self, stay: Option<(SharedString, Scene)>, cx: &mut Context<Self>) {
        self.film = None;
        self.filming = None;
        self.album = 0;
        self.filmed = 0.0;
        if let Some(frame) = self.frame.take() {
            frame.discard(cx);
        }
        self.coming.clear();
        match stay {
            Some((cover, scene)) => {
                self.wear(cover, scene, cx);
                self.forget_plain(cx);
            }
            None => self.wear_plain(cx),
        }
        for (_, scene) in self.scenes.drain() {
            for picture in scene.pictures() {
                cx.drop_image(picture, None);
            }
        }
    }

    /// The sun without a cover, which is only kept while there is a use for it.
    fn plain(&mut self) -> Scene {
        self.plain.get_or_insert_with(Scene::plain).clone()
    }

    fn wear_plain(&mut self, cx: &mut Context<Self>) {
        let plain = self.plain();
        self.wear(SharedString::default(), plain, cx);
    }

    fn forget_plain(&mut self, cx: &mut Context<Self>) {
        for picture in self.plain.take().into_iter().flat_map(Scene::pictures) {
            cx.drop_image(picture, None);
        }
    }

    /// Puts a cover in the sky. The one that was there is let go of if nothing else keeps it.
    fn wear(&mut self, cover: SharedString, scene: Scene, cx: &mut Context<Self>) {
        let kept = self.worn.is_empty() || self.scenes.contains_key(&self.worn);
        self.worn = cover;
        let old = mem::replace(&mut self.scene, scene);
        if !kept {
            for picture in old.pictures() {
                cx.drop_image(picture, None);
            }
        }
    }

    /// The song that plays now, without anything to see.
    fn pass_to(&mut self, song: Arc<Song>) {
        if song != self.song {
            self.song = song;
            self.browsing = None;
            self.verses = None;
            self.reading = None;
            self.raised = Spring::new(0.0, self.raised.stiffness);
            self.curve = Arc::new(vec![UNKNOWN_WAVE; wave::POINTS]);
        }
    }

    /// The window can be seen again: the sun comes up where the song has got to.
    fn rise(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !mem::take(&mut self.asleep) {
            return;
        }
        self.returning = true;
        self.last = Instant::now();
        self.ask_in = ASK_SECONDS;
        let told = self.swell.as_ref().and_then(|s| s.playback.position());
        self.seconds = told.unwrap_or(0.0) as f32;
        self.line = Spring::new(self.sung(), self.line.stiffness);
        let song = self.song.clone();
        self.prepare(&song, window, cx);
        self.film(cx);
        if self.verses.is_none() && self.reading.is_none() {
            self.read(window, cx);
        }
        self.look_ahead(window, cx);
        self.options(cx);
        self.wake(window, cx);
    }

    // ---- What the player says ---------------------------------------------------

    pub fn hear(&mut self, news: News, window: &mut Window, cx: &mut Context<Self>) {
        match news {
            News::Player(Event::Track(song)) => {
                let song = song.map_or_else(Song::nothing, Song::new);
                self.follow(song, window, cx);
            }
            News::Player(Event::State(state)) => {
                self.state = state;
                self.ask_in = 0.0;
                self.options(cx);
            }
            News::Player(Event::Seeked(to)) => {
                self.seconds = to as f32;
                self.ask_in = ASK_SECONDS;
            }
            News::Player(Event::Queue) => {
                self.queue_view.update(cx, |songs, cx| songs.refresh(cx));
                self.look_ahead(window, cx);
            }
            News::Player(Event::Options | Event::Format(_)) => self.options(cx),
            News::Player(Event::SleepTimer) | News::Updates => {
                if let Some(panel) = &self.panel {
                    panel.update(cx, |_, cx| cx.notify());
                }
            }
            News::Player(Event::Error(words)) | News::Problem(words) => self.say(words, None, cx),
            News::Done(words, offer) => self.say(words, Some(offer), cx),
            News::Library => {
                self.songs_view
                    .update(cx, |songs, cx| songs.library_changed(window, cx));
                self.tell_lines(cx);
                self.options(cx);
            }
            // The house takes care of this one.
            News::Expired => {}
        }
        self.tell_side(cx);
        self.wake(window, cx);
    }

    /// Reads again what the buttons show.
    fn options(&mut self, cx: &mut Context<Self>) {
        let Some(swell) = &self.swell else { return };
        let playback = &swell.playback;
        self.now = Now {
            playing: matches!(self.state, PlayState::Playing | PlayState::Loading),
            waiting: self.state == PlayState::Loading,
            liked: swell.is_liked(&Item::Track(self.song.id)),
            shuffle: playback.shuffle(),
            repeat: playback.repeat(),
            format: playback.format().unwrap_or_default().into(),
            volume: (!playback.is_muted()).then(|| (playback.volume() * 100.0).round() as u32),
            queue: self.queued,
        };
        tell(&self.controls, self.now.clone(), |v| &mut v.now, cx);
    }

    fn follow(&mut self, song: Arc<Song>, window: &mut Window, cx: &mut Context<Self>) {
        let begun = self.swell.as_ref().and_then(|s| s.playback.position());
        let left = self.seconds;
        self.seconds = begun.unwrap_or(0.0) as f32;
        self.ask_in = ASK_SECONDS;
        self.dragging = None;
        if self.asleep {
            self.pass_to(song.clone());
            // Its cover has to be there when the window comes back.
            if song.cover.is_empty() {
                self.wear_plain(cx);
            } else if self.worn != song.cover {
                self.coming.clear();
                self.prepare(&song, window, cx);
            }
            return;
        }
        if song.cover.is_empty() {
            self.plain();
        } else {
            self.prepare(&song, window, cx);
        }
        match &mut self.change {
            // Until the old sun has set, only what rises next changes.
            Some(change) if change.at < 0.5 => {
                change.song = song;
                change.waited = 0.0;
            }
            // The one that was rising goes down from where it had got to.
            Some(change) => {
                self.left = left;
                *change = Change {
                    song,
                    at: 1.0 - change.at,
                    waited: 0.0,
                };
            }
            // The same one again: only its time changes.
            None if song == self.song => {}
            None => {
                self.left = left;
                self.change = Some(Change {
                    song,
                    // At the start there is no other song to see off.
                    at: if self.song.is_real() { 0.0 } else { 0.3 },
                    waited: 0.0,
                });
            }
        }
    }

    /// The old sun is under the water: from here on, everything is of the new song.
    fn arrive(&mut self, song: Arc<Song>, window: &mut Window, cx: &mut Context<Self>) {
        let again = song == self.song;
        self.song = song;
        let cover = self.song.cover.clone();
        match self.scenes.get(&cover).cloned() {
            Some(scene) => self.wear(cover, scene, cx),
            None => self.wear_plain(cx),
        }
        if !again {
            self.browsing = None;
            self.raised = Spring::new(0.0, self.raised.stiffness);
            self.curve = Arc::new(vec![UNKNOWN_WAVE; wave::POINTS]);
            self.read(window, cx);
            self.film(cx);
        }
        self.line = Spring::new(self.sung(), self.line.stiffness);
        self.options(cx);
        self.returning = false;
        self.look_ahead(window, cx);
        self.forget(cx);
    }

    fn say(
        &mut self,
        words: impl Into<SharedString>,
        offer: Option<Offer>,
        cx: &mut Context<Self>,
    ) {
        let long = match &offer {
            Some(offer) if offer.stays() => NOTICE,
            Some(_) => OFFER,
            None => TOAST,
        };
        let silence = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(long).await;
            let _ = this.update(cx, |this, cx| {
                this.toast = None;
                cx.notify();
            });
        });
        self.toast = Some(Toast {
            words: words.into(),
            offer,
            _silence: silence,
        });
        cx.notify();
    }

    /// Does what the last thing said offers.
    fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.toast.take().and_then(|toast| toast.offer) {
            Some(Offer::Undo(undo)) => self.songs_view.update(cx, undo),
            Some(Offer::Open(door)) => self.open(door, window, cx),
            Some(offer) => offer.take(cx),
            None => {}
        }
        cx.notify();
    }

    /// Opens a menu, or whatever else has to be asked, over the window.
    pub fn ask_for(&mut self, ask: Ask, window: &mut Window, cx: &mut Context<Self>) {
        let songs = self.songs_view.clone();
        self.ask_from(ask, songs, window, cx);
    }

    /// The same, about the songs of one of the lists.
    fn ask_from(
        &mut self,
        ask: Ask,
        songs: Entity<Songs>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(swell) = self.swell.clone() else {
            return;
        };
        if let Ask::Panel(topic, at) = ask {
            return self.open_panel(topic, at, window, cx);
        }
        let shown = self.shown(window, 1.0);
        let marea = cx.weak_entity();
        let menu = cx.new(|cx| Menu::new(ask, shown, swell, songs, window, cx, marea));
        cx.subscribe_in(&menu, window, |this, menu, _: &Closed, window, cx| {
            if this.menu.as_ref() == Some(menu) {
                this.menu = None;
                this.take_keys(window, cx);
                cx.notify();
            }
        })
        .detach();
        self.menu = Some(menu);
        cx.notify();
    }

    fn open_panel(
        &mut self,
        topic: Topic,
        at: Option<gpui::Point<gpui::Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (shown, songs) = (self.shown(window, 1.0), self.songs_view.clone());
        let (swell, marea) = (self.swell.clone(), cx.weak_entity());
        let panel = cx.new(|cx| Panel::new((topic, at), shown, swell, songs, window, cx, marea));
        cx.subscribe_in(&panel, window, |this, panel, _: &Done, window, cx| {
            if this.panel.as_ref() == Some(panel) {
                this.panel = None;
                this.take_keys(window, cx);
                cx.notify();
            }
        })
        .detach();
        self.menu = None;
        self.panel = Some(panel);
        cx.notify();
    }

    /// The main menu, where the pointer is.
    pub fn main_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = window.mouse_position();
        self.ask_for(Ask::Panel(Topic::Main, Some(at)), window, cx);
    }

    /// Whether something is asked over the window.
    fn is_covered(&self) -> bool {
        self.menu.is_some() || self.panel.is_some()
    }

    /// The menu of the song that plays.
    fn ask_about_song(
        &mut self,
        at: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.song.is_real() {
            let subject = Subject {
                playing: true,
                ..Subject::song(&self.song.info, None)
            };
            self.ask_for(Ask::Menu(Box::new(subject), at), window, cx);
        }
    }

    // ---- What a song brings with it ---------------------------------------------

    /// Has a song's cover fetched and its sea carved, away from the window's thread.
    fn prepare(&mut self, song: &Song, window: &Window, cx: &mut Context<Self>) {
        let key = song.cover.clone();
        let Some(picture) = song.picture() else {
            return;
        };
        if self.scenes.contains_key(&key) || self.coming.contains_key(&key) {
            return;
        }
        // No larger than the sun gets.
        let size = covers::sun(Self::tall(window));
        let task = cx.spawn_in(window, {
            let key = key.clone();
            async move |this, cx| {
                let bytes =
                    runtime::spawn(async move { covers::picture_at_last(&picture, size).await })
                        .await;
                let scene = match bytes {
                    Ok(bytes) => cx.background_spawn(async move { Scene::of(&bytes) }).await,
                    Err(err) => {
                        log::info!("no cover: {err:#}");
                        None
                    }
                };
                let _ = this.update_in(cx, |this, window, cx| {
                    this.coming.remove(&key);
                    let ours = this.song.cover == key;
                    if this.asleep {
                        if let Some(scene) = scene.filter(|_| ours) {
                            this.wear(key, scene.light(), cx);
                        }
                        return crate::mem::trim_soon();
                    }
                    let light = ours && this.worn == key;
                    let scene = scene.unwrap_or_else(|| match light {
                        true => this.scene.clone(),
                        false => this.plain(),
                    });
                    // Back from out of sight there is no other sun to see off.
                    if light || (ours && this.returning && this.change.is_none()) {
                        this.wear(key.clone(), scene.clone(), cx);
                        this.returning = false;
                    }
                    this.scenes.insert(key.clone(), scene);
                    // It came too late for its own sunrise: it gets another.
                    if this.song.cover == key && this.worn != key && this.change.is_none() {
                        this.left = this.seconds;
                        this.change = Some(Change {
                            song: this.song.clone(),
                            at: 0.0,
                            waited: 0.0,
                        });
                    }
                    this.wake(window, cx);
                });
            }
        });
        self.coming.insert(key, task);
    }

    /// The height of the window, in the pixels of the screen.
    fn tall(window: &Window) -> f32 {
        window.viewport_size().height.as_f32() * window.scale_factor()
    }

    /// Gets the next song's cover at hand, and listens to both songs for their waves.
    fn look_ahead(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(swell) = self.swell.clone().filter(|_| !self.asleep) else {
            return;
        };
        let next = swell.playback.next_upcoming().map(Song::new);
        // Its pictures take tens of MB, so they are made as this sun sets: only the file is got.
        if let Some(picture) = next.as_ref().and_then(|next| next.picture()) {
            let size = covers::sun(Self::tall(window));
            runtime::runtime().spawn(async move {
                if let Err(err) = covers::picture(&picture, size).await {
                    log::info!("no cover for the next song: {err:#}");
                }
            });
        }
        let songs: Vec<_> = [Some(self.song.clone()), next]
            .into_iter()
            .flatten()
            .filter(|song| song.is_real() && !self.beats.contains_key(&song.id))
            .map(|song| song.id)
            .collect();
        self.listening = None;
        if songs.is_empty() {
            return;
        }
        self.listening = Some(cx.spawn_in(window, async move |this, cx| {
            // What was heard before is only read, so it does not wait.
            let mut unheard = Vec::new();
            for song in songs {
                let known = runtime::spawn(async move { Ok(wave::known(song).await) }).await;
                match known {
                    Ok(Some(wave)) => {
                        if wave.beat.is_empty() {
                            unheard.push(song);
                        }
                        let _ = this
                            .update_in(cx, |this, window, cx| this.learn(song, wave, window, cx));
                    }
                    _ => unheard.push(song),
                }
            }
            for song in unheard {
                cx.background_executor().timer(LISTEN_AFTER).await;
                match runtime::spawn(wave::of(swell.api.clone(), song)).await {
                    Ok(wave) => {
                        let _ = this
                            .update_in(cx, |this, window, cx| this.learn(song, wave, window, cx));
                    }
                    Err(err) => log::info!("no wave for {song}: {err:#}"),
                }
            }
        }));
    }

    fn learn(&mut self, song: u64, heard: Heard, window: &mut Window, cx: &mut Context<Self>) {
        let wave = Arc::new(heard.wave);
        if !heard.beat.is_empty() {
            self.beats.insert(song, Arc::new(heard.beat));
        }
        self.waves.insert(song, wave.clone());
        self.songs_view
            .update(cx, |songs, cx| songs.learn(song, wave, cx));
        self.wake(window, cx);
    }

    /// Fetches the lyrics.
    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.verses = None;
        self.reading = None;
        let (Some(swell), song) = (&self.swell, self.song.id) else {
            return;
        };
        if song == 0 {
            return;
        }
        let api = swell.api.clone();
        self.reading = Some(cx.spawn_in(window, async move |this, cx| {
            let words = runtime::spawn(async move { api.lyrics(song).await })
                .await
                .inspect_err(|err| log::debug!("no lyrics: {err:#}"))
                .map(|lyrics| Words::new(&lyrics))
                .unwrap_or_default();
            let _ = this.update_in(cx, |this, window, cx| {
                this.verses = Some(Verses::new(words));
                this.line = Spring::new(this.sung(), this.line.stiffness);
                this.wake(window, cx);
            });
        }));
    }

    /// Opens the album's animated cover, if it has one.
    fn film(&mut self, cx: &mut Context<Self>) {
        let album = self.song.info.album_id;
        // From one song of an album to the next, it just goes on.
        if self.film.is_some() && self.album == album {
            return;
        }
        self.album = album;
        self.film = None;
        self.filming = None;
        self.filmed = 0.0;
        if let Some(frame) = self.frame.take() {
            frame.discard(cx);
        }
        let Some(swell) = &self.swell else { return };
        if album == 0 || cx.reduce_motion() {
            return;
        }
        let mut answers = swell.api.load_cached(
            tidal::Base::V1,
            format!("albums/{album}"),
            ALBUM_FRESH,
            |album| album["videoCover"].as_str().map(str::to_owned),
        );
        self.filming = Some(cx.spawn(async move |this, cx| {
            let Some(Ok(Some(id))) = answers.recv().await else {
                return;
            };
            match runtime::spawn(async move { covers::video(&id).await }).await {
                Ok(path) => {
                    let _ = this.update(cx, |this, _| match Film::open(&path) {
                        Ok(mut film) => {
                            film.play(this.state == PlayState::Playing);
                            this.film = Some(film);
                            crate::glue::poke();
                        }
                        Err(err) => log::info!("animated cover: {err:#}"),
                    });
                }
                Err(err) => log::info!("no animated cover: {err:#}"),
            }
        }));
    }

    /// Lets go of the covers that are neither here nor coming.
    fn forget(&mut self, cx: &mut Context<Self>) {
        let after = self.change.as_ref().map(|c| c.song.cover.clone());
        let near = |key: &SharedString| {
            *key == self.worn || *key == self.song.cover || after.as_ref() == Some(key)
        };
        // Unless it stands for a cover that could not be had.
        let stands = |scene: &Scene| self.plain.as_ref().is_some_and(|plain| plain.is(scene));
        let plain = self.worn.is_empty()
            || after.as_ref().is_some_and(|cover| cover.is_empty())
            || self.scenes.values().any(stands);
        let old: Vec<_> = self.scenes.keys().filter(|k| !near(k)).cloned().collect();
        for scene in old.iter().filter_map(|key| self.scenes.remove(key)) {
            for picture in scene.pictures() {
                cx.drop_image(picture, None);
            }
        }
        if !plain {
            self.forget_plain(cx);
        }
        if !old.is_empty() || !plain {
            crate::mem::trim_soon();
        }
        if self.waves.len() > 500 {
            let here = self.song.id;
            self.waves.retain(|song, _| *song == here);
        }
    }

    // ---- What can be asked of it ----------------------------------------------

    fn ask(&mut self, what: impl FnOnce(&Rc<crate::remote::Remote>)) {
        if let Some(swell) = &self.swell {
            swell.ask(what);
        }
    }

    pub fn next(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.ask(|p| p.next());
    }

    pub fn previous(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.ask(|p| p.previous());
    }

    pub fn toggle(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.ask(|p| p.toggle());
    }

    pub fn shuffle(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.ask(|p| p.set_shuffle(!p.shuffle()));
    }

    pub fn repeat(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.ask(|p| {
            p.set_repeat(match p.repeat() {
                Repeat::Off => Repeat::All,
                Repeat::All => Repeat::One,
                Repeat::One => Repeat::Off,
            })
        });
    }

    pub fn like(&mut self, _: &mut Window, _: &mut Context<Self>) {
        if let Some(swell) = self.swell.as_ref().filter(|_| self.song.is_real()) {
            swell.like(Item::Track(self.song.id));
        }
    }

    fn louder(&mut self, by: f64, cx: &mut Context<Self>) {
        let Some(swell) = self.swell.clone() else {
            return;
        };
        let volume = (swell.playback.volume() + by).clamp(0.0, 1.0);
        swell.ask(|p| {
            p.set_muted(false);
            p.set_volume(volume);
        });
        let percent = (volume * 100.0).round();
        self.say(format!("{} {percent} %", tr("Volume")), None, cx);
    }

    fn mute(&mut self, cx: &mut Context<Self>) {
        let Some(swell) = self.swell.clone() else {
            return;
        };
        let muted = !swell.playback.is_muted();
        swell.ask(|p| p.set_muted(muted));
        if muted {
            self.say(tr("Muted"), None, cx);
        } else {
            self.louder(0.0, cx);
        }
    }

    /// How loud it is, from the slider: what is seen there needs no words.
    pub fn loud(&mut self, volume: f64) {
        if let Some(swell) = &self.swell {
            swell.ask(|p| {
                p.set_muted(false);
                p.set_volume(volume.clamp(0.0, 1.0));
            });
        }
    }

    pub fn silence(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.ask(|p| p.set_muted(!p.is_muted()));
    }

    /// Opens the queue beside whatever is shown, or closes it.
    pub fn queue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.queued = !self.queued && self.swell.is_some();
        self.siding = false;
        self.options(cx);
        self.wake(window, cx);
    }

    pub fn open_side(&mut self, cx: &mut Context<Self>) {
        self.siding = self.swell.is_some();
        self.tell_side(cx);
        cx.notify();
    }

    pub fn close_side(&mut self, cx: &mut Context<Self>) {
        self.siding = false;
        self.tell_side(cx);
        cx.notify();
    }

    /// The pages in the menu: the user's playlists come and go.
    fn tell_lines(&mut self, cx: &mut Context<Self>) {
        let lines = self.swell.as_deref().map(side::lines).unwrap_or_default();
        tell(&self.side, lines, |v| &mut v.places.lines, cx);
        let swell = self.swell.clone();
        self.side.update(cx, |side, _| side.swell = swell);
        self.tell_side(cx);
    }

    /// Which of them is open, and which one plays.
    fn tell_side(&mut self, cx: &mut Context<Self>) {
        let source = self.swell.as_ref().and_then(|s| s.playback.source());
        let listed = self.mode == Mode::List;
        let now = Places {
            lines: Vec::new(),
            here: listed.then(|| self.songs_view.read(cx).here().clone()),
            playing: source.and_then(|s| s.target).and_then(|to| List::of(&to)),
            over: self.siding,
        };
        self.side.update(cx, |side, cx| {
            let lines = std::mem::take(&mut side.places.lines);
            let now = Places { lines, ..now };
            let same = (&now.here, &now.playing, now.over)
                == (&side.places.here, &side.places.playing, side.places.over);
            side.places = now;
            if !same {
                cx.notify();
            }
        });
    }

    pub fn show(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if mode == Mode::List && self.mode != mode {
            self.songs_view.update(cx, |songs, cx| songs.find(cx));
        }
        self.mode = mode;
        self.siding = false;
        self.tell_side(cx);
        self.take_keys(window, cx);
        self.wake(window, cx);
    }

    /// Gives the keyboard to the view that is shown.
    fn take_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::List {
            self.songs_view
                .update(cx, |songs, cx| songs.take_keys(window, cx));
        } else {
            window.focus(&self.focus, cx);
        }
    }

    /// The same as `show`, but asking for the collection while it is there shows all of it.
    pub fn choose(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if (mode, self.mode) == (Mode::List, Mode::List) {
            self.open(Door::collection(), window, cx);
        } else {
            self.show(mode, window, cx);
        }
    }

    /// Opens a page of the list, wherever it was asked for.
    pub fn open(&mut self, door: Door, window: &mut Window, cx: &mut Context<Self>) {
        if door.to == List::Queue {
            self.queued = false;
            return self.queue(window, cx);
        }
        // Over a small window it would hide what is opened.
        let w = window.viewport_size().width.as_f32();
        if self.queued && views::beside_queue(w) == w {
            self.queued = false;
            self.options(cx);
        }
        self.songs_view
            .update(cx, |songs, cx| songs.open(door, window, cx));
        self.show(Mode::List, window, cx);
    }

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::List {
            self.songs_view
                .update(cx, |songs, cx| songs.back(window, cx));
        }
    }

    fn go_to(&mut self, seconds: f32, window: &mut Window, cx: &mut Context<Self>) {
        // While one song sets and the other rises, the bar belongs to neither.
        if self.song.is_real() && self.change.is_none() {
            self.seconds = seconds.clamp(0.0, (self.song.seconds - 0.5).max(0.0));
            self.ask_in = 2.0 * ASK_SECONDS;
            let to = self.seconds as f64;
            self.ask(|p| p.seek(to));
            self.wake(window, cx);
        }
    }

    /// The song goes on from where it was dragged to. Only now: each seek costs a new download.
    fn let_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(to) = self.dragging.take() {
            self.go_to(to.clamp(0.0, 1.0) * self.song.seconds, window, cx);
            cx.notify();
        }
    }

    /// Sings from the start of a line.
    pub fn sing_from(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        let start = self
            .verses
            .as_ref()
            .and_then(|v| v.words.starts.get(line).copied());
        if let Some(start) = start {
            self.browsing = None;
            self.go_to(start, window, cx);
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        if keys.modifiers.modified() {
            match keys.key.as_str() {
                "q" if keys.modifiers.secondary(cx) => House::quit_soon(cx),
                "w" if keys.modifiers.secondary(cx) => cx.defer_in(window, |_, window, cx| {
                    House::close(window, cx);
                }),
                _ if self.is_covered() => {}
                "z" if keys.modifiers.secondary(cx)
                    && matches!(&self.toast, Some(t) if matches!(t.offer, Some(Offer::Undo(_)))) =>
                {
                    self.accept(window, cx)
                }
                "f10" if keys.modifiers.shift => self.ask_in_the_middle(window, cx),
                "f" if keys.modifiers.secondary(cx) => self.open(Door::search(), window, cx),
                "," if keys.modifiers.secondary(cx) => {
                    self.open_panel(Topic::Preferences, None, window, cx)
                }
                "?" | "/" if keys.modifiers.secondary(cx) => {
                    self.open_panel(Topic::Shortcuts, None, window, cx)
                }
                "left" if keys.modifiers.alt => self.back(window, cx),
                _ => {}
            }
            return;
        }
        if self.is_covered() || self.songs_view.read(cx).typing(window, cx) {
            return;
        }
        match keys.key.as_str() {
            "space" if !event.is_held => self.toggle(window, cx),
            "right" => self.go_to(self.seconds + 5.0, window, cx),
            "left" => self.go_to(self.seconds - 5.0, window, cx),
            "up" => self.louder(0.05, cx),
            "down" => self.louder(-0.05, cx),
            "m" => self.mute(cx),
            "n" => self.next(window, cx),
            "p" => self.previous(window, cx),
            "s" => self.shuffle(window, cx),
            "r" => self.repeat(window, cx),
            "l" => self.like(window, cx),
            "1" => self.choose(Mode::List, window, cx),
            "2" => self.show(Mode::Playing, window, cx),
            "3" => self.show(Mode::Lyrics, window, cx),
            "c" => self.open(Door::collection(), window, cx),
            "h" => self.open(Door::home(), window, cx),
            "e" => self.open(Door::explore(), window, cx),
            "f10" => {
                let at = gpui::point(window.viewport_size().width, px(76.0));
                self.open_panel(Topic::Main, Some(at), window, cx);
            }
            "q" => self.queue(window, cx),
            "f9" if self.siding => self.close_side(cx),
            "f9" if self.mode != Mode::List || !views::roomy(self.shown(window, 1.0).w) => {
                self.open_side(cx)
            }
            "/" => {
                self.open(Door::search(), window, cx);
                // Or it would be the first letter of what is searched.
                cx.stop_propagation();
            }
            "a" => {
                if let Some(door) = Door::album_of(&self.song.info) {
                    self.open(door, window, cx);
                }
            }
            "t" => {
                if let Some(door) = self.song.info.main_artist().and_then(Door::artist) {
                    self.open(door, window, cx);
                }
            }
            "menu" => self.ask_in_the_middle(window, cx),
            "escape" if self.siding => self.close_side(cx),
            "escape" if self.queued => self.queue(window, cx),
            "escape" | "backspace" => self.back(window, cx),
            "f" => {
                self.meter.shown = !self.meter.shown;
                self.wake(window, cx);
            }
            _ => {}
        }
    }

    /// The menu of the song that plays, where the pointer is.
    pub fn more(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_about_song(window.mouse_position(), window, cx);
    }

    fn ask_in_the_middle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let size = window.viewport_size();
        let at = gpui::point(size.width / 2.0 - px(146.0), size.height * 0.2);
        self.ask_about_song(at, window, cx);
    }

    /// The wheel moves the lyrics; over the nearest wave it is the volume.
    fn wheel(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let turned = event.delta.pixel_delta(px(50.0)).y.as_f32();
        let base = window.viewport_size().height.as_f32() - BAND;
        if event.position.y.as_f32() > base {
            self.louder((turned / 50.0 * 0.05).clamp(-0.1, 0.1) as f64, cx);
        } else if self.mode == Mode::Lyrics
            && let Some(verses) = &self.verses
        {
            let from = self.browsing.as_ref().map_or(self.line.at, |b| b.line);
            let last = verses.words.lines.len().saturating_sub(1) as f32;
            self.browsing = Some(Browsing {
                line: (from - turned / 60.0).clamp(0.0, last),
                age: 0.0,
            });
            self.wake(window, cx);
        }
    }

    /// One ring for every few points the pointer travels over the water.
    fn touch(&mut self, x: f32, y: f32, window: &mut Window, cx: &mut Context<Self>) {
        let near = self
            .drops
            .last()
            .is_some_and(|d| d.age < 0.12 || (d.x - x).abs() + (d.y - y).abs() < 26.0);
        if self.drops.len() < 8 && !near && !cx.reduce_motion() {
            self.drops.push(Drop { x, y, age: 0.0 });
            self.wake(window, cx);
        }
    }

    // ---- Time ---------------------------------------------------------------------

    /// Asks for pictures until nothing is left to move.
    fn wake(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if self.asleep {
        } else if !self.awake {
            self.awake = true;
            self.napped = true;
            self.last = Instant::now();
            cx.on_next_frame(window, Self::tick);
        } else if self.nap.take().is_some() {
            // Something was touched: it answers now, not when the sea was due.
            self.napped = true;
            cx.on_next_frame(window, Self::tick);
        }
    }

    /// Asks for the next picture: at the next refresh, or when the sea is due if the screen is
    /// faster than that. A refresh asked for and not drawn in is no way to wait: on Wayland GPUI
    /// then lets a whole sixtieth of a second go by, instead of the time to the next refresh.
    fn again(&mut self, touched: bool, window: &mut Window, cx: &mut Context<Self>) {
        if touched || self.swift < SURE {
            cx.on_next_frame(window, Self::tick);
            return;
        }
        self.naps += 1;
        if self.naps >= NAPS {
            (self.naps, self.swift) = (0, SURE - 1);
        }
        let due = Duration::from_secs_f32(AMBIENT_SECONDS);
        let left = due.saturating_sub(self.last.elapsed());
        // Started here, so that the time it takes to draw this picture counts too.
        let timer = cx.background_executor().timer(left);
        self.nap = Some(cx.spawn_in(window, async move |this, cx| {
            timer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.nap.take().is_some() {
                    this.napped = true;
                    cx.on_next_frame(window, Self::tick);
                }
            });
        }));
    }

    /// Runs before a picture is drawn.
    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asleep {
            self.awake = false;
            if window.is_visible() {
                self.rise(window, cx);
            }
            return;
        }
        let passed = self.last.elapsed().as_secs_f32();
        if !mem::take(&mut self.napped) {
            let swift = passed < SWIFT_SECONDS;
            self.swift = if swift { SURE.min(self.swift + 1) } else { 0 };
        }
        self.last = Instant::now();
        self.awake = self.advance(passed, window, cx);
        self.tell_views(window, cx);
        cx.notify();
        if self.awake {
            let touched = self.change.is_some()
                || self.dragging.is_some()
                || !self.drops.is_empty()
                || self.views.iter().any(|v| v.speed != 0.0)
                || (self.mode == Mode::Lyrics && self.line.speed != 0.0);
            self.again(touched, window, cx);
        }
    }

    /// Where the song in the sky is, in seconds.
    fn place(&self) -> f32 {
        if self.change.as_ref().is_some_and(|c| c.at < 0.5) {
            self.left
        } else {
            self.seconds.min(self.song.seconds)
        }
    }

    fn playhead(&self) -> f32 {
        let song = self.song.seconds.max(1.0);
        self.dragging.unwrap_or(self.place() / song).clamp(0.0, 1.0)
    }

    /// Which line is being sung.
    fn sung(&self) -> f32 {
        match &self.verses {
            Some(v) if !v.words.starts.is_empty() => v.words.sung(self.place()),
            _ => 0.0,
        }
    }

    /// Moves everything forward; false when nothing is left to move.
    fn advance(&mut self, passed: f32, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // The song goes on behind a hidden window, but nothing leaps when it comes back.
        let dt = passed.min(0.1);
        let still = cx.reduce_motion();
        let playing = self.state == PlayState::Playing;
        let mut moving = playing;
        if playing {
            self.seconds += passed;
            self.ask_in -= passed;
            if self.ask_in <= 0.0 {
                self.ask_in = ASK_SECONDS;
                let told = self.swell.as_ref().and_then(|s| s.playback.position());
                if let Some(told) = told.map(|p| p as f32) {
                    let off = told - self.seconds;
                    // Small differences are walked off, so the light never twitches.
                    self.seconds += if off.abs() > 0.25 { off } else { off * 0.3 };
                }
            }
        }
        if let Some(mut change) = self.change.take() {
            let next = if still {
                1.0
            } else {
                change.at + dt / CHANGE_SECONDS
            };
            let crossing = change.at < 0.5 && next >= 0.5;
            let cover = &change.song.cover;
            if crossing
                && !cover.is_empty()
                && !self.scenes.contains_key(cover)
                && change.waited < PATIENCE
            {
                // The new sea is still being carved: hold the dusk a little longer.
                change.at = 0.499;
                change.waited += passed;
                self.change = Some(change);
            } else {
                change.at = next;
                self.change = (next < 1.0).then(|| change.clone());
                if crossing {
                    self.arrive(change.song, window, cx);
                }
            }
            moving = true;
        }
        let target = self.queued as u8 as f32;
        if still {
            self.aside = Spring::new(target, self.aside.stiffness);
        } else {
            moving |= self.aside.step(target, dt);
        }
        for (i, spring) in self.views.iter_mut().enumerate() {
            let target = (MODES[i].0 == self.mode) as u8 as f32;
            if still {
                *spring = Spring::new(target, spring.stiffness);
            }
            moving |= spring.step(target, dt);
        }

        if let Some(wave) = self.waves.get(&self.song.id)
            && self.raised.at < 1.0
        {
            moving |= self.raised.step(1.0, dt);
            let up = self.raised.at;
            self.curve = if up < 1.0 {
                let rise = |v: &f32| UNKNOWN_WAVE + (v - UNKNOWN_WAVE) * up;
                Arc::new(wave.iter().map(rise).collect())
            } else {
                wave.clone()
            };
        }
        let voice = self.curve[(self.playhead() * (self.curve.len() - 1) as f32) as usize];
        let swell = if !playing || still {
            0.0
        } else {
            0.45 + voice * 0.75
        };
        moving |= self.swelling.step(swell, dt);
        if !still {
            self.clock += dt * self.swelling.at.min(1.0);
        }

        let mut line = self.sung();
        if let Some(browsing) = &mut self.browsing {
            line = browsing.line;
            // Lyrics that nobody timed stay where they are put.
            let timed = self
                .verses
                .as_ref()
                .is_some_and(|v| !v.words.starts.is_empty());
            if timed && playing {
                browsing.age += passed;
                if browsing.age > BROWSING_SECONDS {
                    self.browsing = None;
                }
            }
        }
        moving |= self.line.step(line, dt);

        if let Some(film) = &mut self.film {
            film.play(playing);
            if let Some(frame) = film.take()
                && let Some(old) = self.frame.replace(frame)
            {
                old.discard(cx);
            }
        }
        if self.frame.is_some() && self.filmed < 1.0 {
            self.filmed = (self.filmed + dt * 1.6).min(1.0);
            moving = true;
        }

        for drop in &mut self.drops {
            drop.age += dt;
        }
        self.drops.retain(|d| d.age < Drop::LIFE);
        moving || !self.drops.is_empty()
    }

    /// How far the sun is below its place while the song changes: 1 is fully set.
    fn set(&self) -> f32 {
        let Some(change) = &self.change else {
            return 0.0;
        };
        let t = 1.0 - (change.at * 2.0 - 1.0).abs();
        t * t * (3.0 - 2.0 * t)
    }

    /// How much of the new song's colours has arrived. They come as dusk falls.
    fn dusk(&self) -> Option<(&Scene, f32)> {
        let change = self.change.as_ref().filter(|c| c.at < 0.5)?;
        let scene = if change.song.cover.is_empty() {
            self.plain.as_ref()?
        } else {
            self.scenes.get(&change.song.cover)?
        };
        let t = ((change.at - 0.25) / 0.25).clamp(0.0, 1.0);
        Some((scene, t * t * (3.0 - 2.0 * t)))
    }

    fn inks(&self) -> Palette {
        let here = self.scene.inks;
        self.dusk()
            .map_or(here, |(scene, t)| here.mix(&scene.inks, t))
    }

    // ---- Picture --------------------------------------------------------------------

    fn sea(&self, window: &Window) -> Sea {
        let view = window.viewport_size();
        // A browser can report an empty window while it is being laid out.
        let (w, h) = (
            view.width.as_f32().max(320.0),
            view.height.as_f32().max(320.0),
        );
        let [list, now, lyrics] = self.views.map(|s| s.at);
        let base = h - BAND;
        let cover = views::cover_side(h);
        // What the queue leaves of the width.
        let room = w - (w - views::beside_queue(w)) * self.aside.at.clamp(0.0, 1.0);
        // On whole pixels, or the water's rows would blur into each other.
        let level = (list * (base - 92.0) + now * h * 0.57 + lyrics * h * 0.46).round();
        let (big, small) = ((h * 0.36).min(room * 0.24), (h * 0.2).min(room * 0.14));
        // The sun goes down as the song goes by.
        let sinking = -0.62 + 0.9 * self.playhead();
        let hung = if views::roomy(w) && cover > 0.0 {
            SIDE + cover / 2.0
        } else {
            -views::MENU
        };
        let radius = (list * cover / 2.0 + now * big + lyrics * small).max(8.0);
        let x = list * hung + now * room * 0.7 + lyrics * room * 0.83;
        let y = list * (base - 104.0 - cover / 2.0)
            + now * (h * 0.57 + big * sinking)
            + lyrics * (h * 0.46 + small * sinking);
        let away = (level - (y - radius) + 12.0).max(0.0);
        Sea {
            w,
            h,
            level,
            base,
            clock: self.clock,
            swell: self.swelling.at.clamp(0.0, 1.3),
            calm: lyrics.clamp(0.0, 1.0),
            playhead: self.playhead(),
            beat: self.beats.get(&self.song.id).cloned().unwrap_or_default(),
            seconds: self.seconds,
            sun: (x, y + self.set() * away),
            radius,
            round: (now + lyrics).clamp(0.0, 1.0),
            glow: (now + lyrics * 0.8).clamp(0.0, 1.0),
            inks: self.inks(),
        }
    }

    /// The words about the song leave before the sun does and come back after it.
    fn risen(&self) -> f32 {
        (1.0 - self.set() * 1.6).max(0.0)
    }

    fn shown(&self, window: &Window, presence: f32) -> Shown {
        let view = window.viewport_size();
        let w = view.width.as_f32().max(320.0);
        Shown {
            w,
            room: if self.queued {
                views::beside_queue(w)
            } else {
                w
            },
            h: view.height.as_f32().max(320.0),
            song: self.song.clone(),
            presence,
            inks: self.inks(),
        }
    }

    /// Passes on what each view shows; the ones it does not change keep their drawing.
    fn tell_views(&mut self, window: &Window, cx: &mut Context<Self>) {
        let risen = self.risen();
        let [list, now, _] = self.views.map(|s| presence(s.at));
        let shown = |presence| self.shown(window, presence);
        if list > 0.0 {
            let played = (self.playhead() * 40.0) as u32;
            let there = shown(list);
            tell(&self.songs_view, there, |v| &mut v.shown, cx);
            tell(&self.songs_view, played, |v| &mut v.played, cx);
        }
        // What stands over the picture is printed the other way round.
        let over = |presence| {
            let mut over = self.shown(window, presence);
            over.inks = over.inks.turned();
            over
        };
        if self.siding {
            tell(&self.side, over(1.0), |v| &mut v.shown, cx);
        } else if list > 0.0 {
            tell(&self.side, shown(list), |v| &mut v.shown, cx);
        }
        if self.aside.at > 0.0 || self.queued {
            let there = over(self.aside.at.clamp(0.0, 1.0));
            tell(&self.queue_view, there, |v| &mut v.shown, cx);
        }
        if now > 0.0 {
            tell(&self.heading, shown(now * risen), |v| &mut v.shown, cx);
        }
        // What one reads and presses stays while the songs change: only the sun sets.
        let named = shown(1.0 - now);
        tell(&self.controls, named, |v| &mut v.shown, cx);
        tell(&self.tabs, shown(1.0), |v| &mut v.shown, cx);
        if let Some(menu) = &self.menu {
            tell(menu, shown(1.0), |v| &mut v.shown, cx);
        }
        if let Some(panel) = &self.panel {
            tell(panel, shown(1.0), |v| &mut v.shown, cx);
        }
        tell(&self.tabs, self.mode, |v| &mut v.mode, cx);
    }

    /// The pictures to draw: `across` is how many of the screen's points the sun takes.
    fn art(scene: &Scene, across: f32) -> Art {
        let small = across < scene.side * 0.6;
        Art {
            cover: if small { &scene.half } else { &scene.full }.clone(),
            mirrored: scene.mirrored.clone(),
            water: scene.water.clone(),
        }
    }

    fn count(&mut self) -> f32 {
        let since = *self.meter.since.get_or_insert_with(Instant::now);
        self.meter.drawn += 1;
        let passed = since.elapsed().as_secs_f32();
        if passed >= 1.0 {
            self.meter.rate = self.meter.drawn as f32 / passed;
            self.meter.drawn = 0;
            self.meter.since = Some(Instant::now());
            if self.meter.shown {
                eprintln!("{:.1} pictures a second", self.meter.rate);
            }
        }
        self.meter.rate
    }
}

/// Views fade in the second half of their way in, so two never overlap.
fn presence(spring: f32) -> f32 {
    (spring * 2.0 - 1.0).clamp(0.0, 1.0)
}

fn layer(paint: impl FnOnce(&mut Window) + 'static) -> gpui::Div {
    div()
        .absolute()
        .size_full()
        .child(canvas(|_, _, _| {}, move |_, _, window, _| paint(window)).size_full())
}

impl Render for Marea {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sea = self.sea(window);
        let Sea {
            w,
            h,
            level,
            base,
            playhead,
            inks,
            ..
        } = sea;
        let risen = self.risen();
        let room = self.shown(window, 1.0).room;
        let [list, now, words] = self.views.map(|s| presence(s.at));
        let real = self.song.is_real();
        let ghost = self.hover.filter(|_| self.change.is_none() && real);
        let curve = self.curve.clone();
        let across = sea.radius * 2.0 * window.scale_factor();

        let mut root = div()
            .id("marea")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, window, cx| {
                let (x, y) = (e.position.x.as_f32(), e.position.y.as_f32());
                if this.dragging.is_some() {
                    this.dragging = Some(x / w);
                    if e.pressed_button != Some(MouseButton::Left) {
                        this.let_go(window, cx); // It was released outside the window.
                    }
                } else if y > level + 6.0 && y < base - 80.0 {
                    this.touch(x, y, window, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.let_go(window, cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, window, cx| this.back(window, cx)),
            )
            .on_scroll(cx.listener(Self::wheel))
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(inks.sky.color())
            .font_family(views::TEXT)
            .font_weight(FontWeight::MEDIUM)
            .text_color(inks.text.color());

        // ---- The picture -----------------------------------------------------
        {
            let still = Self::art(&self.scene, across);
            let paint = |art: &Art, part: fn(&Sea, &Art, &mut Window)| {
                let (sea, art) = (sea.clone(), art.clone());
                layer(move |window| part(&sea, &art, window))
            };
            let film = self.frame.as_ref().map(|frame| Art {
                cover: frame.image.clone(),
                mirrored: frame.mirrored.clone(),
                water: still.water.clone(),
            });
            let sky = sea.sun.1 - sea.radius < level;
            let glow = |part| paint(&still, part).opacity(sea.glow);
            let covered = film.is_some() && self.filmed >= 1.0;
            root = root
                .when(sky && sea.glow > 0.0, |r| r.child(glow(Sea::paint_glow)))
                .when(sky && !covered, |r| r.child(paint(&still, Sea::paint_sun)))
                .when_some(film.as_ref().filter(|_| sky), |r, film| {
                    r.child(paint(film, Sea::paint_sun).opacity(self.filmed))
                })
                .child(paint(&still, Sea::paint_surface))
                .when(sea.glow > 0.0, |r| r.child(glow(Sea::paint_mirrored_glow)))
                .when(!covered, |r| {
                    r.child(paint(&still, Sea::paint_mirrored_sun).opacity(1.0 - self.filmed))
                })
                .when_some(film.as_ref(), |r, film| {
                    r.child(paint(film, Sea::paint_mirrored_sun).opacity(self.filmed))
                });
        }
        if let Some((scene, t)) = self.dusk().filter(|(_, t)| *t > 0.0) {
            let art = Self::art(scene, across);
            // The new sea comes in over the old one, whose sun is already gone.
            let sea = Sea {
                sun: (sea.sun.0, -h * 4.0),
                ..sea.clone()
            };
            root = root.child(
                layer(move |window| {
                    sea.paint_surface(&art, window);
                    sea.paint_mirrored_sun(&art, window);
                })
                .opacity(t),
            );
        }
        {
            let (sea, drops, curve) = (sea.clone(), self.drops.clone(), curve.clone());
            root = root.child(layer(move |window| {
                sea.paint_sparks(window);
                sea.paint_drops(&drops, window);
                sea.paint_song(&curve, ghost, window);
            }));
        }

        // ---- Words -------------------------------------------------------------
        if list > 0.0 {
            root = root.child(keep(&self.songs_view));
        }
        if list > 0.0 && views::roomy(w) && !self.siding {
            root = root.child(keep(&self.side));
        }
        if now * risen > 0.0 {
            root = root.child(keep(&self.heading));
        }
        if words * risen > 0.0 {
            let (line, there) = (self.line.at, words * risen);
            match &mut self.verses {
                Some(verses) if !verses.words.lines.is_empty() => {
                    root = root.children(verses.show(&sea, room, line, there, window, cx));
                }
                other => {
                    let none: SharedString = if !real {
                        self.song.title.clone()
                    } else if other.is_none() {
                        tr("Loading…").into()
                    } else {
                        tr("No Lyrics for This Track").into()
                    };
                    root = root.child(
                        at(SIDE, level - 74.0)
                            .titled(&none)
                            .text_size(px(30.0))
                            .line_height(px(40.0))
                            .opacity(there)
                            .child(none),
                    );
                }
            }
        }

        // ---- The song's wave is the seek bar --------------------------------------
        let crest = |to: f32| base - sea.song_height(&curve, to);
        let (now_x, now_y) = (playhead * w, crest(playhead));
        let foam = inks.foam.color();
        root = root.when(real, |r| {
            r.child(
                layer(move |window| {
                    let x = (now_x - 1.0).clamp(0.0, w - 2.0);
                    window.paint_quad(fill(
                        rect(x, now_y - 14.0, 2.0, base + 4.0 - now_y + 14.0),
                        foam,
                    ));
                })
                .opacity(risen),
            )
        });
        let label = |to: f32, seconds: f32, strong: bool| {
            at((to * w - 26.0).clamp(8.0, w - 60.0), crest(to) - 42.0)
                .w(px(52.0))
                .h(px(26.0))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(14.0))
                .font_weight(FontWeight::BOLD)
                .bg(if strong { inks.front } else { inks.accent }.color())
                .text_color(if strong { inks.foam } else { inks.front }.color())
                .child(clock(seconds))
        };
        let length = self.song.seconds;
        if real {
            root = root.child(label(playhead, playhead * length, true).opacity(risen));
        }
        if let Some(to) = ghost.filter(|to| (to - playhead).abs() * w > 56.0) {
            root = root.child(label(to, to * length, false));
        }
        root = root.child(
            at(0.0, base - 78.0)
                .id("song-wave")
                .role(Role::Slider)
                .aria_label(tr("Seek"))
                .w_full()
                .h(px(92.0))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                        if this.song.is_real() && this.change.is_none() {
                            this.dragging = Some(e.position.x.as_f32() / w);
                            this.wake(window, cx);
                        }
                    }),
                )
                .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, window, cx| {
                    let to = e.position.x.as_f32() / w;
                    this.hover = Some(to);
                    if this.dragging.is_some() && e.pressed_button == Some(MouseButton::Left) {
                        this.dragging = Some(to);
                        this.wake(window, cx);
                    }
                    cx.notify();
                }))
                .on_hover(cx.listener(|this, over: &bool, _, cx| {
                    if !over {
                        this.hover = None;
                        cx.notify();
                    }
                })),
        );

        root = root
            .child(keep(&self.controls))
            .children(self.header_grip(window, cx))
            .child(keep(&self.tabs));
        if self.aside.at > 0.0 {
            root = root.child(self.queue_view.clone());
        }
        if self.siding {
            root = root.child(keep(&self.side));
        }
        root = root
            .children(self.menu.clone())
            .children(self.panel.clone());
        if let Some(toast) = &self.toast {
            let offer = toast.offer.as_ref().map(Offer::name);
            let (ink, ground) = (inks.foam.color(), inks.front.color());
            root = root.child(
                at(0.0, base - 62.0).w_full().flex().justify_center().child(
                    div()
                        // A press on it is not one on the wave behind.
                        .occlude()
                        .max_w(px(w - 2.0 * SIDE))
                        .px_5()
                        .py_2()
                        .rounded_full()
                        .bg(inks.foam.color())
                        .text_color(inks.front.color())
                        .text_size(px(15.0))
                        .font_weight(FontWeight::BOLD)
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(div().min_w_0().child(toast.words.clone()))
                        .children(offer.map(|offer| {
                            div()
                                .id("offer")
                                .role(Role::Button)
                                .aria_label(offer)
                                .flex_none()
                                .px_3()
                                .mr(px(-8.0))
                                .rounded_full()
                                .bg(ground)
                                .text_color(ink)
                                .cursor_pointer()
                                .hover(|b| b.opacity(0.85))
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.accept(window, cx)),
                                )
                                .child(offer)
                        })),
                ),
            );
        }
        root = root.children(self.frame(inks.text.color(), window, cx));
        let rate = self.count();
        if self.meter.shown {
            root = root.child(
                at(SIDE + 92.0, 40.0)
                    .text_size(px(14.0))
                    .line_height(px(22.0))
                    .child(format!("{rate:.0} fps")),
            );
        }
        root
    }
}

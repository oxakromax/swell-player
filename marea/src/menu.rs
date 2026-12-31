//! What can be done with a song or a list: a card over the window that asks one thing at a time.

use gpui::{
    AnyElement, Context, Div, Entity, EventEmitter, FocusHandle, FontWeight, KeyDownEvent,
    MouseButton, Pixels, Point, Role, ScrollHandle, SharedString, Stateful, Window, canvas, div,
    prelude::*, px, uniform_list,
};
use std::{ops::Range, rc::Rc};

use crate::{
    app::Marea,
    draw,
    field::{Field, Typed},
    frame::TOP,
    i18n::tr,
    library::Item,
    lists::{self, Door, List},
    model::TrackInfo,
    panel::Topic,
    player::Swell,
    playlists::About,
    runtime,
    songs::Songs,
    tidal::models::Playlist,
    views::{Shown, Titled, at},
};

const WIDE: f32 = 292.0;
const LINE: f32 = 36.0;
const GAP: f32 = 13.0;
const HEAD: f32 = 44.0;
/// With more playlists than these, there is somewhere to type which one.
const MANY: usize = 7;

/// The songs a menu is about.
#[derive(Clone, Debug)]
pub enum Load {
    Here(Vec<TrackInfo>),
    /// They have to be asked for.
    Of(List),
}

/// Where a song is in a list whose order is the user's.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub row: usize,
    pub first: usize,
    pub last: usize,
}

#[derive(Clone, Debug)]
pub struct Subject {
    pub title: SharedString,
    pub songs: Load,
    /// The page it leads to, if it is not a song.
    pub door: Option<Door>,
    pub place: Option<Place>,
    /// The user's own playlist, if it is one.
    pub own: Option<Playlist>,
    /// It is the song that plays.
    pub playing: bool,
}

impl Subject {
    pub fn song(song: &TrackInfo, place: Option<Place>) -> Self {
        Self {
            title: song.title.clone().into(),
            songs: Load::Here(vec![song.clone()]),
            door: None,
            place,
            own: None,
            playing: false,
        }
    }

    /// What a row or a line leads to.
    pub fn door(door: &Door, swell: &Swell) -> Self {
        let mut own = swell.library.own_playlists().into_iter();
        Self {
            title: door.title.clone(),
            songs: Load::Of(door.to.clone()),
            door: Some(door.clone()),
            place: None,
            own: own.find(|p| door.to == List::Playlist(p.uuid.clone())),
            playing: false,
        }
    }

    fn one(&self) -> Option<&TrackInfo> {
        match (&self.songs, &self.door) {
            (Load::Here(songs), None) => songs.first(),
            _ => None,
        }
    }
}

/// What the rest of the window asks to have opened.
pub enum Ask {
    Menu(Box<Subject>, Point<Pixels>),
    NewPlaylist,
    /// Whatever else there is, in the middle or where it was asked for.
    Panel(Topic, Option<Point<Pixels>>),
}

#[derive(Clone, Debug)]
enum Act {
    Queue {
        next: bool,
    },
    ToPlaylist,
    Open(Door),
    Like(Item),
    Copy(String),
    /// More to read about it, or to set.
    Panel(Topic),
    Block(u64, SharedString),
    Move(usize),
    Remove,
    Edit,
    Publish(bool),
    Delete,
}

struct Entry {
    words: SharedString,
    act: Act,
    /// It is the first of a group.
    apart: bool,
}

enum Sheet {
    Menu(Vec<Entry>),
    Pick,
    /// A new playlist, or what is written about one.
    Form(Option<Playlist>),
    Delete(Playlist),
}

/// The menu is done.
pub struct Closed;

pub struct Menu {
    pub shown: Shown,
    swell: Rc<Swell>,
    songs: Entity<Songs>,
    marea: gpui::WeakEntity<Marea>,
    subject: Option<Subject>,
    at: Point<Pixels>,
    sheet: Sheet,
    focus: FocusHandle,
    /// Which of the things that can be chosen the keyboard is on.
    on: Option<usize>,
    title: Entity<Field>,
    about: Entity<Field>,
    sought: Entity<Field>,
    public: bool,
    /// It waits for TIDAL.
    busy: bool,
    scroll: ScrollHandle,
    list: gpui::UniformListScrollHandle,
}

impl EventEmitter<Closed> for Menu {}

impl Menu {
    pub fn new(
        ask: Ask,
        shown: Shown,
        swell: Rc<Swell>,
        songs: Entity<Songs>,
        window: &mut Window,
        cx: &mut Context<Self>,
        marea: gpui::WeakEntity<Marea>,
    ) -> Self {
        let mut field = |hint| {
            let field = cx.new(|cx| Field::new(hint, cx));
            cx.subscribe_in(
                &field,
                window,
                |this: &mut Self, _, typed, window, cx| match typed {
                    Typed::Changed => {
                        if matches!(this.sheet, Sheet::Pick) {
                            this.on = (!this.sought.read(cx).text().is_empty()).then_some(1);
                        }
                        cx.notify();
                    }
                    Typed::Done => this.enter(window, cx),
                    Typed::Leave => this.close(cx),
                },
            )
            .detach();
            field
        };
        let (title, about) = (field(tr("Title")), field(tr("Description")));
        let sought = field(tr("Search Playlists"));
        let focus = cx.focus_handle();
        let mut this = Self {
            shown,
            swell,
            songs,
            marea,
            subject: None,
            at: Point::default(),
            sheet: Sheet::Pick,
            focus,
            on: None,
            title,
            about,
            sought,
            public: false,
            busy: false,
            scroll: ScrollHandle::new(),
            list: Default::default(),
        };
        match ask {
            Ask::Menu(subject, at) => {
                this.at = at;
                this.sheet = Sheet::Menu(entries(&subject, &this.swell));
                this.subject = Some(*subject);
                window.focus(&this.focus, cx);
            }
            Ask::NewPlaylist | Ask::Panel(..) => this.form(None, window, cx),
        }
        this
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        cx.emit(Closed);
    }

    fn form(&mut self, playlist: Option<Playlist>, window: &mut Window, cx: &mut Context<Self>) {
        let about = playlist.as_ref().map(About::from).unwrap_or_default();
        self.title.update(cx, |field, cx| {
            field.set(&about.title, cx);
            field.select_all(cx);
        });
        self.about
            .update(cx, |field, cx| field.set(&about.description, cx));
        self.public = about.public;
        self.sheet = Sheet::Form(playlist);
        self.step_on(0, window, cx);
    }

    fn act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some(subject) = self.subject.clone() else {
            return;
        };
        let swell = self.swell.clone();
        match act {
            Act::ToPlaylist => {
                self.sheet = Sheet::Pick;
                self.on = None;
                if self.searches() {
                    window.focus(&self.sought.read(cx).focus.clone(), cx);
                }
                return cx.notify();
            }
            Act::Edit => return self.form(subject.own, window, cx),
            Act::Delete => {
                if let Some(playlist) = subject.own {
                    self.sheet = Sheet::Delete(playlist);
                    self.on = Some(0);
                }
                return cx.notify();
            }
            Act::Queue { next } => {
                cx.spawn(async move |_, _| {
                    if let Some(songs) = gather(&swell, subject.songs).await {
                        swell.queue_up(songs, next);
                    }
                })
                .detach();
            }
            Act::Open(door) => {
                let _ = self
                    .marea
                    .update(cx, |marea, cx| marea.open(door, window, cx));
            }
            Act::Panel(topic) => {
                let at = (topic == Topic::Sleep).then_some(self.at);
                let _ = self.marea.update(cx, |marea, cx| {
                    marea.ask_for(Ask::Panel(topic, at), window, cx)
                });
                return;
            }
            Act::Block(artist, name) => {
                cx.spawn(async move |_, _| swell.block(artist, name.to_string(), true).await)
                    .detach();
            }
            Act::Like(item) => swell.like(item),
            Act::Copy(link) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(link));
                swell.say(tr("Link copied"));
            }
            Act::Publish(public) => {
                if let Some(playlist) = subject.own {
                    cx.spawn(async move |_, _| swell.set_public(playlist.uuid, public).await)
                        .detach();
                }
            }
            Act::Move(_) | Act::Remove => {
                if let (Some(place), Some(song)) = (subject.place, subject.one()) {
                    let id = song.id;
                    self.songs.update(cx, |songs, cx| match act {
                        Act::Move(to) => songs.move_row(place.row, id, to, cx),
                        _ => songs.remove(place.row, id, cx),
                    });
                }
            }
        }
        self.close(cx);
    }

    // ---- Which playlist --------------------------------------------------------------

    fn searches(&self) -> bool {
        self.swell.library.own_playlists().len() > MANY
    }

    /// The playlists to choose from: those whose name has what is typed.
    fn picks(&self, cx: &gpui::App) -> Vec<Playlist> {
        let sought = self.sought.read(cx).text().trim().to_lowercase();
        let mut all = self.swell.library.own_playlists();
        all.retain(|p| p.title.to_lowercase().contains(&sought));
        all
    }

    /// The first of the list makes a new one.
    fn pick(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = i.checked_sub(1) else {
            return self.form(None, window, cx);
        };
        let (Some(to), Some(subject)) = (self.picks(cx).into_iter().nth(i), &self.subject) else {
            return;
        };
        let (swell, songs) = (self.swell.clone(), subject.songs.clone());
        cx.spawn(async move |_, _| {
            if let Some(songs) = gather(&swell, songs).await {
                let songs = songs.iter().map(|s| s.id).collect();
                swell.add_to_playlist(to.uuid, to.title, songs).await;
            }
        })
        .detach();
        self.close(cx);
    }

    // ---- What is written about one -----------------------------------------------------

    fn written(&self, cx: &gpui::App) -> About {
        let text = |field: &Entity<Field>| field.read(cx).text().trim().to_owned();
        About {
            title: text(&self.title),
            description: text(&self.about),
            public: self.public,
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let after = self.written(cx);
        if self.busy || after.title.is_empty() {
            return;
        }
        let Sheet::Form(playlist) = &self.sheet else {
            return;
        };
        self.busy = true;
        cx.notify();
        let (swell, playlist) = (self.swell.clone(), playlist.clone());
        let songs = self.subject.as_ref().map(|s| s.songs.clone());
        cx.spawn(async move |this, cx| {
            let done = match playlist {
                Some(before) => {
                    let about = About::from(&before);
                    swell.edit_playlist(before.uuid, about, after).await
                }
                None => {
                    let songs = match songs {
                        Some(songs) => gather(&swell, songs).await,
                        None => Some(Vec::new()),
                    };
                    match songs {
                        Some(songs) => {
                            let songs = songs.iter().map(|s| s.id).collect();
                            swell.create_playlist(after, songs).await
                        }
                        None => false,
                    }
                }
            };
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match done {
                    true => this.close(cx),
                    false => cx.notify(),
                }
            });
        })
        .detach();
    }

    fn delete(&mut self, cx: &mut Context<Self>) {
        if let Sheet::Delete(playlist) = &self.sheet {
            let (swell, id) = (self.swell.clone(), playlist.uuid.clone());
            let title = playlist.title.clone();
            cx.spawn(async move |_, _| swell.delete_playlist(id, title).await)
                .detach();
        }
        self.close(cx);
    }

    // ---- The keyboard --------------------------------------------------------------------

    /// How many things there are to choose.
    fn choices(&self, cx: &gpui::App) -> usize {
        match &self.sheet {
            Sheet::Menu(entries) => entries.len(),
            Sheet::Pick => self.picks(cx).len() + 1,
            // Two fields, the switch and two buttons.
            Sheet::Form(_) => 5,
            Sheet::Delete(_) => 2,
        }
    }

    fn step(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.choices(cx);
        let to = match (self.on, back) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        self.step_on(to, window, cx);
    }

    fn step_on(&mut self, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.on = Some(to);
        match (&self.sheet, to) {
            (Sheet::Form(_), 0) => window.focus(&self.title.read(cx).focus.clone(), cx),
            (Sheet::Form(_), 1) => window.focus(&self.about.read(cx).focus.clone(), cx),
            (Sheet::Pick, _) => self.list.scroll_to_item(to, gpui::ScrollStrategy::Nearest),
            (Sheet::Menu(_), _) => self.scroll.scroll_to_item(to),
            _ => {}
        }
        if matches!(self.sheet, Sheet::Form(_)) && to > 1 {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// Enter: what is marked, or else what the card is there for.
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match (&self.sheet, self.on) {
            (Sheet::Menu(entries), Some(i)) => {
                if let Some(act) = entries.get(i).map(|e| e.act.clone()) {
                    self.act(act, window, cx);
                }
            }
            (Sheet::Pick, Some(i)) => self.pick(i, window, cx),
            (Sheet::Form(_), Some(2)) => self.flip(cx),
            (Sheet::Form(_), Some(3)) | (Sheet::Delete(_), Some(0)) => self.close(cx),
            (Sheet::Form(_), _) => self.save(cx),
            (Sheet::Delete(_), Some(1)) => self.delete(cx),
            _ => {}
        }
    }

    fn flip(&mut self, cx: &mut Context<Self>) {
        self.public = !self.public;
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        let typing = !self.focus.is_focused(window);
        match keys.key.as_str() {
            "escape" => self.close(cx),
            "up" => self.step(true, window, cx),
            "down" => self.step(false, window, cx),
            "tab" => self.step(keys.modifiers.shift, window, cx),
            "enter" if !typing => self.enter(window, cx),
            "space" if !typing => self.enter(window, cx),
            // Letters go on to the field.
            _ => return,
        }
        cx.stop_propagation();
    }

    // ---- How it looks -------------------------------------------------------------------

    fn line(&self, i: usize, words: SharedString, id: &'static str) -> Stateful<Div> {
        let ink = self.shown.inks.foam.color();
        div()
            .id((id, i))
            .role(Role::MenuItem)
            .aria_label(words.clone())
            .w_full()
            .h(px(LINE))
            .px_4()
            .flex()
            .items_center()
            .cursor_pointer()
            .text_size(px(15.0))
            .font_weight(FontWeight::BOLD)
            .when(self.on == Some(i), |line| line.bg(ink.opacity(0.18)))
            .hover(|line| line.bg(ink.opacity(0.12)))
            .child(div().min_w_0().truncate().child(words))
    }

    fn head(&self, words: SharedString) -> Div {
        div()
            .h(px(HEAD))
            .flex_none()
            .px_4()
            .pt(px(12.0))
            .truncate()
            .titled(&words)
            .text_size(px(16.0))
            .line_height(px(24.0))
            .child(words)
    }

    fn button(&self, i: usize, words: &'static str, strong: bool, able: bool) -> Stateful<Div> {
        let (ink, ground) = (self.shown.inks.foam.color(), self.shown.inks.front.color());
        div()
            .id(words)
            .role(Role::Button)
            .aria_label(words)
            .px_5()
            .h(px(38.0))
            .flex()
            .items_center()
            .rounded_full()
            .border_2()
            .border_color(ink.opacity(if self.on == Some(i) { 1.0 } else { 0.0 }))
            .text_size(px(15.0))
            .font_weight(FontWeight::BOLD)
            .when(strong, |b| b.bg(ink).text_color(ground))
            .when(strong && self.on == Some(i), |b| {
                b.border_color(self.shown.inks.accent.color())
            })
            .when(able, |b| {
                b.cursor_pointer().hover(|b| match strong {
                    true => b.opacity(0.85),
                    false => b.bg(ink.opacity(0.12)),
                })
            })
            .when(!able, |b| b.opacity(0.5))
            .child(words)
    }

    fn menu(&self, entries: &[Entry], cx: &mut Context<Self>) -> AnyElement {
        let Shown { w, h, inks, .. } = &self.shown;
        let ink = inks.foam.color();
        let apart = entries.iter().filter(|e| e.apart).count() as f32;
        let tall = HEAD + entries.len() as f32 * LINE + apart * GAP + 10.0;
        let tall = tall.min(h - TOP - 12.0);
        let (x, y) = (self.at.x.as_f32(), self.at.y.as_f32());
        let lines = entries.iter().enumerate().map(|(i, entry)| {
            let act = entry.act.clone();
            div()
                .when(entry.apart, |line| {
                    line.child(
                        div()
                            .h(px(GAP))
                            .pt(px(6.0))
                            .px_4()
                            .child(div().h(px(1.0)).bg(ink.opacity(0.25))),
                    )
                })
                .child(self.line(i, entry.words.clone(), "act").on_click(
                    cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)),
                ))
        });
        let lines: Vec<_> = lines.collect();
        let title = self.subject.as_ref().map(|s| s.title.clone());
        self.card(WIDE.min(w - 24.0), Role::Menu)
            .absolute()
            .left(px(x.min(w - WIDE - 12.0).max(12.0)))
            .top(px(y.min(h - tall - 12.0).max(TOP)))
            .h(px(tall))
            .child(self.head(title.unwrap_or_default()))
            .child(
                div()
                    .id("acts")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(lines),
            )
            .into_any_element()
    }

    /// What everything here is written on: the ink of the nearest wave.
    fn card(&self, w: f32, role: Role) -> Stateful<Div> {
        let inks = &self.shown.inks;
        div()
            .id("card")
            .role(role)
            .occlude()
            .w(px(w))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(18.0))
            .shadow_lg()
            // It may lie over the nearest wave, which has its colour.
            .border_1()
            .border_color(inks.foam.color().opacity(0.3))
            .bg(inks.front.color())
            .text_color(inks.foam.color())
            // Under it, a press means that nothing is wanted.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }

    fn picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let Shown { w, h, .. } = self.shown;
        let picks = self.picks(cx).len();
        let searches = self.searches();
        let tall = ((picks + 1) as f32 * LINE).min(h - 200.0).max(LINE);
        let lines = cx.processor(|this: &mut Self, lines: Range<usize>, _, cx| {
            let picks = this.picks(cx);
            let line = |i: usize| {
                let words = match i.checked_sub(1) {
                    None => tr("New Playlist…").into(),
                    Some(i) => picks.get(i)?.title.clone().into(),
                };
                let line = this.line(i, words, "playlist");
                Some(
                    line.on_click(cx.listener(move |this, _, window, cx| this.pick(i, window, cx))),
                )
            };
            lines.filter_map(line).collect::<Vec<_>>()
        });
        self.card((w - 24.0).min(400.0), Role::Dialog)
            .pb_3()
            .child(self.head(tr("Add to Playlist").into()))
            .when(searches, |card| {
                card.child(self.field(&self.sought).mx_4().mb_2())
            })
            .child(
                uniform_list("playlists", picks + 1, lines)
                    .track_scroll(&self.list)
                    .h(px(tall)),
            )
            .into_any_element()
    }

    fn field(&self, field: &Entity<Field>) -> Div {
        let ink = self.shown.inks.foam.color();
        div()
            .text_size(px(18.0))
            .line_height(px(28.0))
            .child(field.clone())
            .child(
                canvas(
                    |_, _, _| {},
                    move |b, _, window, _| draw::paint_underline(b, ink, window),
                )
                .w_full()
                .h(px(8.0)),
            )
    }

    fn written_form(&self, playlist: Option<&Playlist>, cx: &mut Context<Self>) -> AnyElement {
        let (ink, ground) = (self.shown.inks.foam.color(), self.shown.inks.front.color());
        let on = self.public;
        let (head, save) = match playlist {
            Some(_) => (tr("Edit Details"), tr("Save")),
            None => (tr("New Playlist"), tr("Create")),
        };
        let able = !self.busy && !self.written(cx).title.is_empty();
        let switch = div()
            .id("public")
            .role(Role::Switch)
            .aria_label(tr("Public"))
            .flex()
            .items_center()
            .gap_4()
            .py_2()
            .px_4()
            .cursor_pointer()
            .when(self.on == Some(2), |line| line.bg(ink.opacity(0.18)))
            .on_click(cx.listener(|this, _, _, cx| this.flip(cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(16.0))
                            .line_height(px(22.0))
                            .font_weight(FontWeight::BOLD)
                            .child(tr("Public")),
                    )
                    .child(
                        div()
                            .text_size(px(14.0))
                            .line_height(px(19.0))
                            .opacity(0.8)
                            .child(tr("Anyone can find it and see what's in it")),
                    ),
            )
            .child(
                div()
                    .w(px(46.0))
                    .h(px(26.0))
                    .p(px(4.0))
                    .flex_none()
                    .flex()
                    .when(on, |s| s.justify_end())
                    .rounded_full()
                    .bg(ink.opacity(if on { 1.0 } else { 0.3 }))
                    .child(
                        div()
                            .size(px(18.0))
                            .rounded_full()
                            .bg(if on { ground } else { ink }),
                    ),
            );
        self.card((self.shown.w - 24.0).min(420.0), Role::Dialog)
            .pb_4()
            .gap_3()
            .child(self.head(head.into()))
            .child(self.field(&self.title).mx_4())
            .child(self.field(&self.about).mx_4())
            .child(switch)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .px_4()
                    .child(
                        self.button(3, tr("Cancel"), false, true)
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    )
                    .child(
                        self.button(4, save, true, able)
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    ),
            )
            .into_any_element()
    }

    fn doubt(&self, playlist: &Playlist, cx: &mut Context<Self>) -> AnyElement {
        let title = tr("Delete “{title}”?").replace("{title}", &playlist.title);
        self.card((self.shown.w - 24.0).min(420.0), Role::AlertDialog)
            .p_5()
            .gap_3()
            .child(
                div()
                    .titled(&title)
                    .text_size(px(19.0))
                    .line_height(px(27.0))
                    .child(title),
            )
            .child(div().text_size(px(15.0)).line_height(px(22.0)).child(tr(
                "The playlist will be deleted from your TIDAL account. This can't be undone.",
            )))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .mt_2()
                    .child(
                        self.button(0, tr("Cancel"), false, true)
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    )
                    .child(
                        self.button(1, tr("Delete"), true, true)
                            .on_click(cx.listener(|this, _, _, cx| this.delete(cx))),
                    ),
            )
            .into_any_element()
    }
}

/// The songs, asked for if need be. If they do not come, it says so.
async fn gather(swell: &Rc<Swell>, songs: Load) -> Option<Vec<TrackInfo>> {
    let list = match songs {
        Load::Here(songs) => return Some(songs),
        Load::Of(list) => list,
    };
    let failed = list.failed();
    let asked = runtime::spawn(lists::all_of(swell.api.clone(), list));
    asked
        .await
        .inspect_err(|err| swell.problem(failed, err))
        .ok()
}

/// What can be done, in groups.
fn entries(subject: &Subject, swell: &Swell) -> Vec<Entry> {
    let liked = |item: &Item| swell.library.is_loaded().then(|| swell.is_liked(item));
    let groups = groups(subject, liked).into_iter();
    let mut all: Vec<Entry> = Vec::new();
    for group in groups.filter(|group| !group.is_empty()) {
        let several = !all.is_empty();
        let lines = group.into_iter().enumerate();
        all.extend(lines.map(|(i, (words, act))| Entry {
            words,
            act,
            apart: several && i == 0,
        }));
    }
    all
}

type Group = Vec<(SharedString, Act)>;

/// `liked` says whether something is a favourite, once that is known.
fn groups(subject: &Subject, liked: impl Fn(&Item) -> Option<bool>) -> [Group; 5] {
    let mut all: [Group; 5] = Default::default();
    let [listen, order, go, own, last] = &mut all;
    let song = subject.one();
    let none = match &subject.songs {
        Load::Here(songs) => songs.is_empty(),
        Load::Of(list) => !matches!(list, List::Album(_) | List::Playlist(_) | List::Mix(_)),
    };
    if !none {
        listen.push((tr("Play Next").into(), Act::Queue { next: true }));
        listen.push((tr("Add to Queue").into(), Act::Queue { next: false }));
        listen.push((tr("Add to Playlist").into(), Act::ToPlaylist));
    }
    let item = match (song, &subject.door) {
        (Some(song), _) => Some(Item::Track(song.id)),
        (_, Some(door)) if subject.own.is_none() => door.to.item(),
        _ => None,
    };
    if let Some(item) = item
        && let Some(liked) = liked(&item)
    {
        let words = match (&item, liked) {
            (Item::Artist(_), false) => tr("Follow"),
            (Item::Artist(_), true) => tr("Unfollow"),
            (_, false) => tr("Add to Favourites"),
            (_, true) => tr("Remove from Favourites"),
        };
        listen.push((words.into(), Act::Like(item)));
    }
    if let (Some(place), Some(_)) = (subject.place, song) {
        if place.row > place.first {
            order.push((tr("Move Up").into(), Act::Move(place.row - 1)));
        }
        if place.row < place.last {
            order.push((tr("Move Down").into(), Act::Move(place.row + 1)));
        }
        let words = match place.first {
            0 => tr("Remove from This Playlist"),
            // What plays is above all that can be moved in the queue.
            _ => tr("Remove from Queue"),
        };
        order.push((words.into(), Act::Remove));
    }
    if let Some(song) = song {
        if let Some(door) = Door::album_of(song) {
            go.push((tr("Go to Album").into(), Act::Open(door)));
        }
        let artists: Vec<_> = song.artists.iter().filter_map(Door::artist).collect();
        let several = artists.len() > 1;
        for door in artists {
            let words = match several {
                true => format!("{}: {}", tr("Go to Artist"), door.title).into(),
                false => tr("Go to Artist").into(),
            };
            go.push((words, Act::Open(door)));
        }
        let radio = Door::radio(List::TrackRadio(song.id), &song.title);
        go.push((tr("Track Radio").into(), Act::Open(radio)));
        own.push((
            tr("Credits").into(),
            Act::Panel(Topic::TrackCredits(song.id)),
        ));
        if subject.playing {
            own.push((tr("Audio Format").into(), Act::Panel(Topic::Format)));
            own.push((tr("Sleep Timer").into(), Act::Panel(Topic::Sleep)));
        }
        own.push((tr("Copy Link").into(), Act::Copy(song.share_url())));
    }
    if let Some(playlist) = &subject.own {
        own.push((tr("Edit Details…").into(), Act::Edit));
        let words = match playlist.public_playlist {
            true => tr("Make Private"),
            false => tr("Make Public"),
        };
        own.push((words.into(), Act::Publish(!playlist.public_playlist)));
        last.push((tr("Delete Playlist…").into(), Act::Delete));
    }
    match subject.door.as_ref().map(|door| (&door.to, &door.title)) {
        Some((List::Album(id), _)) => {
            own.push((tr("Credits").into(), Act::Panel(Topic::AlbumCredits(*id))));
            own.push((tr("Review").into(), Act::Panel(Topic::Review(*id))));
        }
        Some((List::Artist(id), name)) => {
            let radio = Door::radio(List::ArtistRadio(*id), name);
            go.push((tr("Artist Radio").into(), Act::Open(radio)));
            own.push((tr("Biography").into(), Act::Panel(Topic::Biography(*id))));
            last.push((tr("Block Artist").into(), Act::Block(*id, name.clone())));
        }
        _ => {}
    }
    if let Some(link) = subject.door.as_ref().and_then(|door| door.to.link()) {
        own.push((tr("Copy Link").into(), Act::Copy(link)));
    }
    all
}

impl Render for Menu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let card = match &self.sheet {
            Sheet::Menu(entries) => self.menu(entries, cx),
            Sheet::Pick => self.picker(cx),
            Sheet::Form(playlist) => self.written_form(playlist.as_ref(), cx),
            Sheet::Delete(playlist) => self.doubt(playlist, cx),
        };
        let veil = self.shown.inks.sky.color();
        let centred = !matches!(self.sheet, Sheet::Menu(_));
        at(0.0, 0.0)
            .id("menu")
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
            .when(centred, |all| {
                all.bg(veil.opacity(0.7))
                    .flex()
                    .items_center()
                    .justify_center()
            })
            .child(card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(subject: &Subject) -> Vec<Act> {
        let groups = groups(subject, |_| Some(false));
        groups.into_iter().flatten().map(|(_, act)| act).collect()
    }

    #[test]
    fn a_song_moves_only_where_there_is_room() {
        let moves = |row, first, last| {
            let place = Some(Place { row, first, last });
            let acts = acts(&Subject::song(&TrackInfo::default(), place));
            let to = acts.iter().filter_map(|act| match act {
                Act::Move(to) => Some(*to),
                _ => None,
            });
            assert!(acts.iter().any(|act| matches!(act, Act::Remove)));
            to.collect::<Vec<_>>()
        };
        assert_eq!(moves(3, 1, 9), [2, 4]);
        assert_eq!(moves(1, 1, 9), [2]);
        assert_eq!(moves(9, 0, 9), [8]);
        assert!(moves(0, 0, 0).is_empty());
    }

    #[test]
    fn only_the_users_own_playlist_can_be_deleted() {
        let list = List::Playlist("x".into());
        let mut subject = Subject {
            title: "x".into(),
            songs: Load::Of(list.clone()),
            door: Some(Door::new(list, "x")),
            place: None,
            own: None,
            playing: false,
        };
        let deletes = |s: &Subject| acts(s).iter().any(|act| matches!(act, Act::Delete));
        assert!(!deletes(&subject));
        subject.own = Some(Playlist::default());
        assert!(deletes(&subject));
        // It is always in the collection: there is no heart for it.
        assert!(!acts(&subject).iter().any(|act| matches!(act, Act::Like(_))));
    }
}

//! The list: songs, records, people and what a search finds. Only the rows in sight exist.

mod edit;

pub use edit::Carried;
use edit::{Draft, songs_of};
use gpui::{
    AnyElement, Context, Entity, EventEmitter, FocusHandle, FontWeight, Hsla, MouseButton,
    MouseDownEvent, RenderImage, Role, ScrollStrategy, SharedString, Task, UniformListScrollHandle,
    WeakEntity, Window, canvas, div, prelude::*, px, uniform_list,
};
use lru::LruCache;
use std::{collections::HashMap, num::NonZeroUsize, ops::Range, rc::Rc, sync::Arc, time::Duration};
use tokio::sync::Notify;

use crate::{
    app::Marea,
    covers::{self, Picture},
    draw::{self, Icon},
    field::{Field, Typed},
    i18n::tr,
    library,
    lists::{self, Arrival, Door, List, Row, tracks},
    menu::{Ask, Load, Place, Subject},
    model::TrackInfo,
    order::{Order, Sort, filter_hint},
    panel::Topic,
    player::Swell,
    runtime, scene,
    sea::{self, BAND},
    search_data,
    song::Song,
    views::{
        ASIDE, DISPLAY, MENU, SIDE, Shown, Titled, artists, at, clock, icon_button, link_to, roomy,
    },
    wave,
};

const ROW: f32 = 62.0;
/// The queue's are lower: it is there to be looked over.
const LOW: f32 = 52.0;
/// Small pictures and silhouettes kept for rows out of sight.
const KEPT: NonZeroUsize = NonZeroUsize::new(300).unwrap();
/// While the list flies past, only the rows where it stops are worth fetching.
const SETTLE: Duration = Duration::from_millis(90);
/// How long after a small picture did not come it is asked for again, if it is still in sight.
const AGAIN: Duration = Duration::from_secs(5);
/// How long after the last letter a search is made.
const TYPING: Duration = Duration::from_millis(300);
/// How many pages one can go back.
const PAST: usize = 30;
/// The next part of a long list is asked for this many rows before its end.
const AHEAD: usize = 20;

type Wave = Arc<Vec<f32>>;

/// A page of the list, as it was left.
struct Page {
    id: u64,
    door: Door,
    rows: Vec<Row>,
    order: Order,
    /// Every row, while only some are shown or in another order.
    all: Option<Vec<Row>>,
    songs: usize,
    minutes: u32,
    loading: bool,
    failed: bool,
    /// What was searched for, if this is the search.
    query: String,
    fetching: Option<Task<()>>,
    /// Asks for the next part of a list that waits to be asked.
    wanted: Arc<Notify>,
    scroll: UniformListScrollHandle,
}

impl Page {
    fn new(id: u64, door: Door) -> Self {
        Self {
            id,
            loading: !door.to.is_here(),
            door,
            rows: Vec::new(),
            order: Order::default(),
            all: None,
            songs: 0,
            minutes: 0,
            failed: false,
            query: String::new(),
            fetching: None,
            wanted: Arc::default(),
            scroll: UniformListScrollHandle::new(),
        }
    }

    /// Every row there is, to change them. `sift` has to follow.
    fn all(&mut self) -> &mut Vec<Row> {
        self.all.as_mut().unwrap_or(&mut self.rows)
    }

    /// Shows the rows that are wanted in the order they are wanted.
    fn sift(&mut self) {
        if self.order.is_plain() {
            if let Some(all) = self.all.take() {
                self.rows = all;
            }
        } else {
            let all = self
                .all
                .get_or_insert_with(|| std::mem::take(&mut self.rows));
            self.rows = self.order.view(all);
        }
        self.count();
    }

    fn count(&mut self) {
        let songs = self.rows.iter().filter_map(Row::song);
        self.songs = songs.clone().count();
        self.minutes = (songs.map(|s| s.seconds).sum::<f32>() / 60.0) as u32;
    }

    /// What there is to say when there are no rows.
    fn quiet(&self) -> Option<SharedString> {
        let to = &self.door.to;
        Some(match (self.rows.len(), self.loading, self.failed) {
            (1.., ..) => return None,
            (_, true, _) => tr("Loading…").into(),
            (_, _, true) => to.failed().into(),
            _ if !self.order.query().is_empty() => tr("No Matches for “{query}”")
                .replace("{query}", self.order.query())
                .into(),
            _ if !self.query.is_empty() => tr("No Results for “{query}”")
                .replace("{query}", &self.query)
                .into(),
            _ => to.empty().into(),
        })
    }

    /// The songs that go on after one is played, and where it is among them.
    fn songs_from(&self, i: usize) -> (Vec<TrackInfo>, usize) {
        // On these pages each section is a list of its own.
        let apart = matches!(
            self.door.to,
            List::Search
                | List::Artist(_)
                | List::Home
                | List::Explore
                | List::Page(_)
                | List::History
        );
        let is_song = |row: &Row| row.song().is_some();
        let (mut from, mut to) = (0, self.rows.len());
        if apart {
            from = self.rows[..i]
                .iter()
                .rposition(|r| !is_song(r))
                .map_or(0, |at| at + 1);
            to = self.rows[i..]
                .iter()
                .position(|r| !is_song(r))
                .map_or(to, |n| i + n);
        }
        let info = |row: &Row| row.song().map(|s| s.info.clone());
        let before = self.rows[from..i].iter().filter(|r| is_song(r)).count();
        (
            self.rows[from..to].iter().filter_map(info).collect(),
            before,
        )
    }

    /// What "Playing from" says.
    /// What it is written in: the search, or the filter when it is open.
    fn typed(&self) -> Option<&str> {
        match &self.door.to {
            List::Search => Some(&self.query),
            _ => self.order.filter.as_deref(),
        }
    }

    fn source(&self) -> String {
        if self.door.to == List::Search {
            tr("Search “{query}”").replace("{query}", &self.query)
        } else {
            self.door.title.to_string()
        }
    }
}

pub struct Songs {
    pub shown: Shown,
    /// How much of the current song's silhouette is inked, in fortieths.
    pub played: u32,
    /// It is the queue, beside or over whatever else is shown, and leads nowhere else.
    pinned: bool,
    marea: WeakEntity<Marea>,
    swell: Option<Rc<Swell>>,
    page: Page,
    /// The pages behind this one, which are gone back to.
    past: Vec<Page>,
    pages: u64,
    field: Entity<Field>,
    /// Where the keyboard goes while nothing is typed.
    home: FocusHandle,
    /// The cover of the latest favourite, which stands for them all.
    favourite: Option<Picture>,
    /// What each row wears; nothing while it is on its way, or if there is none.
    pictures: LruCache<Picture, Option<Arc<RenderImage>>>,
    waves: LruCache<u64, Option<Wave>>,
    in_sight: Range<usize>,
    settling: Option<Task<()>>,
    /// The playlists that are open, or still being changed.
    drafts: HashMap<String, Draft>,
    /// Between which rows a song would be dropped, how far down the list it is held and how
    /// high the list is.
    gap: Option<usize>,
    /// The song held comes from another list.
    guest: bool,
    held: (f32, f32),
    pulling: Option<Task<()>>,
}

impl EventEmitter<Ask> for Songs {}

impl Songs {
    pub fn new(
        shown: Shown,
        pinned: bool,
        home: FocusHandle,
        marea: WeakEntity<Marea>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(|cx| Field::new(tr("Search TIDAL"), cx));
        cx.subscribe_in(&field, window, |this, _, typed, window, cx| match typed {
            Typed::Changed => this.search(false, cx),
            Typed::Done if this.page.door.to != List::Search => window.focus(&this.home, cx),
            Typed::Leave if this.page.door.to != List::Search => this.filter(window, cx),
            Typed::Done => {
                let door = lists::link(this.field.read(cx).text().trim());
                match door {
                    Some(door) => this.open(door, window, cx),
                    None => {
                        this.search(true, cx);
                        search_data::remember(&this.page.query);
                    }
                }
            }
            Typed::Leave => this.back(window, cx),
        })
        .detach();
        // Its number tells its songs from those of any other page.
        let mut page = match pinned {
            true => Page::new(u64::MAX, Door::queue()),
            false => Page::new(0, Door::favourites()),
        };
        page.loading = !pinned;
        Self {
            shown,
            played: 0,
            pinned,
            marea,
            swell: None,
            page,
            past: Vec::new(),
            pages: 0,
            field,
            home,
            favourite: None,
            pictures: LruCache::new(KEPT),
            waves: LruCache::new(KEPT),
            in_sight: 0..0,
            settling: None,
            drafts: HashMap::new(),
            gap: None,
            guest: false,
            held: (0.0, 0.0),
            pulling: None,
        }
    }

    pub fn connect(&mut self, swell: Rc<Swell>, cx: &mut Context<Self>) {
        self.swell = Some(swell);
        self.fill(cx);
        cx.spawn(async move |this, cx| {
            search_data::recent().await;
            let _ = this.update(cx, |this, cx| this.refresh(cx));
        })
        .detach();
    }

    /// Forgets everything of an account.
    pub fn sign_out(&mut self, cx: &mut Context<Self>) {
        self.swell = None;
        if self.pinned {
            self.page.rows.clear();
        } else {
            self.pages += 1;
            self.page = Page::new(self.pages, Door::favourites());
            self.page.loading = true;
        }
        self.past.clear();
        self.favourite = None;
        self.drafts.clear();
        self.gap = None;
        self.waves.clear();
        self.undress(cx);
    }

    /// Lets go of the small pictures, in memory and on the graphics card.
    pub fn undress(&mut self, cx: &mut Context<Self>) {
        self.settling = None;
        // The rows ask for theirs again when they are next drawn.
        self.in_sight = 0..0;
        while let Some((_, picture)) = self.pictures.pop_lru() {
            if let Some(picture) = picture {
                cx.drop_image(picture, None);
            }
        }
        cx.notify();
    }

    /// The lists, or what is in the queue, changed.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(swell) = &self.swell else { return };
        let rows = match self.page.door.to {
            List::Collection => lists::collection(swell, self.favourite.clone()),
            List::Queue => lists::queue(swell),
            List::Mixes => lists::mixes(swell),
            List::Search if self.page.query.is_empty() => lists::recent(),
            // Its heart may have changed.
            _ => return cx.notify(),
        };
        if rows != *self.page.all() {
            *self.page.all() = rows;
            self.page.sift();
            cx.notify();
        }
    }

    pub fn learn(&mut self, song: u64, wave: Wave, cx: &mut Context<Self>) {
        self.waves.put(song, Some(wave));
        cx.notify();
    }

    /// The page that is open.
    pub fn here(&self) -> &List {
        &self.page.door.to
    }

    fn tall(&self) -> f32 {
        if self.pinned { LOW } else { ROW }
    }

    /// How wide the list is.
    fn across(&self) -> f32 {
        match self.pinned {
            true => ASIDE,
            false => self.shown.room - self.left() - SIDE,
        }
    }

    fn left(&self) -> f32 {
        match roomy(self.shown.w) {
            true => SIDE + MENU + 28.0,
            false => SIDE - 16.0,
        }
    }

    // ---- From page to page ---------------------------------------------------------

    /// Opens a page, or goes back to it if it is the one before.
    pub fn open(&mut self, door: Door, window: &mut Window, cx: &mut Context<Self>) {
        if self.swell.is_none() {
            return;
        }
        if door.to == self.page.door.to {
            self.page.scroll.scroll_to_item(0, ScrollStrategy::Top);
        } else if self.past.last().is_some_and(|p| p.door.to == door.to) {
            return self.back(window, cx);
        } else {
            self.pages += 1;
            let next = Page::new(self.pages, door);
            let left = std::mem::replace(&mut self.page, next);
            if self.past.len() == PAST {
                self.past.remove(0);
            }
            self.past.push(left);
            self.fill(cx);
            self.tidy();
        }
        self.arrived(window, cx);
    }

    pub fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.turn_back(cx) {
            self.arrived(window, cx);
        } else {
            window.focus(&self.home, cx);
        }
    }

    /// Puts back the page behind this one, if there is one.
    fn turn_back(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(page) = self.past.pop() else {
            return false;
        };
        self.page = page;
        self.gap = None;
        self.refresh(cx);
        self.tidy();
        true
    }

    fn arrived(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.in_sight = 0..0;
        if let Some(query) = self.page.typed().map(str::to_owned) {
            let hint = match &self.page.door.to {
                List::Search => tr("Search TIDAL"),
                to => filter_hint(to),
            };
            self.field.update(cx, |field, cx| {
                field.hint(hint);
                if field.text().trim() != query {
                    field.set(&query, cx);
                }
                field.select_all(cx);
            });
        }
        self.take_keys(window, cx);
        cx.notify();
    }

    /// Gives the keyboard to whom it belongs on this page.
    pub fn take_keys(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page.typed().is_some() {
            window.focus(&self.field.read(cx).focus.clone(), cx);
        } else {
            window.focus(&self.home, cx);
        }
    }

    /// Whether letters are being typed, rather than asking things of the player.
    pub fn typing(&self, window: &Window, cx: &gpui::App) -> bool {
        self.field.read(cx).focus.is_focused(window)
    }

    /// Has the page's rows brought.
    fn fill(&mut self, cx: &mut Context<Self>) {
        let Some(swell) = self.swell.clone() else {
            return;
        };
        if self.page.door.to.is_here() {
            return self.refresh(cx);
        }
        if let List::Playlist(id) = &self.page.door.to {
            return self.open_playlist(id.clone(), cx);
        }
        let id = self.page.id;
        let mut arrivals = self.page.door.to.fetch(&swell, self.page.wanted.clone());
        self.page.fetching = Some(cx.spawn(async move |this, cx| {
            while let Some(arrival) = arrivals.recv().await {
                if this
                    .update(cx, |this, cx| this.arrive(id, arrival, cx))
                    .is_err()
                {
                    return;
                }
            }
        }));
        cx.notify();
    }

    fn arrive(&mut self, id: u64, arrival: anyhow::Result<Arrival>, cx: &mut Context<Self>) {
        // It may be for a page that is waiting to be gone back to.
        let Some(page) = std::iter::once(&mut self.page)
            .chain(&mut self.past)
            .find(|page| page.id == id)
        else {
            return;
        };
        match arrival {
            Ok(Arrival::About(door)) => page.door = door,
            Ok(Arrival::More(mut rows)) => page.all().append(&mut rows),
            Ok(Arrival::All(rows)) => *page.all() = rows,
            Ok(Arrival::Done) => page.loading = false,
            Err(err) => {
                page.loading = false;
                page.failed = page.all().is_empty();
                if let Some(swell) = &self.swell {
                    swell.problem(page.door.to.failed(), &err);
                }
            }
        }
        page.sift();
        if page.door.to == List::Favourites
            && let Some(first) = page
                .all()
                .iter()
                .find_map(|r| r.song().and_then(|s| s.picture()))
        {
            self.favourite = Some(first);
        }
        cx.notify();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.page.count();
        cx.notify();
    }

    /// Opens the field that filters the page, or closes it.
    pub fn filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if Sort::of(&self.page.door.to).is_empty() {
            return;
        }
        let open = self.page.order.filter.is_none();
        self.page.order.filter = open.then(String::new);
        self.page.sift();
        self.arrived(window, cx);
    }

    pub fn sort_by(&mut self, sort: Sort, down: bool, cx: &mut Context<Self>) {
        self.page.order.sort = sort;
        self.page.order.down = down;
        self.page.sift();
        self.page.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    /// The ways the page can be sorted, and how it is.
    pub fn sorting(&self) -> (List, Sort, bool) {
        let order = &self.page.order;
        (self.page.door.to.clone(), order.sort, order.down)
    }

    /// Searches for what is written, once the hand rests or at once.
    fn search(&mut self, at_once: bool, cx: &mut Context<Self>) {
        if let Some(filter) = &mut self.page.order.filter {
            *filter = self.field.read(cx).text().to_owned();
            self.page.sift();
            self.page.scroll.scroll_to_item(0, ScrollStrategy::Top);
            return cx.notify();
        }
        let (Some(swell), true) = (&self.swell, self.page.door.to == List::Search) else {
            return;
        };
        let query = self.field.read(cx).text().trim().to_owned();
        let same = query == self.page.query;
        if same && !(at_once && (self.page.loading || self.page.failed)) {
            return;
        }
        self.page.query = query.clone();
        self.page.failed = false;
        self.page.fetching = None;
        self.page.loading = false;
        if query.is_empty() {
            self.page.scroll.scroll_to_item(0, ScrollStrategy::Top);
            return self.refresh(cx);
        }
        if let Some(door) = lists::link(&query) {
            self.page.rows = vec![Row::Door(door)];
            return self.changed(cx);
        }
        // What was found for the last letter stays until there is something better.
        if !matches!(self.page.rows.first(), Some(Row::Heading(_, _))) || self.shows_recent() {
            self.page.rows.clear();
        }
        self.page.loading = true;
        let (id, api) = (self.page.id, swell.api.clone());
        self.page.fetching = Some(cx.spawn(async move |this, cx| {
            if !at_once {
                cx.background_executor().timer(TYPING).await;
            }
            let found = runtime::spawn(lists::search(api, query)).await;
            let _ = this.update(cx, |this, cx| {
                match found {
                    Ok(rows) => {
                        this.arrive(id, Ok(Arrival::All(rows)), cx);
                        if this.page.id == id {
                            this.page.scroll.scroll_to_item(0, ScrollStrategy::Top);
                        }
                    }
                    Err(err) => {
                        if this.page.id == id {
                            this.page.rows.clear();
                        }
                        this.arrive(id, Err(err), cx);
                    }
                }
                this.arrive(id, Ok(Arrival::Done), cx);
            });
        }));
        cx.notify();
    }

    fn shows_recent(&self) -> bool {
        self.page.rows.last() == Some(&Row::Forget)
    }

    // ---- What can be asked of a page --------------------------------------------------

    /// Brings the song that plays into sight, if it is in the list.
    pub fn find(&mut self, cx: &mut Context<Self>) {
        let playing = |row: &Row| row.song().is_some_and(|s| *s == self.shown.song);
        if let Some(i) = self.page.rows.iter().position(playing) {
            self.page.scroll.scroll_to_item(i, ScrollStrategy::Center);
            cx.notify();
        }
    }

    fn pressed(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(swell), Some(row)) = (self.swell.clone(), self.page.rows.get(i).cloned()) else {
            return;
        };
        if self.page.door.to == List::Search && !self.page.query.is_empty() {
            search_data::remember(&self.page.query);
        }
        let song = match row {
            Row::Heading(_, None) => return,
            Row::Heading(_, Some(door)) | Row::Door(door) => return self.open(door, window, cx),
            Row::Words(words) => {
                self.field.update(cx, |field, cx| field.set(&words, cx));
                self.take_keys(window, cx);
                search_data::remember(&words);
                return self.search(true, cx);
            }
            Row::New => return cx.emit(Ask::NewPlaylist),
            Row::Forget => {
                search_data::clear_recent();
                self.take_keys(window, cx);
                return self.refresh(cx);
            }
            Row::Song(song) => song,
        };
        if song == self.shown.song {
            swell.ask(|p| p.toggle());
        } else if !song.info.available {
        } else if self.page.door.to == List::Queue {
            // The first row is what plays now.
            if let Some(ahead) = i.checked_sub(1) {
                swell.ask(|p| p.jump_to(ahead));
            }
        } else {
            let (songs, from) = self.page.songs_from(i);
            swell.play(songs, from, self.page.source(), self.page.door.to.target());
        }
    }

    fn play(&mut self, shuffled: bool, cx: &mut Context<Self>) {
        let Some(swell) = self.swell.clone() else {
            return;
        };
        let (title, target) = (self.page.source(), self.page.door.to.target());
        let go = move |songs: Vec<TrackInfo>| {
            if shuffled {
                swell.play_shuffled(songs, title, target);
            } else if songs.is_empty() {
                swell.say(tr("There's nothing to play here"));
            } else {
                swell.play(songs, 0, title, target);
            }
        };
        // An artist's page only shows a few of the songs that this plays.
        let (List::Artist(artist), Some(swell)) = (&self.page.door.to, self.swell.clone()) else {
            return go(songs_of(&self.page.rows));
        };
        let songs = lists::top_tracks(swell.api.clone(), *artist);
        cx.spawn(async move |_, _| match runtime::spawn(songs).await {
            Ok(songs) => go(songs),
            Err(err) => swell.problem(tr("Couldn't load the artist's tracks"), &err),
        })
        .detach();
    }

    /// Asks for the menu of a row.
    fn menu_of(&mut self, i: usize, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        let subject = match self.page.rows.get(i) {
            Some(Row::Song(song)) => {
                let movable = self.movable();
                let place = movable.contains(&i).then(|| Place {
                    row: i,
                    first: movable.start,
                    last: movable.end - 1,
                });
                Subject::song(&song.info, place)
            }
            Some(Row::Door(door)) if door.to.link().is_some() => {
                let Some(swell) = &self.swell else { return };
                Subject::door(door, swell)
            }
            _ => return,
        };
        cx.emit(Ask::Menu(Box::new(subject), at));
    }

    /// Asks for the menu of the whole page.
    fn menu_of_page(&mut self, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        let subject = Subject {
            title: self.page.door.title.clone(),
            songs: Load::Here(match self.page.door.to {
                // It only has some of theirs.
                List::Artist(_) => Vec::new(),
                _ => songs_of(&self.page.rows),
            }),
            door: Some(self.page.door.clone()),
            place: None,
            own: self.own(),
            playing: false,
        };
        cx.emit(Ask::Menu(Box::new(subject), at));
    }

    // ---- What rows wear -------------------------------------------------------

    fn picture_of(&self, i: usize) -> Option<Picture> {
        match self.page.rows.get(i)? {
            // An album's songs all wear the same: they show their number instead.
            Row::Song(_) if matches!(self.page.door.to, List::Album(_)) => None,
            Row::Song(song) => song.picture(),
            Row::Door(door) => door.picture.clone(),
            _ => None,
        }
    }

    fn song_at(&self, i: usize) -> Option<&Arc<Song>> {
        self.page.rows.get(i).and_then(Row::song)
    }

    fn look(&mut self, rows: Range<usize>, cx: &mut Context<Self>) {
        if self.page.loading && rows.end + AHEAD > self.page.rows.len() {
            self.page.wanted.notify_one();
        }
        self.in_sight = rows;
        if self.settling.is_some() {
            return;
        }
        let missing = self.in_sight.clone().any(|i| {
            self.picture_of(i)
                .is_some_and(|p| !self.pictures.contains(&p))
                || self.song_at(i).is_some_and(|s| !self.waves.contains(&s.id))
        });
        if missing {
            self.settling = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SETTLE).await;
                let _ = this.update(cx, |this, cx| {
                    this.settling = None;
                    this.dress(cx);
                });
            }));
        }
    }

    fn dress(&mut self, cx: &mut Context<Self>) {
        for i in self.in_sight.clone() {
            if let Some(picture) = self.picture_of(i) {
                self.fetch_picture(picture, cx);
            }
            if let Some(song) = self.song_at(i).map(|s| s.id)
                && !self.waves.contains(&song)
            {
                self.waves.put(song, None);
                cx.spawn(async move |this, cx| {
                    let known = runtime::spawn(async move { Ok(wave::known(song).await) }).await;
                    if let Ok(Some(heard)) = known {
                        let wave = Arc::new(heard.wave);
                        let _ = this.update(cx, |this, cx| this.learn(song, wave, cx));
                    }
                })
                .detach();
            }
        }
    }

    fn fetch_picture(&mut self, picture: Picture, cx: &mut Context<Self>) {
        if self.pictures.contains(&picture) {
            return;
        }
        self.put_on(picture.clone(), None, cx);
        cx.spawn(async move |this, cx| {
            let wanted = picture.clone();
            let bytes = runtime::spawn(async move { covers::picture(&wanted, 160).await }).await;
            let small = match bytes {
                Ok(bytes) => {
                    cx.background_spawn(async move { scene::thumbnail(&bytes) })
                        .await
                }
                Err(err) => {
                    log::info!("no small cover: {err:#}");
                    if covers::is_missing(&err) {
                        return;
                    }
                    cx.background_executor().timer(AGAIN).await;
                    let _ = this.update(cx, |this, cx| {
                        // The row asks for it when it is next drawn.
                        if let Some(None) = this.pictures.peek(&picture) {
                            this.pictures.pop(&picture);
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            if small.is_some() {
                let _ = this.update(cx, |this, cx| {
                    this.put_on(picture, small, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn put_on(
        &mut self,
        picture: Picture,
        small: Option<Arc<RenderImage>>,
        cx: &mut Context<Self>,
    ) {
        if let Some((_, Some(old))) = self.pictures.push(picture, small) {
            cx.drop_image(old, None);
        }
    }

    // ---- Rows --------------------------------------------------------------------

    /// A small picture, or a patch of colour until there is one.
    fn worn(
        &mut self,
        picture: Option<Picture>,
        round: bool,
        size: f32,
    ) -> impl IntoElement + use<> {
        let accent = self.shown.inks.accent.color();
        let image = picture.and_then(|p| self.pictures.get(&p).cloned().flatten());
        canvas(
            |_, _, _| {},
            move |b, _, window, _| match image {
                Some(image) => sea::paint_cover(b, round, &image, window),
                None => {
                    let corner = if round { b.size.width / 2.0 } else { px(0.0) };
                    let patch = gpui::fill(b, accent.opacity(0.35)).corner_radii(corner);
                    window.paint_quad(patch);
                }
            },
        )
        .size(px(size))
        .flex_none()
    }

    fn row(&mut self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.page.rows.get(i).cloned() else {
            return div().into_any_element();
        };
        let text = self.shown.inks.text.color();
        let of_album = matches!(self.page.door.to, List::Album(_));
        let (tall, sign) = (self.tall(), self.tall() - 18.0);
        let square = || {
            div()
                .size(px(sign))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
        };
        let mut current = false;
        let mut available = true;
        let (sign, title, more) = match &row {
            Row::Heading(title, door) => {
                return self.heading(i, title.clone(), door.is_some(), text, cx);
            }
            Row::Song(song) => {
                current = *song == self.shown.song;
                available = song.info.available;
                let sign = if of_album {
                    let number = song.info.track_number.to_string();
                    square()
                        .font_family(DISPLAY)
                        .text_size(px(18.0))
                        .child(number)
                        .into_any_element()
                } else {
                    self.worn(song.picture(), false, sign).into_any_element()
                };
                (sign, song.title.clone(), song.artists.clone())
            }
            Row::Door(door) => {
                let round = matches!(door.to, List::Artist(_));
                let icon = icon_of(&door.to).filter(|_| door.picture.is_none());
                let sign = match icon {
                    Some(icon) => {
                        let shape = canvas(
                            |_, _, _| {},
                            move |b, _, window, _| draw::paint_icon(icon, b, text, window),
                        );
                        let accent = self.shown.inks.accent.color();
                        let patch = square().bg(accent.opacity(0.35));
                        patch.child(shape.size(px(22.0))).into_any_element()
                    }
                    None => {
                        let sign = self.worn(door.picture.clone(), round, sign);
                        sign.into_any_element()
                    }
                };
                (sign, door.title.clone(), door.more.clone())
            }
            Row::Words(words) => {
                let glass = canvas(
                    |_, _, _| {},
                    move |b, _, window, _| draw::paint_icon(Icon::Search, b, text, window),
                );
                let sign = square().child(glass.size(px(20.0)));
                (sign.into_any_element(), words.clone(), "".into())
            }
            Row::Forget => (square().into_any_element(), tr("Clear").into(), "".into()),
            Row::New => {
                let plus = canvas(
                    |_, _, _| {},
                    move |b, _, window, _| draw::paint_icon(Icon::Plus, b, text, window),
                );
                let sign = square().child(plus.size(px(22.0)));
                (
                    sign.into_any_element(),
                    tr("New Playlist…").into(),
                    "".into(),
                )
            }
        };
        let song = row.song();
        let wave = song.and_then(|s| self.waves.get(&s.id).cloned().flatten());
        let last = song.map(|s| clock(s.seconds));
        let across = self.across();
        let (on, off) = (text, text.opacity(if current { 0.3 } else { 0.2 }));
        let played = if current {
            self.played as f32 / 40.0
        } else {
            0.0
        };
        let movable = self.movable().contains(&i);
        let mut tools = Vec::new();
        if let (Some(song), Some(swell)) = (song.filter(|_| !self.pinned), &self.swell) {
            let item = library::Item::Track(song.id);
            let (liked, swell) = (swell.is_liked(&item), swell.clone());
            let words = match liked {
                true => tr("Remove from Favourites"),
                false => tr("Add to Favourites"),
            };
            let like = move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                cx.stop_propagation();
                swell.like(item.clone());
            };
            tools.push(icon_button(words, Icon::Heart(liked), 36.0, text).on_click(like));
        }
        if let Some(song) = song.filter(|_| movable) {
            let (id, words) = (
                song.id,
                match self.page.door.to {
                    List::Queue => tr("Remove from Queue"),
                    _ => tr("Remove from This Playlist"),
                },
            );
            let remove = cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.remove(i, id, cx);
            });
            tools.push(icon_button(words, Icon::Cross, 36.0, text).on_click(remove));
        }
        if song.is_some() || matches!(&row, Row::Door(door) if door.to.link().is_some()) {
            let open = cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                cx.stop_propagation();
                this.menu_of(i, e.position(), cx);
            });
            tools.push(icon_button(tr("More…"), Icon::More, 36.0, text).on_click(open));
        }
        let sky = self.shown.inks.sky.color();
        // To another place, to the queue or to a playlist in the menu.
        let carried = song.filter(|_| available).map(|song| self.carried(i, song));
        // In the queue a press plays: its rows are too small to be links too.
        let words = match song {
            Some(song) if !self.pinned => artists(song, &self.marea),
            _ => more.clone().into_any_element(),
        };
        // An album says once what it is called.
        let album = song
            .filter(|_| !of_album && across > 760.0)
            .and_then(|song| Door::album_of(&song.info))
            .map(|door| {
                div().w(px(across * 0.22)).flex_none().flex().child(
                    link_to(door.clone(), &self.marea)
                        .min_w_0()
                        .truncate()
                        .text_size(px(14.0))
                        .line_height(px(20.0))
                        .opacity(0.8)
                        .child(door.title),
                )
            });
        let (large, small) = match self.pinned {
            true => (15.0, 13.0),
            false => (17.0, 14.0),
        };
        div()
            .id(i)
            .group("row")
            .relative()
            .when_some(carried, |row, carried| row.on_drag(carried, Self::ghost))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    this.menu_of(i, e.position, cx);
                }),
            )
            .role(Role::Button)
            .aria_label(if more.is_empty() {
                title.clone()
            } else {
                format!("{title}, {more}").into()
            })
            .flex()
            .items_center()
            .gap_4()
            .w_full()
            .h(px(tall))
            .px(px(if self.pinned { 8.0 } else { 16.0 }))
            .rounded_md()
            .when(available, |row| {
                row.cursor_pointer().hover(|r| r.bg(text.opacity(0.08)))
            })
            .when(!available, |row| row.opacity(0.45))
            .on_click(cx.listener(move |this, _, window, cx| this.pressed(i, window, cx)))
            .child(sign)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(large))
                            .line_height(px(large + 6.0))
                            .font_weight(FontWeight::BOLD)
                            .when(current, |t| t.titled(&title))
                            .child(title),
                    )
                    .when(!more.is_empty(), |both| {
                        both.child(
                            div()
                                .truncate()
                                .text_size(px(small))
                                .line_height(px(small + 5.0))
                                .opacity(0.8)
                                .child(words),
                        )
                    }),
            )
            .children(album)
            .when(across > 560.0 && song.is_some(), |row| {
                let shape = canvas(
                    |_, _, _| {},
                    move |b, _, window, _| {
                        if let Some(wave) = &wave {
                            draw::paint_silhouette(b, wave, played, on, off, window)
                        }
                    },
                );
                let shape = div()
                    .w(px((across * 0.17).min(190.0)))
                    .h(px(30.0))
                    .flex_none()
                    .child(shape.size_full());
                // Its end would be under the buttons.
                row.child(match movable {
                    true => shape.group_hover("row", |shape| shape.invisible()),
                    false => shape,
                })
            })
            .children(last.map(|last| {
                div()
                    .min_w(px(44.0))
                    .flex_none()
                    .text_right()
                    .text_size(px(15.0))
                    .child(last)
            }))
            .when(!tools.is_empty(), |row| {
                row.child(
                    div()
                        .absolute()
                        .right(px(8.0))
                        .top(px((tall - 40.0) / 2.0))
                        .p(px(2.0))
                        .flex()
                        .rounded_full()
                        .bg(sky)
                        .invisible()
                        .group_hover("row", |tools| tools.visible())
                        .children(tools),
                )
            })
            .into_any_element()
    }

    /// The name of the rows under it.
    fn heading(
        &self,
        i: usize,
        title: SharedString,
        opens: bool,
        text: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(i)
            .flex()
            .items_end()
            .justify_between()
            .gap_4()
            .w_full()
            .h(px(ROW))
            .px_4()
            .pb(px(6.0))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .titled(&title)
                    .text_size(px(19.0))
                    .line_height(px(28.0))
                    .child(title.clone()),
            )
            .when(opens, |row| {
                row.child(
                    div()
                        .id("all")
                        .role(Role::Button)
                        .aria_label(format!("{}: {title}", tr("View All")))
                        .flex_none()
                        .px_3()
                        .mr(px(-12.0))
                        .rounded_full()
                        .cursor_pointer()
                        .hover(|d| d.bg(text.opacity(0.08)))
                        .text_size(px(15.0))
                        .line_height(px(28.0))
                        .font_weight(FontWeight::BOLD)
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.pressed(i, window, cx)),
                        )
                        .child(tr("View All")),
                )
            })
            .into_any_element()
    }

    // ---- The page's own name -----------------------------------------------------------

    /// What the page is about: its name, which opens the other lists, or what is searched.
    fn name(&mut self, size: f32, cx: &mut Context<Self>) -> AnyElement {
        let text = self.shown.inks.text.color();
        let Door {
            to,
            title,
            more,
            picture,
        } = self.page.door.clone();
        if self.page.typed().is_some() {
            let all = self.page.all.as_ref().map(Vec::len);
            let found = all.filter(|_| to != List::Search).map(|all| {
                let words = tr("{shown} of {count}")
                    .replace("{shown}", &self.page.rows.len().to_string())
                    .replace("{count}", &all.to_string());
                div()
                    .text_size(px(15.0))
                    .line_height(px(20.0))
                    .opacity(0.85)
                    .child(words)
            });
            return div()
                .font_family(DISPLAY)
                .text_size(px(size.min(28.0)))
                .line_height(px(size.min(28.0) * 1.4))
                .child(self.field.clone())
                .child(
                    canvas(
                        |_, _, _| {},
                        move |b, _, window, _| draw::paint_underline(b, text, window),
                    )
                    .w_full()
                    .h(px(10.0)),
                )
                .children(found.map(|found| found.font_family(crate::views::TEXT)))
                .into_any_element();
        }
        // A long name gets smaller letters and another line instead of losing its end.
        let room = (self.across() - 260.0) / size;
        let (size, lines) = match title.chars().count() as f32 {
            n if n * 0.7 > room => (size * 0.72, 2),
            _ => (size, 1),
        };
        let about = matches!(
            to,
            List::Album(_)
                | List::Artist(_)
                | List::Mix(_)
                | List::TrackRadio(_)
                | List::ArtistRadio(_)
        );
        let listed = matches!(
            to,
            List::Album(_)
                | List::Playlist(_)
                | List::Favourites
                | List::Queue
                | List::Mix(_)
                | List::TrackRadio(_)
                | List::ArtistRadio(_)
        );
        let detail = |words: SharedString| {
            div()
                .truncate()
                .text_size(px(15.0))
                .line_height(px(20.0))
                .opacity(0.85)
                .child(words)
        };
        // The menu beside the list says the same.
        let opens = to != List::Collection && !roomy(self.shown.w);
        let sign = picture.filter(|_| about || matches!(to, List::Playlist(_)));
        let sign = sign.map(|picture| {
            self.fetch_picture(picture.clone(), cx);
            self.worn(Some(picture), matches!(to, List::Artist(_)), 64.0)
        });
        let mut words = Vec::new();
        if about && !more.is_empty() {
            words.push(more.to_string());
        }
        if listed && (self.page.songs > 0 || !about) && (!about || roomy(self.shown.w)) {
            let songs = tracks(self.page.songs);
            words.push(tracks_and_time(&songs, self.page.minutes).to_string());
        }
        div()
            .id("list")
            .rounded_sm()
            .when(opens, |name| {
                name.role(Role::Button)
                    .aria_label(format!("{title}, {}", tr("Collection")))
                    .cursor_pointer()
                    .hover(|d| d.bg(text.opacity(0.08)))
                    .on_click(
                        cx.listener(|this, _, window, cx| {
                            this.open(Door::collection(), window, cx)
                        }),
                    )
            })
            .flex()
            .items_center()
            .gap_3()
            .children(sign)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .titled(&title)
                            .text_size(px(size))
                            .line_height(gpui::relative(1.24))
                            .line_clamp(lines)
                            .text_ellipsis()
                            .child(title),
                    )
                    .when(!words.is_empty(), |name| {
                        name.child(detail(words.join(", ").into()))
                    }),
            )
            .when(opens, |name| {
                name.child(
                    canvas(
                        |_, _, _| {},
                        move |b, _, window, _| draw::paint_chevron(b, text, window),
                    )
                    .size(px(18.0))
                    .flex_none(),
                )
            })
            .into_any_element()
    }

    fn back_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let text = self.shown.inks.text.color();
        (!self.past.is_empty()).then(|| {
            icon_button(tr("Back"), Icon::Back, 40.0, text)
                .on_click(cx.listener(|this, _, window, cx| this.back(window, cx)))
                .into_any_element()
        })
    }

    fn buttons(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let text = self.shown.inks.text.color();
        let to = &self.page.door.to;
        let mut all = Vec::new();
        let plays = matches!(
            to,
            List::Album(_)
                | List::Artist(_)
                | List::Playlist(_)
                | List::Favourites
                | List::Mix(_)
                | List::TrackRadio(_)
                | List::ArtistRadio(_)
        );
        if plays && self.page.songs > 0 {
            all.push(
                icon_button(tr("Play"), Icon::Play, 40.0, text)
                    .on_click(cx.listener(|this, _, _, cx| this.play(false, cx)))
                    .into_any_element(),
            );
            if self.across() > 480.0 {
                all.push(
                    icon_button(tr("Shuffle"), Icon::Shuffle(false), 40.0, text)
                        .on_click(cx.listener(|this, _, _, cx| this.play(true, cx)))
                        .into_any_element(),
                );
            }
        }
        if !Sort::of(to).is_empty() {
            let filtering = self.page.order.filter.is_some();
            let (name, icon) = match filtering {
                true => (tr("Close"), Icon::Cross),
                false => (filter_hint(to), Icon::Search),
            };
            all.push(
                icon_button(name, icon, 40.0, text)
                    .on_click(cx.listener(|this, _, window, cx| this.filter(window, cx)))
                    .into_any_element(),
            );
            let sort = cx.listener(|_, e: &gpui::ClickEvent, _, cx| {
                cx.emit(Ask::Panel(Topic::Sort, Some(e.position())))
            });
            all.push(
                icon_button(tr("Sort"), Icon::Sort, 40.0, text)
                    .on_click(sort)
                    .into_any_element(),
            );
        }
        let Some(swell) = &self.swell else {
            return all;
        };
        let more =
            icon_button(tr("More Options"), Icon::More, 40.0, text)
                .on_click(cx.listener(|this, e: &gpui::ClickEvent, _, cx| {
                    this.menu_of_page(e.position(), cx)
                }))
                .into_any_element();
        let Some(item) = to.item() else {
            if self.page.songs > 0 && *to == List::Favourites {
                all.push(more);
            }
            return all;
        };
        // One's own playlists are always in the collection.
        let own = self.own().is_some()
            || matches!(&item, library::Item::Playlist(id)
            if swell.library.own_playlists().iter().any(|p| p.uuid == *id));
        if swell.library.is_loaded() && !own {
            let liked = swell.is_liked(&item);
            let name = match (&item, liked) {
                (library::Item::Artist(_), false) => tr("Follow"),
                (library::Item::Artist(_), true) => tr("Unfollow"),
                (_, false) => tr("Add to Favourites"),
                (_, true) => tr("Remove from Favourites"),
            };
            let swell = swell.clone();
            all.push(
                icon_button(name, Icon::Heart(liked), 40.0, text)
                    .on_click(move |_, _, _| swell.like(item.clone()))
                    .into_any_element(),
            );
        }
        all.push(more);
        all
    }
}

/// What stands for a page without a picture.
pub fn icon_of(to: &List) -> Option<Icon> {
    Some(match to {
        List::Home => Icon::Home,
        List::Explore | List::Page(_) => Icon::Compass,
        List::History => Icon::Clock,
        List::Queue => Icon::Queue,
        List::Albums => Icon::Disc,
        List::Artists => Icon::Person,
        List::Mixes | List::Mix(_) => Icon::Waves,
        List::Favourites => Icon::Heart(true),
        _ => return None,
    })
}

fn tracks_and_time(tracks: &str, minutes: u32) -> SharedString {
    match minutes {
        m if m >= 60 => format!("{tracks}, {} h {} min", m / 60, m % 60).into(),
        m => format!("{tracks}, {m} min").into(),
    }
}

impl Render for Songs {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Shown {
            w, room, presence, ..
        } = self.shown;
        let (left, top) = (self.left(), if self.pinned { 60.0 } else { 158.0 });
        let rows = cx.processor(|this: &mut Self, rows: Range<usize>, _, cx| {
            this.look(rows.clone(), cx);
            rows.map(|i| this.row(i, cx)).collect::<Vec<_>>()
        });
        let quiet = self.page.quiet();
        let (ink, held) = (self.shown.inks.text.color(), cx.has_active_drag());
        let gap = (self.gap.filter(|_| held)).map(|gap| self.scrolled() + gap as f32 * self.tall());
        let list = div()
            .id("list-of-songs")
            .role(Role::List)
            .on_drag_move(
                cx.listener(|this, e: &gpui::DragMoveEvent<Carried>, _, cx| {
                    if e.bounds.contains(&e.event.position) {
                        let y = (e.event.position.y - e.bounds.top()).as_f32();
                        let (page, h) = (e.drag(cx).page(), e.bounds.size.height.as_f32());
                        this.carry(page, y, h, cx);
                    } else if this.gap.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_drop(cx.listener(|this, carried: &Carried, _, cx| {
                this.dropped(carried, cx);
            }))
            .child(
                uniform_list("songs", self.page.rows.len(), rows)
                    .track_scroll(&self.page.scroll)
                    .size_full(),
            )
            .children(gap.map(|y| {
                at(16.0, y - 5.0).right(px(16.0)).h(px(10.0)).child(
                    canvas(
                        |_, _, _| {},
                        move |b, _, window, _| draw::paint_underline(b, ink, window),
                    )
                    .size_full(),
                )
            }));
        if self.pinned {
            return self.card(list, quiet, cx);
        }
        let (back, buttons) = (self.back_button(cx), self.buttons(cx));
        let end = w - room + SIDE;
        div()
            .size_full()
            .opacity(presence)
            .child(
                list.absolute()
                    .left(px(left))
                    .top(px(top))
                    .right(px(end - 16.0))
                    .bottom(px(BAND + 98.0)),
            )
            .children(quiet.map(|words| {
                at(left + 16.0, top + 16.0)
                    .right(px(end))
                    .text_size(px(17.0))
                    .child(words)
            }))
            .child(
                at(left + 8.0, 84.0)
                    .right(px(end - 8.0))
                    .h(px(70.0))
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(back)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px_2()
                            .child(self.name(if roomy(w) { 30.0 } else { 24.0 }, cx)),
                    )
                    .children(buttons),
            )
            .into_any_element()
    }
}

impl Songs {
    /// The queue: what plays, what comes next, and where it all comes from.
    fn card(
        &self,
        list: gpui::Stateful<gpui::Div>,
        quiet: Option<SharedString>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Shown {
            w, presence, inks, ..
        } = self.shown.clone();
        let text = inks.text.color();
        let source = (self.swell.as_ref())
            .and_then(|swell| swell.playback.source())
            .map(|source| tr("Playing from {source}").replace("{source}", &source.title));
        let clears = self.page.rows.len() > 1;
        let marea = self.marea.clone();
        at(0.0, 84.0)
            .left_auto()
            .right(px(24.0))
            .w(px(ASIDE.min(w - 32.0)))
            .when(w < ASIDE + 48.0, |card| card.right(px(16.0)))
            .bottom(px(BAND + 92.0))
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_lg()
            .shadow_lg()
            .occlude()
            // The wheel is not for the lyrics behind it.
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .opacity(presence)
            .bg(inks.sky.color())
            .text_color(text)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .pl_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .titled(tr("Queue"))
                                    .text_size(px(20.0))
                                    .line_height(px(26.0))
                                    .child(tr("Queue")),
                            )
                            .children(source.map(|source| {
                                div()
                                    .truncate()
                                    .text_size(px(13.0))
                                    .line_height(px(18.0))
                                    .opacity(0.85)
                                    .child(source)
                            })),
                    )
                    .when(clears, |head| {
                        head.child(
                            icon_button(tr("Clear Queue"), Icon::Bin, 36.0, text)
                                .on_click(cx.listener(|this, _, _, _| this.clear_queue())),
                        )
                    })
                    .child(icon_button(tr("Close"), Icon::Cross, 36.0, text).on_click(
                        move |_, window, cx| {
                            let _ = marea.update(cx, |m, cx| m.queue(window, cx));
                        },
                    )),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list.size_full())
                    .children(quiet.map(|words| at(8.0, 8.0).text_size(px(15.0)).child(words))),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(to: List) -> Page {
        let song = |id| {
            Row::Song(Song::new(TrackInfo {
                id,
                ..Default::default()
            }))
        };
        let mut page = Page::new(1, Door::new(to, "Mar"));
        let heading = || Row::Heading("x".into(), None);
        page.rows = vec![heading(), song(1), heading(), song(2), song(3), heading()];
        page
    }

    #[test]
    fn a_song_goes_on_with_the_ones_beside_it() {
        let played = |to, i| {
            let (songs, from) = page(to).songs_from(i);
            (songs.iter().map(|s| s.id).collect::<Vec<_>>(), from)
        };
        // The discs of an album follow each other.
        assert_eq!(played(List::Album(1), 4), (vec![1, 2, 3], 2));
        // What a search or an artist's page puts under another name does not.
        assert_eq!(played(List::Search, 1), (vec![1], 0));
        assert_eq!(played(List::Artist(1), 4), (vec![2, 3], 1));
    }
}

//! Changes to the queue and to the user's own playlists. They are shown at once; a playlist's
//! are then sent to TIDAL one at a time, in order, and taken back if it refuses them.

use gpui::{Context, Entity, Pixels, Point, Render, Task, Window, div, prelude::*, px};
use std::{cell::Cell, rc::Rc, sync::Arc, time::Duration};

use super::{Page, Songs};
use crate::{
    i18n::tr,
    lists::{Door, List, Row},
    model::TrackInfo,
    player::Offer,
    playlist_data::{self as data, EditQueue, Next, Queued, Request, Slots, Update},
    runtime,
    song::Song,
    tidal::models::Playlist,
    views,
};

/// How long others' playlists are shown as they were without asking.
const OTHERS_FRESH: Duration = Duration::from_secs(30 * 60);
/// A playlist that keeps changing while it loads is shown as it comes after this many tries.
const RELOADS: u32 = 3;
/// A song held this close to an end of the list makes it scroll.
const EDGE: f32 = 54.0;

/// A change already made on screen. Places are those of the songs shown; items also count what
/// is not shown, the videos.
#[derive(Clone)]
pub(super) enum Edit {
    Remove {
        place: usize,
        item: usize,
        song: Arc<Song>,
        /// It was taken back, so there is nothing to undo.
        void: Rc<Cell<bool>>,
    },
    /// Undoes a removal.
    Restore {
        place: usize,
        item: usize,
        last: usize,
        song: Arc<Song>,
    },
    Move {
        from: usize,
        to: usize,
        items: (usize, usize),
    },
}

impl Queued for Edit {
    fn request(&self) -> Request {
        match self {
            Self::Remove { item, .. } => Request::Remove { item: *item },
            Self::Restore {
                item, last, song, ..
            } => Request::Restore {
                track: song.id,
                appended_at: *last,
                to: *item,
            },
            Self::Move { items, .. } => Request::Move {
                from: items.0,
                to: items.1,
            },
        }
    }
}

impl Edit {
    fn failed(&self) -> &'static str {
        match self {
            Self::Remove { .. } => tr("Couldn't remove the track"),
            Self::Restore { .. } => tr("Couldn't put the track back"),
            Self::Move { .. } => tr("Couldn't move the track"),
        }
    }
}

/// A playlist as it is shown, wherever it is open. It stays until its changes are through.
#[derive(Default)]
pub(super) struct Draft {
    about: Option<Playlist>,
    pub songs: Vec<Arc<Song>>,
    /// Where the songs are among the playlist's items.
    slots: Slots,
    total: usize,
    edits: EditQueue<Edit>,
    loading: bool,
    failed: bool,
    /// A change, or what follows a run of them, is on its way.
    busy: bool,
    edited: bool,
    /// What is shown is not what TIDAL has: it has to be loaded again.
    lost: bool,
    /// The user knows that a change was lost.
    told: bool,
    /// The library has listed it, so once it does not, it is gone.
    listed: bool,
    reloads: u32,
    task: Option<Task<()>>,
}

impl Draft {
    fn remove(&mut self, place: usize) -> Option<Edit> {
        if place >= self.songs.len() {
            return None;
        }
        let item = self.slots.remove(place)?;
        self.total = self.total.saturating_sub(1);
        Some(Edit::Remove {
            place,
            item,
            song: self.songs.remove(place),
            void: Rc::default(),
        })
    }

    fn restore(&mut self, place: usize, song: Arc<Song>) -> Edit {
        let place = place.min(self.songs.len());
        let item = self.slots.insert(place);
        self.songs.insert(place, song.clone());
        self.total += 1;
        Edit::Restore {
            place,
            item,
            last: self.total - 1,
            song,
        }
    }

    fn shift(&mut self, from: usize, to: usize) -> Option<Edit> {
        if from == to || from.max(to) >= self.songs.len() {
            return None;
        }
        let items = self.slots.move_track(from, to)?;
        let song = self.songs.remove(from);
        self.songs.insert(to, song);
        Some(Edit::Move { from, to, items })
    }

    /// Takes back changes that will not reach TIDAL, which come newest first.
    fn take_back(&mut self, edits: Vec<Edit>) {
        for edit in edits {
            match edit {
                Edit::Remove {
                    place,
                    item,
                    song,
                    void,
                } => {
                    void.set(true);
                    self.slots.insert_at(item);
                    self.songs.insert(place.min(self.songs.len()), song);
                    self.total += 1;
                }
                Edit::Restore { place, item, .. } => {
                    self.slots.remove_at(item);
                    if place < self.songs.len() {
                        self.songs.remove(place);
                    }
                    self.total = self.total.saturating_sub(1);
                }
                Edit::Move { from, to, .. } => {
                    self.slots.move_track(to, from);
                    let song = self.songs.remove(to);
                    self.songs.insert(from, song);
                }
            }
        }
    }

    /// The changes not sent yet are lost, because the list is about to be another. Whether there
    /// were any.
    fn drop_edits(&mut self) -> bool {
        let edits = self.edits.invalidate();
        let any = !edits.is_empty();
        self.take_back(edits);
        any
    }

    fn settled(&self) -> bool {
        !self.busy && self.edits.is_idle()
    }

    /// Whether the library knows of another version than the one shown.
    fn differs(&self, listed: &Playlist) -> bool {
        self.about.as_ref().is_some_and(|mine| {
            listed.last_updated != mine.last_updated
                || listed.number_of_tracks != mine.number_of_tracks
                || listed.title != mine.title
                || listed.description != mine.description
                || listed.public_playlist != mine.public_playlist
        })
    }
}

/// A song being dragged to another place of the list.
pub struct Carried {
    page: u64,
    from: usize,
    pub song: Arc<Song>,
    ink: gpui::Hsla,
    ground: gpui::Hsla,
}

impl Carried {
    pub(super) fn page(&self) -> u64 {
        self.page
    }
}

/// What follows the pointer.
struct Ghost {
    words: gpui::SharedString,
    ink: gpui::Hsla,
    ground: gpui::Hsla,
    at: Point<Pixels>,
}

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .pl(self.at.x + px(14.0))
            .pt(self.at.y - px(16.0))
            .child(
                div()
                    .max_w(px(320.0))
                    .truncate()
                    .px_4()
                    .py_1()
                    .rounded_full()
                    .bg(self.ground)
                    .text_color(self.ink)
                    .font_family(views::DISPLAY)
                    .text_size(px(15.0))
                    .child(self.words.clone()),
            )
    }
}

/// Where a song that was in row `from` ends up when it is dropped between rows.
fn landing(from: usize, gap: usize) -> usize {
    if gap > from { gap - 1 } else { gap }
}

/// The row nearest to `near` that shows the song: the list may have moved since it was pointed at.
fn nearest(rows: &[Row], near: usize, song: u64) -> Option<usize> {
    let shows = |(_, row): &(usize, &Row)| row.song().is_some_and(|s| s.id == song);
    rows.iter()
        .enumerate()
        .filter(shows)
        .map(|(i, _)| i)
        .min_by_key(|i| i.abs_diff(near))
}

impl Songs {
    // ---- Any list whose order is the user's -----------------------------------------

    /// The user's own playlist that the page shows.
    pub fn own(&self) -> Option<Playlist> {
        let List::Playlist(id) = &self.page.door.to else {
            return None;
        };
        let about = self.drafts.get(id)?.about.as_ref()?;
        let own = self.swell.as_ref()?.library.is_own_playlist(about);
        own.then(|| about.clone())
    }

    /// The rows that can be moved and taken away.
    pub(super) fn movable(&self) -> std::ops::Range<usize> {
        let all = self.page.rows.len();
        match self.page.door.to {
            // What plays now stays where it is.
            List::Queue => 1.min(all)..all,
            List::Playlist(_) if self.own().is_some() => 0..all,
            _ => 0..0,
        }
    }

    pub fn remove(&mut self, near: usize, song: u64, cx: &mut Context<Self>) {
        let (Some(at), Some(swell)) = (nearest(&self.page.rows, near, song), self.swell.clone())
        else {
            return;
        };
        if !self.movable().contains(&at) {
            return;
        }
        let List::Playlist(id) = self.page.door.to.clone() else {
            let mut upcoming = swell.playback.upcoming();
            if at > upcoming.len() {
                return;
            }
            let after = upcoming.len() - at;
            let gone = upcoming.swap_remove(at - 1);
            swell.ask(|p| p.remove(at - 1));
            let undo = move |songs: &mut Self, _: &mut Context<Self>| {
                let Some(swell) = &songs.swell else { return };
                // The queue may have moved on: its place is told by what follows it.
                let place = swell.playback.upcoming().len().saturating_sub(after);
                swell.ask(|p| {
                    p.play_next(vec![gone]);
                    p.move_item(0, place);
                });
            };
            return swell.offer(removed_from(tr("Queue")), Offer::Undo(Box::new(undo)));
        };
        if !self.can_edit(&id, cx) {
            return;
        }
        let Some(draft) = self.drafts.get_mut(&id) else {
            return;
        };
        let title = draft.about.as_ref().map_or("", |p| &p.title).to_owned();
        let Some(edit) = draft.remove(at) else { return };
        let Edit::Remove { void, song, .. } = &edit else {
            return;
        };
        let (void, song, list) = (void.clone(), song.clone(), id.clone());
        let undo = move |songs: &mut Self, cx: &mut Context<Self>| {
            if !void.replace(true) && songs.can_edit(&list, cx) {
                let Some(draft) = songs.drafts.get_mut(&list) else {
                    return;
                };
                let edit = draft.restore(at, song);
                songs.push(&list, edit, cx);
            }
        };
        self.push(&id, edit, cx);
        swell.offer(removed_from(&title), Offer::Undo(Box::new(undo)));
    }

    /// Moves a row so that it ends up at `to`.
    pub fn move_row(&mut self, near: usize, song: u64, to: usize, cx: &mut Context<Self>) {
        let movable = self.movable();
        let Some(from) = nearest(&self.page.rows, near, song) else {
            return;
        };
        if from == to || !movable.contains(&from) || !movable.contains(&to) {
            return;
        }
        let List::Playlist(id) = self.page.door.to.clone() else {
            if let Some(swell) = &self.swell {
                swell.ask(|p| p.move_item(from - 1, to - 1));
            }
            return;
        };
        if self.can_edit(&id, cx)
            && let Some(edit) = self.drafts.get_mut(&id).and_then(|d| d.shift(from, to))
        {
            self.push(&id, edit, cx);
        }
    }

    pub(super) fn clear_queue(&mut self) {
        let Some(swell) = &self.swell else { return };
        let before = swell.playback.snapshot_queue();
        swell.ask(|p| p.clear_upcoming());
        let undo = move |songs: &mut Self, _: &mut Context<Self>| {
            if let Some(swell) = &songs.swell {
                swell.ask(|p| p.restore_queue(before));
            }
        };
        swell.offer(tr("Queue cleared").to_owned(), Offer::Undo(Box::new(undo)));
    }

    // ---- Dragging ---------------------------------------------------------------------

    pub(super) fn carried(&self, i: usize, song: &Arc<Song>) -> Carried {
        Carried {
            page: self.page.id,
            from: i,
            song: song.clone(),
            ink: self.shown.inks.foam.color(),
            ground: self.shown.inks.front.color(),
        }
    }

    pub(super) fn ghost(
        carried: &Carried,
        at: Point<Pixels>,
        _: &mut Window,
        cx: &mut gpui::App,
    ) -> Entity<impl Render + use<>> {
        let (words, ink, ground) = (carried.song.title.clone(), carried.ink, carried.ground);
        cx.new(|_| Ghost {
            words,
            ink,
            ground,
            at,
        })
    }

    /// The song is held somewhere else, `y` under the top of a list that is `h` high.
    pub(super) fn carry(&mut self, page: u64, y: f32, h: f32, cx: &mut Context<Self>) {
        self.guest = page != self.page.id;
        self.held = (y, h);
        self.point_at_gap(cx);
        if self.pull() != 0.0 && self.pulling.is_none() {
            self.pulling = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(16))
                        .await;
                    let goes_on = this.update(cx, |this, cx| {
                        let pull = this.pull();
                        if pull == 0.0 || !cx.has_active_drag() {
                            this.pulling = None;
                            return false;
                        }
                        let handle = this.page.scroll.0.borrow().base_handle.clone();
                        let (at, most) = (handle.offset(), handle.max_offset().y.abs());
                        let y = (at.y + px(pull)).clamp(-most, px(0.0));
                        handle.set_offset(gpui::point(at.x, y));
                        this.point_at_gap(cx);
                        cx.notify();
                        true
                    });
                    if !matches!(goes_on, Ok(true)) {
                        return;
                    }
                }
            }));
        }
    }

    /// How far the list scrolls at each step while a song is held near one of its ends.
    fn pull(&self) -> f32 {
        let (y, h) = self.held;
        let edge = EDGE.min(h / 4.0);
        let over = if y < edge {
            edge - y
        } else if y > h - edge {
            h - edge - y
        } else {
            0.0
        };
        over.clamp(-EDGE, EDGE) * 0.3
    }

    fn point_at_gap(&mut self, cx: &mut Context<Self>) {
        let movable = self.movable();
        let scrolled = self.scrolled();
        let gap = ((self.held.0 - scrolled) / self.tall()).round().max(0.0) as usize;
        // Songs of other lists only find a place in the queue.
        let mine = self.guest || !movable.is_empty();
        let gap = mine.then(|| gap.clamp(movable.start, movable.end));
        if self.gap != gap {
            self.gap = gap;
            cx.notify();
        }
    }

    /// Where the first row is, from the top of the list: under zero once it is scrolled.
    pub(super) fn scrolled(&self) -> f32 {
        let state = self.page.scroll.0.borrow();
        state.base_handle.offset().y.as_f32()
    }

    pub(super) fn dropped(&mut self, carried: &Carried, cx: &mut Context<Self>) {
        let gap = self.gap.take();
        cx.notify();
        if let Some(gap) = gap.filter(|_| carried.page == self.page.id) {
            // Where it is now, which is what the gap is relative to.
            let Some(from) = nearest(&self.page.rows, carried.from, carried.song.id) else {
                return;
            };
            self.move_row(from, carried.song.id, landing(from, gap), cx);
        } else if let Some(swell) = self.swell.as_ref().filter(|_| self.pinned) {
            let last = swell.playback.upcoming().len();
            let place = gap.map_or(last, |gap| gap.saturating_sub(1)).min(last);
            let song = carried.song.info.clone();
            swell.ask(|p| {
                p.play_next(vec![song]);
                p.move_item(0, place);
            });
        }
    }

    // ---- Playlists ----------------------------------------------------------------------

    fn shows(page: &Page, id: &str) -> bool {
        matches!(&page.door.to, List::Playlist(shown) if shown == id)
    }

    /// Opens a playlist's page. If it is still being changed, that is what it shows.
    pub(super) fn open_playlist(&mut self, id: String, cx: &mut Context<Self>) {
        if self.drafts.get(&id).is_none_or(Draft::settled) {
            self.load(&id, cx);
        } else {
            self.show_draft(&id, cx);
        }
    }

    fn load(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(swell) = self.swell.clone() else {
            return;
        };
        let listed = swell.library.own_playlists().iter().any(|p| p.uuid == id);
        let draft = self.drafts.entry(id.to_owned()).or_default();
        let own = (draft.about.as_ref()).is_some_and(|p| swell.library.is_own_playlist(p));
        if draft.drop_edits() {
            Self::tell_lost(draft, &swell);
        }
        draft.loading = true;
        draft.failed = false;
        let fresh = if own || listed {
            Duration::ZERO
        } else {
            OTHERS_FRESH
        };
        let mut updates = data::load(&swell.api, id.to_owned(), fresh);
        let list = id.to_owned();
        draft.task = Some(cx.spawn(async move |this, cx| {
            while let Some(update) = updates.recv().await {
                if this
                    .update(cx, |this, cx| this.arrived_at(&list, update, cx))
                    .is_err()
                {
                    return;
                }
            }
        }));
        self.show_draft(id, cx);
    }

    fn arrived_at(&mut self, id: &str, update: Update, cx: &mut Context<Self>) {
        let (Some(draft), Some(swell)) = (self.drafts.get_mut(id), self.swell.clone()) else {
            return;
        };
        let mut again = false;
        match update {
            Update::Details(about) => draft.about = Some(*about),
            Update::Version(etag) => draft.edits.set_version(etag),
            Update::Items {
                chunk,
                total,
                reset,
            } => {
                if reset {
                    if draft.drop_edits() {
                        Self::tell_lost(draft, &swell);
                    }
                    draft.slots.clear();
                    draft.songs.clear();
                }
                draft.edits.extend(&chunk);
                draft.slots.extend(&chunk.slots);
                draft.songs.extend(chunk.tracks.into_iter().map(Song::new));
                draft.total = total;
            }
            Update::Changed => {
                draft.loading = false;
                again = draft.reloads < RELOADS;
                draft.reloads += 1;
                if !again {
                    // A mix of versions, which cannot be changed.
                    draft.drop_edits();
                }
            }
            Update::Done => {
                draft.loading = false;
                draft.reloads = 0;
            }
            Update::Failed(err) => {
                draft.loading = false;
                draft.failed = draft.songs.is_empty();
                swell.problem(tr("Couldn't load the playlist"), &err);
            }
        }
        if again {
            return self.load(id, cx);
        }
        let done = !draft.loading;
        self.show_draft(id, cx);
        if done {
            self.pump(id, cx);
        }
    }

    /// Puts what a playlist has become on the pages that show it.
    fn show_draft(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(draft) = self.drafts.get(id) else {
            return;
        };
        for page in std::iter::once(&mut self.page).chain(&mut self.past) {
            if Self::shows(page, id) {
                page.rows = draft.songs.iter().cloned().map(Row::Song).collect();
                page.loading = draft.loading;
                page.failed = draft.failed;
                if let Some(about) = &draft.about {
                    page.door = about.into();
                }
                page.count();
            }
        }
        cx.notify();
    }

    /// Forgets the playlists that nobody looks at, unless something of theirs is still to be sent.
    pub(super) fn tidy(&mut self) {
        let pages = std::iter::once(&self.page).chain(&self.past);
        let shown: Vec<_> = pages
            .filter_map(|page| match &page.door.to {
                List::Playlist(id) => Some(id.clone()),
                _ => None,
            })
            .collect();
        self.drafts
            .retain(|id, draft| shown.contains(id) || !draft.settled());
    }

    /// Whether a playlist can be changed now: which version is shown must be known. If not, it
    /// says so and finds out.
    fn can_edit(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(draft) = self.drafts.get(id) else {
            return false;
        };
        if draft.edits.can_edit() {
            return true;
        }
        let idle = !draft.loading && draft.settled();
        if let Some(swell) = &self.swell {
            swell.say(tr(
                "The playlist isn't up to date yet; try again in a moment",
            ));
        }
        if idle {
            self.load(id, cx);
        }
        false
    }

    fn push(&mut self, id: &str, edit: Edit, cx: &mut Context<Self>) {
        if let Some(draft) = self.drafts.get_mut(id)
            && let Err(edit) = draft.edits.push(edit)
        {
            draft.take_back(vec![edit]);
        }
        self.show_draft(id, cx);
        self.pump(id, cx);
    }

    fn tell_lost(draft: &mut Draft, swell: &crate::player::Swell) {
        if !std::mem::replace(&mut draft.told, true) {
            swell.say(tr("The playlist changed; your last edit was not applied"));
        }
    }

    /// Sends the next change, unless one is on its way or the list is still loading: places are
    /// those of the version that is being loaded.
    fn pump(&mut self, id: &str, cx: &mut Context<Self>) {
        let (Some(draft), Some(swell)) = (self.drafts.get_mut(id), self.swell.clone()) else {
            return;
        };
        if draft.busy || draft.loading {
            return;
        }
        if swell.api.is_signed_out() {
            draft.drop_edits();
            return self.show_draft(id, cx);
        }
        match draft.edits.next() {
            Next::Busy => {}
            Next::Idle => self.run_done(id, cx),
            Next::Lost(edits) => {
                draft.take_back(edits);
                Self::tell_lost(draft, &swell);
                draft.lost = true;
                self.show_draft(id, cx);
                self.run_done(id, cx);
            }
            Next::Send { edit, etag, base } => {
                draft.busy = true;
                let (request, list) = (edit.request(), id.to_owned());
                let api = swell.api.clone();
                cx.spawn(async move |this, cx| {
                    let to = list.clone();
                    let sent = runtime::spawn(async move {
                        data::send(&api, &to, &request, &etag, base.as_ref()).await
                    })
                    .await;
                    let _ = this.update(cx, |this, cx| this.sent(&list, edit, sent, cx));
                })
                .detach();
            }
        }
    }

    /// TIDAL answered a change with the version after it, or refused it.
    fn sent(
        &mut self,
        id: &str,
        edit: Edit,
        answer: anyhow::Result<Option<String>>,
        cx: &mut Context<Self>,
    ) {
        let (Some(draft), Some(swell)) = (self.drafts.get_mut(id), self.swell.clone()) else {
            return;
        };
        draft.busy = false;
        match answer {
            Ok(etag) => {
                draft.edited = true;
                if !draft.edits.applied(etag) || !draft.edits.can_edit() {
                    draft.lost = true;
                }
            }
            Err(err) => {
                // Those that came after it took it for granted. If the list was replaced
                // meanwhile, it shows what TIDAL has.
                if let Some(mut edits) = draft.edits.failed() {
                    edits.push(edit.clone());
                    draft.take_back(edits);
                } else if let Edit::Remove { void, .. } = &edit {
                    void.set(true);
                }
                if data::is_changed(&err) {
                    draft.lost = true;
                    Self::tell_lost(draft, &swell);
                } else {
                    swell.problem(edit.failed(), &err);
                }
            }
        }
        self.show_draft(id, cx);
        self.pump(id, cx);
    }

    /// After a run of changes: what was kept of the playlist is out of date, and so is the library.
    fn run_done(&mut self, id: &str, cx: &mut Context<Self>) {
        let (Some(draft), Some(swell)) = (self.drafts.get_mut(id), self.swell.clone()) else {
            return;
        };
        draft.told = false;
        let lost = std::mem::take(&mut draft.lost);
        if !std::mem::take(&mut draft.edited) && !lost {
            return self.tidy();
        }
        draft.busy = true;
        let list = id.to_owned();
        cx.spawn(async move |this, cx| {
            let (api, to) = (swell.api.clone(), list.clone());
            let about = runtime::spawn(async move {
                data::forget(&api, &to).await;
                data::details(&api, &to).await
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(draft) = this.drafts.get_mut(&list) {
                    draft.busy = false;
                    if let Ok(about) = about {
                        draft.about = Some(about);
                    }
                }
                swell.refresh_playlists();
                if lost {
                    this.load(&list, cx);
                } else {
                    this.show_draft(&list, cx);
                    this.pump(&list, cx);
                }
            });
        })
        .detach();
    }

    /// The library has another idea of the playlists: they were changed elsewhere, or deleted.
    pub fn library_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh(cx);
        let Some(swell) = self.swell.clone() else {
            return;
        };
        let all = swell.library.playlists();
        let (mut changed, mut gone) = (Vec::new(), Vec::new());
        for (id, draft) in &mut self.drafts {
            let own = (draft.about.as_ref()).is_some_and(|p| swell.library.is_own_playlist(p));
            match all.iter().find(|p| p.uuid == *id) {
                Some(listed) => {
                    draft.listed = true;
                    if own && draft.settled() && !draft.loading && draft.differs(listed) {
                        changed.push(id.clone());
                    }
                }
                None if own && draft.listed => gone.push(id.clone()),
                None => {}
            }
        }
        for id in changed {
            self.load(&id, cx);
        }
        for id in gone {
            self.leave(&id, window, cx);
        }
    }

    /// There is no such playlist any more.
    fn leave(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.past.retain(|page| !Self::shows(page, id));
        self.past.dedup_by(|a, b| a.door.to == b.door.to);
        if Self::shows(&self.page, id) {
            if self.past.is_empty() {
                self.pages += 1;
                self.page = Page::new(self.pages, Door::collection());
                self.refresh(cx);
                cx.notify();
            } else {
                self.turn_back(cx);
                if self.shown.presence > 0.0 {
                    self.arrived(window, cx);
                }
            }
        }
        self.drafts.remove(id);
    }
}

fn removed_from(title: &str) -> String {
    tr("Removed from “{title}”").replace("{title}", title)
}

/// The songs a page shows, for whoever wants them all.
pub(super) fn songs_of(rows: &[Row]) -> Vec<TrackInfo> {
    let info = |row: &Row| row.song().map(|s| s.info.clone());
    rows.iter().filter_map(info).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: u64) -> Arc<Song> {
        Song::new(TrackInfo {
            id,
            ..Default::default()
        })
    }

    /// Songs 1 to 4, with a video after the first.
    fn draft() -> Draft {
        let mut draft = Draft {
            songs: (1..=4).map(song).collect(),
            total: 5,
            ..Default::default()
        };
        draft.slots.extend(&[true, false, true, true, true]);
        draft
    }

    fn ids(draft: &Draft) -> Vec<u64> {
        draft.songs.iter().map(|s| s.id).collect()
    }

    #[test]
    fn changes_count_what_is_not_shown() {
        let mut d = draft();
        let edit = d.remove(1).unwrap();
        assert_eq!(edit.request(), Request::Remove { item: 2 });
        assert_eq!(ids(&d), [1, 3, 4]);
        let back = d.restore(1, song(2));
        assert_eq!(
            back.request(),
            Request::Restore {
                track: 2,
                appended_at: 4,
                to: 2
            }
        );
        let moved = d.shift(3, 0).unwrap();
        assert_eq!(moved.request(), Request::Move { from: 4, to: 0 });
        assert_eq!(ids(&d), [4, 1, 2, 3]);
        assert!(d.shift(1, 1).is_none() && d.shift(0, 4).is_none() && d.remove(4).is_none());
    }

    #[test]
    fn what_is_refused_is_taken_back() {
        let mut d = draft();
        let mut edits = vec![
            d.remove(1).unwrap(),
            d.shift(0, 2).unwrap(),
            d.restore(1, song(2)),
        ];
        let Edit::Remove { void, .. } = &edits[0] else {
            unreachable!()
        };
        let void = void.clone();
        edits.reverse();
        d.take_back(edits);
        assert_eq!((ids(&d), d.total), (vec![1, 2, 3, 4], 5));
        assert_eq!(d.slots.index_of(1), Some(2));
        assert!(void.get());
    }

    #[test]
    fn a_dropped_song_lands_between_its_neighbours() {
        // Over itself, above or below, it stays.
        assert_eq!((landing(3, 3), landing(3, 4)), (3, 3));
        assert_eq!((landing(3, 1), landing(3, 6)), (1, 5));
    }

    #[test]
    fn the_song_pointed_at_is_found_after_the_list_moves() {
        let rows: Vec<_> = [7, 8, 7, 9].map(|id| Row::Song(song(id))).into();
        assert_eq!(nearest(&rows, 3, 7), Some(2));
        assert_eq!(nearest(&rows, 0, 7), Some(0));
        assert_eq!(nearest(&rows, 1, 5), None);
    }
}

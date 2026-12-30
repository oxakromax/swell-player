//! The list of songs, and the list of lists. Only the rows in sight exist.

use gpui::{
    AnyElement, Context, FontWeight, RenderImage, Role, ScrollStrategy, SharedString, Task,
    UniformListScrollHandle, Window, canvas, div, prelude::*, px, uniform_list,
};
use lru::LruCache;
use std::{num::NonZeroUsize, ops::Range, rc::Rc, sync::Arc, time::Duration};

use crate::{
    covers::{self, Picture},
    draw,
    i18n::{tr, trn},
    lists::{self, Arrival, Entry, List},
    player::Swell,
    runtime, scene,
    sea::{self, BAND},
    song::Song,
    views::{DISPLAY, SIDE, Shown, at, clock, column_width, roomy},
    wave,
};

const ROW: f32 = 62.0;
/// Small pictures and silhouettes kept for rows out of sight.
const KEPT: NonZeroUsize = NonZeroUsize::new(300).unwrap();
/// While the list flies past, only the rows where it stops are worth fetching.
const SETTLE: Duration = Duration::from_millis(90);

type Wave = Arc<Vec<f32>>;

pub struct Songs {
    pub shown: Shown,
    /// How much of the current song's silhouette is inked, in fortieths.
    pub played: u32,
    swell: Option<Rc<Swell>>,
    list: List,
    title: SharedString,
    songs: Vec<Arc<Song>>,
    minutes: u32,
    loading: bool,
    failed: bool,
    entries: Vec<Entry>,
    /// The cover of the latest favourite, which stands for them all.
    favourite: Option<Picture>,
    /// Showing the lists rather than the songs of one.
    choosing: bool,
    /// What each row wears; nothing while it is on its way, or if there is none.
    pictures: LruCache<Picture, Option<Arc<RenderImage>>>,
    waves: LruCache<u64, Option<Wave>>,
    in_sight: Range<usize>,
    settling: Option<Task<()>>,
    fetching: Option<Task<()>>,
    scroll: UniformListScrollHandle,
}

impl Songs {
    pub fn new(shown: Shown) -> Self {
        Self {
            shown,
            played: 0,
            swell: None,
            list: List::Favourites,
            title: SharedString::default(),
            songs: Vec::new(),
            minutes: 0,
            loading: true,
            failed: false,
            entries: Vec::new(),
            favourite: None,
            choosing: false,
            pictures: LruCache::new(KEPT),
            waves: LruCache::new(KEPT),
            in_sight: 0..0,
            settling: None,
            fetching: None,
            scroll: UniformListScrollHandle::new(),
        }
    }

    pub fn connect(&mut self, swell: Rc<Swell>, cx: &mut Context<Self>) {
        self.swell = Some(swell);
        self.refresh(cx);
        self.open(List::Favourites, tr("Favourite Tracks").into(), cx);
    }

    /// The lists, or what is in the queue, changed.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(swell) = &self.swell else { return };
        let mut entries = lists::entries(swell);
        if let Some(entry) = entries.first_mut() {
            entry.picture = self.favourite.clone();
        }
        if entries != self.entries {
            self.entries = entries;
            cx.notify();
        }
        if self.list == List::Queue {
            let songs = lists::queue(swell);
            if songs != self.songs {
                self.songs = songs;
                self.changed(cx);
            }
        }
    }

    pub fn learn(&mut self, song: u64, wave: Wave, cx: &mut Context<Self>) {
        self.waves.put(song, Some(wave));
        cx.notify();
    }

    pub fn choose(&mut self, cx: &mut Context<Self>) {
        self.choosing = !self.choosing;
        self.refresh(cx);
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    pub fn open(&mut self, list: List, title: SharedString, cx: &mut Context<Self>) {
        let Some(swell) = self.swell.clone() else {
            return;
        };
        self.choosing = false;
        self.songs.clear();
        self.title = title;
        self.failed = false;
        self.loading = list != List::Queue;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        if list == List::Queue {
            self.songs = lists::queue(&swell);
        }
        let mut arrivals = list.fetch(&swell);
        self.list = list;
        self.fetching = Some(cx.spawn(async move |this, cx| {
            while let Some(arrival) = arrivals.recv().await {
                let heard = this.update(cx, |this, cx| {
                    let wrap = |songs: Vec<_>| songs.into_iter().map(Song::new);
                    match arrival {
                        Ok(Arrival::More(songs)) => this.songs.extend(wrap(songs)),
                        Ok(Arrival::All(songs)) => this.songs = wrap(songs).collect(),
                        Ok(Arrival::Done) => this.loading = false,
                        Err(err) => {
                            this.loading = false;
                            this.failed = this.songs.is_empty();
                            swell.problem(this.list.failed(), &err);
                        }
                    }
                    this.changed(cx);
                });
                if heard.is_err() {
                    return;
                }
            }
        }));
        self.changed(cx);
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        if self.list == List::Favourites
            && let Some(first) = self.songs.iter().find_map(|s| s.picture())
        {
            self.favourite = Some(first);
        }
        self.minutes = (self.songs.iter().map(|s| s.seconds).sum::<f32>() / 60.0) as u32;
        cx.notify();
    }

    /// Brings the song that plays into sight, if it is in the list.
    pub fn find(&mut self, cx: &mut Context<Self>) {
        if let Some(i) = self.songs.iter().position(|s| *s == self.shown.song)
            && !self.choosing
        {
            self.scroll.scroll_to_item(i, ScrollStrategy::Center);
            cx.notify();
        }
    }

    fn pressed(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(swell) = self.swell.clone() else {
            return;
        };
        if self.choosing {
            if let Some(entry) = self.entries.get(i).cloned() {
                self.open(entry.list, entry.title.into(), cx);
            }
            return;
        }
        let Some(song) = self.songs.get(i).filter(|s| s.info.available) else {
            return;
        };
        if *song == self.shown.song {
            swell.ask(|p| p.toggle());
        } else if self.list == List::Queue {
            // The first row is what plays now.
            if let Some(ahead) = i.checked_sub(1) {
                swell.ask(|p| p.jump_to(ahead));
            }
        } else {
            let songs = self.songs.iter().map(|s| s.info.clone()).collect();
            swell.play(songs, i, self.title.to_string(), self.list.target());
        }
    }

    // ---- What rows wear -------------------------------------------------------

    fn picture_of(&self, i: usize) -> Option<Picture> {
        if self.choosing {
            self.entries.get(i)?.picture.clone()
        } else {
            self.songs.get(i)?.picture()
        }
    }

    fn look(&mut self, rows: Range<usize>, cx: &mut Context<Self>) {
        self.in_sight = rows;
        if self.settling.is_some() {
            return;
        }
        let missing = self.in_sight.clone().any(|i| {
            self.picture_of(i)
                .is_some_and(|p| !self.pictures.contains(&p))
                || (!self.choosing
                    && self
                        .songs
                        .get(i)
                        .is_some_and(|s| !self.waves.contains(&s.id)))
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
            if let Some(picture) = self.picture_of(i)
                && !self.pictures.contains(&picture)
            {
                self.put_on(picture.clone(), None, cx);
                cx.spawn(async move |this, cx| {
                    let wanted = picture.clone();
                    let bytes =
                        runtime::spawn(async move { covers::picture(&wanted, 160).await }).await;
                    let small = match bytes {
                        Ok(bytes) => {
                            cx.background_spawn(async move { scene::thumbnail(&bytes) })
                                .await
                        }
                        Err(err) => {
                            log::debug!("no small cover: {err:#}");
                            None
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
            if self.choosing {
                continue;
            }
            if let Some(song) = self.songs.get(i).map(|s| s.id)
                && !self.waves.contains(&song)
            {
                self.waves.put(song, None);
                cx.spawn(async move |this, cx| {
                    let known = runtime::spawn(async move { Ok(wave::known(song).await) }).await;
                    if let Ok(Some(wave)) = known {
                        let _ = this.update(cx, |this, cx| this.learn(song, Arc::new(wave), cx));
                    }
                })
                .detach();
            }
        }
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

    fn row(&mut self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let text = self.shown.inks.text.color();
        let accent = self.shown.inks.accent.color();
        let picture = self
            .picture_of(i)
            .and_then(|p| self.pictures.get(&p).cloned());
        let (title, more, current, available, last, wave) = if self.choosing {
            let Some(entry) = self.entries.get(i) else {
                return div().into_any_element();
            };
            let count = entry.count.map(tracks).unwrap_or_default();
            let open = entry.list == self.list;
            (entry.title.clone().into(), count, open, true, None, None)
        } else {
            let Some(song) = self.songs.get(i) else {
                return div().into_any_element();
            };
            let current = *song == self.shown.song;
            let wave = self.waves.get(&song.id).cloned().flatten();
            (
                song.title.clone(),
                song.artists.clone(),
                current,
                song.info.available,
                Some(clock(song.seconds)),
                wave,
            )
        };
        let w = self.shown.w;
        let (on, off) = (text, text.opacity(if current { 0.3 } else { 0.2 }));
        let played = if current {
            self.played as f32 / 40.0
        } else {
            0.0
        };
        div()
            .id(i)
            .role(Role::Button)
            .aria_label(format!("{title}, {more}"))
            .flex()
            .items_center()
            .gap_4()
            .w_full()
            .h(px(ROW))
            .px_4()
            .when(available, |row| {
                row.cursor_pointer().hover(|r| r.bg(text.opacity(0.08)))
            })
            .when(!available, |row| row.opacity(0.45))
            .on_click(cx.listener(move |this, _, _, cx| this.pressed(i, cx)))
            .child(
                canvas(
                    |_, _, _| {},
                    move |b, _, window, _| match picture.flatten() {
                        Some(picture) => sea::paint_cover(b, &picture, window),
                        None => window.paint_quad(gpui::fill(b, accent.opacity(0.35))),
                    },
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
                            .child(title),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(14.0))
                            .line_height(px(20.0))
                            .opacity(0.8)
                            .child(more),
                    ),
            )
            .when(w > 720.0 && !self.choosing, |row| {
                row.child(
                    canvas(
                        |_, _, _| {},
                        move |b, _, window, _| {
                            if let Some(wave) = &wave {
                                draw::paint_silhouette(b, wave, played, on, off, window)
                            }
                        },
                    )
                    .w(px((w * 0.13).min(190.0)))
                    .h(px(30.0))
                    .flex_none(),
                )
            })
            .children(last.map(|last| {
                div()
                    .min_w(px(44.0))
                    .flex_none()
                    .text_right()
                    .text_size(px(15.0))
                    .child(last)
            }))
            .into_any_element()
    }

    /// The list's name, which opens the other lists.
    fn name(&self, size: f32, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let text = self.shown.inks.text.color();
        let (title, more) = if self.choosing {
            (tr("Collection").into(), tracks_and_time(&self.title, None))
        } else {
            (
                self.title.clone(),
                tracks_and_time(&tracks(self.songs.len()), Some(self.minutes)),
            )
        };
        let back = self.choosing;
        div()
            .id("list")
            .role(Role::Button)
            .aria_label(format!("{title}, {}", tr("Collection")))
            .cursor_pointer()
            .rounded_sm()
            .hover(|d| d.bg(text.opacity(0.08)))
            .on_click(cx.listener(|this, _, _, cx| this.choose(cx)))
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font_family(DISPLAY)
                            .text_size(px(size))
                            .line_height(gpui::relative(1.12))
                            .line_clamp(2)
                            .text_ellipsis()
                            .child(title),
                    )
                    .child(
                        div()
                            .mt_1()
                            .truncate()
                            .text_size(px(15.0))
                            .line_height(px(20.0))
                            .opacity(0.8)
                            .child(more),
                    ),
            )
            .child(
                canvas(
                    |_, _, _| {},
                    move |b, _, window, _| draw::paint_chevron(b, back, text, window),
                )
                .size(px(18.0))
                .flex_none(),
            )
    }
}

fn tracks(n: usize) -> SharedString {
    trn("{n} track", "{n} tracks", n as u64)
        .replace("{n}", &n.to_string())
        .into()
}

fn tracks_and_time(tracks: &str, minutes: Option<u32>) -> SharedString {
    match minutes {
        Some(m) if m >= 60 => format!("{tracks}, {} h {} min", m / 60, m % 60).into(),
        Some(m) => format!("{tracks}, {m} min").into(),
        None => tracks.to_owned().into(),
    }
}

impl Render for Songs {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Shown { w, h, presence, .. } = self.shown;
        let column = column_width(w, h);
        let (left, top) = if roomy(w) {
            (SIDE + column + 56.0, 92.0)
        } else {
            (SIDE - 16.0, 158.0)
        };
        let count = if self.choosing {
            self.entries.len()
        } else {
            self.songs.len()
        };
        let quiet = match (count, self.loading, self.failed) {
            (1.., ..) => None,
            (_, true, _) => Some(tr("Loading…")),
            (_, _, true) => Some(self.list.failed()),
            _ => Some(self.list.empty()),
        };
        let rows = cx.processor(|this: &mut Self, rows: Range<usize>, _, cx| {
            this.look(rows.clone(), cx);
            rows.map(|i| this.row(i, cx)).collect::<Vec<_>>()
        });
        div()
            .size_full()
            .opacity(presence)
            .child(
                at(left, top)
                    .id("list-of-songs")
                    .role(Role::List)
                    .right(px(SIDE - 16.0))
                    .bottom(px(BAND + 98.0))
                    .child(
                        uniform_list("songs", count, rows)
                            .track_scroll(&self.scroll)
                            .size_full(),
                    ),
            )
            .children(
                quiet.map(|words| at(left + 16.0, top + 16.0).text_size(px(17.0)).child(words)),
            )
            .child(if roomy(w) {
                let size = (column * 0.105).min(36.0);
                at(SIDE - 8.0, 100.0 + column + 18.0)
                    .w(px(column + 16.0))
                    .child(div().px_2().child(self.name(size, cx)))
            } else {
                at(SIDE - 8.0, 88.0)
                    .right(px(SIDE - 8.0))
                    .child(div().px_2().child(self.name(24.0, cx)))
            })
    }
}

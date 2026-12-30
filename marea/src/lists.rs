//! The lists of songs that can be opened, and how they arrive.

use anyhow::Result;
use std::{rc::Rc, sync::Arc};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::{
    api::{Api, CachedHead, FavoritesUpdate},
    covers::Picture,
    i18n::tr,
    model::TrackInfo,
    player::Swell,
    runtime,
    song::Song,
    tidal::pages::Target,
};

const PAGE: usize = 100;

#[derive(Clone, PartialEq, Debug)]
pub enum List {
    Favourites,
    Queue,
    Playlist(String),
}

/// A list's own row, where one is chosen.
#[derive(Clone, PartialEq)]
pub struct Entry {
    pub list: List,
    pub title: String,
    pub count: Option<usize>,
    pub picture: Option<Picture>,
}

pub fn entries(swell: &Swell) -> Vec<Entry> {
    let queue = queue(swell);
    let mut all = vec![
        Entry {
            list: List::Favourites,
            title: tr("Favourite Tracks").into(),
            count: swell.library.is_loaded().then(|| {
                swell
                    .library
                    .favorite_count(|i| matches!(i, crate::library::Item::Track(_)))
            }),
            picture: None,
        },
        Entry {
            list: List::Queue,
            title: tr("Queue").into(),
            count: Some(queue.len()),
            picture: queue.iter().find_map(|s| s.picture()),
        },
    ];
    all.extend(swell.library.playlists().into_iter().map(|playlist| Entry {
        title: playlist.title,
        count: Some(playlist.number_of_tracks as usize),
        picture: playlist.square_image.map(Picture::Playlist),
        list: List::Playlist(playlist.uuid),
    }));
    all
}

/// The current song and what comes after it.
pub fn queue(swell: &Swell) -> Vec<Arc<Song>> {
    let now = swell.playback.current();
    now.into_iter()
        .chain(swell.playback.upcoming())
        .map(Song::new)
        .collect()
}

pub enum Arrival {
    /// Songs for the end of the list.
    More(Vec<TrackInfo>),
    /// The whole list, instead of what there was.
    All(Vec<TrackInfo>),
    Done,
}

impl List {
    pub fn target(&self) -> Option<Target> {
        match self {
            Self::Favourites => Some(Target::Collection("tracks".into())),
            Self::Queue => None,
            Self::Playlist(id) => Some(Target::Playlist(id.clone())),
        }
    }

    pub fn empty(&self) -> &'static str {
        match self {
            Self::Queue => tr("Queue Is Empty"),
            _ => tr("This Playlist Is Empty"),
        }
    }

    pub fn failed(&self) -> &'static str {
        match self {
            Self::Playlist(_) => tr("Couldn't load the playlist"),
            _ => tr("Couldn't update your favourite tracks"),
        }
    }

    /// Has the list sent bit by bit. The queue is not sent: the player already has it.
    pub fn fetch(&self, swell: &Rc<Swell>) -> UnboundedReceiver<Result<Arrival>> {
        let (to, arrivals) = unbounded_channel();
        let api = swell.api.clone();
        match self.clone() {
            Self::Queue => {}
            Self::Favourites => {
                runtime::runtime().spawn(favourites(api, to));
            }
            Self::Playlist(id) => {
                runtime::runtime().spawn(async move {
                    let mut at = 0;
                    loop {
                        let page = match api.playlist_tracks(&id, at, PAGE).await {
                            Ok(page) => page,
                            Err(err) => {
                                let _ = to.send(Err(err));
                                return;
                            }
                        };
                        at += page.sent;
                        let songs = page.items.into_iter().map(TrackInfo::from).collect();
                        // Nobody listens once another list is opened.
                        if to.send(Ok(Arrival::More(songs))).is_err() {
                            return;
                        }
                        if page.sent == 0 || at >= page.total {
                            let _ = to.send(Ok(Arrival::Done));
                            return;
                        }
                    }
                });
            }
        }
        arrivals
    }
}

/// What was kept on disk, at once, and then whatever changed since.
async fn favourites(api: Arc<Api>, to: tokio::sync::mpsc::UnboundedSender<Result<Arrival>>) {
    let cache = api.cache().await.cloned();
    let kept = match &cache {
        Some(cache) => cache
            .favorite_tracks(api.user_id())
            .await
            .inspect_err(|err| log::warn!("could not read the kept favourites: {err:#}"))
            .ok()
            .flatten(),
        None => None,
    };
    let head = kept.as_ref().map(CachedHead::of);
    if let Some(kept) = kept {
        let _ = to.send(Ok(Arrival::All(kept.tracks)));
    }
    let (updates, mut changed) = unbounded_channel();
    let sync = runtime::runtime().spawn(api.sync_favorite_tracks(cache, head, updates));
    let _sync = runtime::AbortOnDrop(sync.abort_handle());
    while let Some(update) = changed.recv().await {
        let arrival = update.map(|update| match update {
            FavoritesUpdate::Append(songs) => Arrival::More(songs),
            FavoritesUpdate::Replace(songs) => Arrival::All(songs),
            FavoritesUpdate::Finished => Arrival::Done,
        });
        if to.send(arrival).is_err() {
            return;
        }
    }
}

//! The pages of the list: what each one holds, and how it arrives.

use anyhow::Result;
use gpui::SharedString;
use std::{future::Future, rc::Rc, sync::Arc, time::Duration};
use tokio::sync::{
    Notify,
    mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
};

use crate::{
    api::{Api, CachedHead, FavoritesUpdate, ListUpdate},
    covers::Picture,
    i18n::{tr, trn},
    library,
    model::{ArtistLink, TrackInfo},
    player::Swell,
    runtime,
    search_data::{self, Filter, Results},
    song::Song,
    tidal::{
        self, Base, Favorite,
        models::{Album, Artist, Mix, Playlist},
        pages::{self, Header, Item, More, Section, Target},
    },
};

const PAGE: usize = 100;
/// How many of each kind are shown before all of them are asked for.
const SOME: usize = 5;
/// As in Swell: how long an album's or an artist's page is good for.
const FRESH: Duration = Duration::from_secs(10 * 60);
const PAGE_FRESH: Duration = Duration::from_secs(60 * 60);
const MIX_FRESH: Duration = Duration::from_secs(30 * 60);
const HISTORY_FRESH: Duration = Duration::from_secs(2 * 60);
/// Which mix is a song's radio does not change.
const ALWAYS: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Clone, PartialEq, Debug)]
pub enum List {
    /// The lists themselves.
    Collection,
    Search,
    Favourites,
    Queue,
    Playlist(String),
    Album(u64),
    Artist(u64),
    /// What TIDAL suggests, and what it has to browse.
    Home,
    Explore,
    /// One of the pages that those lead to, such as a genre's.
    Page(String),
    Mix(String),
    /// The mix of a track or of an artist, which have an id of their own.
    TrackRadio(u64),
    ArtistRadio(u64),
    /// The favourite ones.
    Albums,
    Artists,
    Mixes,
    /// What was played before.
    History,
    /// Everything of one kind that a search finds.
    Found(String, Filter),
    /// The whole of a section that a page only shows the start of.
    Rest(More),
}

/// What leads to a page, and what the page itself wears.
#[derive(Clone, PartialEq, Debug)]
pub struct Door {
    pub to: List,
    pub title: SharedString,
    pub more: SharedString,
    pub picture: Option<Picture>,
}

#[derive(Clone, PartialEq)]
pub enum Row {
    /// The name of the rows under it, and where the rest of them are.
    Heading(SharedString, Option<Door>),
    Song(Arc<Song>),
    Door(Door),
    /// A search made before.
    Words(SharedString),
    /// Forgets those searches.
    Forget,
    /// Makes a playlist.
    New,
}

impl Door {
    pub fn new(to: List, title: impl Into<SharedString>) -> Self {
        Self {
            to,
            title: title.into(),
            more: SharedString::default(),
            picture: None,
        }
    }

    pub fn favourites() -> Self {
        Self::new(List::Favourites, tr("Favourite Tracks"))
    }

    pub fn collection() -> Self {
        Self::new(List::Collection, tr("Collection"))
    }

    pub fn queue() -> Self {
        Self::new(List::Queue, tr("Queue"))
    }

    pub fn home() -> Self {
        Self::new(List::Home, tr("Home"))
    }

    pub fn explore() -> Self {
        Self::new(List::Explore, tr("Explore"))
    }

    pub fn history() -> Self {
        Self::new(List::History, tr("Recently Played"))
    }

    pub fn albums() -> Self {
        Self::new(List::Albums, tr("Albums"))
    }

    pub fn artists() -> Self {
        Self::new(List::Artists, tr("Artists"))
    }

    pub fn mixes() -> Self {
        Self::new(List::Mixes, tr("Mixes & Radios"))
    }

    /// Songs like this one, or like this artist's.
    pub fn radio(to: List, name: &str) -> Self {
        let more = match to {
            List::ArtistRadio(_) => tr("Artist Radio"),
            _ => tr("Track Radio"),
        };
        Self {
            more: more.into(),
            ..Self::new(to, tr("{title} Radio").replace("{title}", name))
        }
    }

    /// What a link on one of TIDAL's pages leads to.
    fn link(link: &pages::Link) -> Option<Self> {
        let to = match &link.target {
            Target::Album(id) => List::Album(*id),
            Target::Artist(id) => List::Artist(*id),
            Target::Playlist(id) => List::Playlist(id.clone()),
            Target::Mix(id) => List::Mix(id.clone()),
            Target::Page(path) => List::Page(path.clone()),
            Target::Collection(view) => match view.as_str() {
                "tracks" => List::Favourites,
                "albums" => List::Albums,
                "artists" => List::Artists,
                "mixes" => List::Mixes,
                _ => List::Collection,
            },
            Target::Track(_) | Target::Url(_) => return None,
        };
        Some(Self {
            more: link.subtitle.clone().unwrap_or_default().into(),
            picture: link.image.clone().map(Picture::Cover),
            ..Self::new(to, link.title.clone())
        })
    }

    pub fn search() -> Self {
        Self::new(List::Search, tr("Search"))
    }

    /// The album a song is from.
    pub fn album_of(song: &TrackInfo) -> Option<Self> {
        (song.album_id != 0).then(|| Self {
            more: song.artist_names().into(),
            picture: song.cover.clone().map(Picture::Cover),
            ..Self::new(List::Album(song.album_id), song.album.clone())
        })
    }

    pub fn artist(artist: &ArtistLink) -> Option<Self> {
        (artist.id != 0).then(|| Self::new(List::Artist(artist.id), artist.name.clone()))
    }
}

impl From<&Album> for Door {
    fn from(album: &Album) -> Self {
        let mut more: Vec<_> = album.artists.iter().map(|a| a.name.as_str()).collect();
        let year = album.release_date.as_deref().and_then(|d| d.get(..4));
        more.extend(year);
        Self {
            to: List::Album(album.id),
            title: album.title.clone().into(),
            more: more.join(", ").into(),
            picture: album.cover.clone().map(Picture::Cover),
        }
    }
}

impl From<&Artist> for Door {
    fn from(artist: &Artist) -> Self {
        let cover = || artist.selected_album_cover_fallback.clone();
        Self {
            to: List::Artist(artist.id),
            title: artist.name.clone().into(),
            more: tr("Artist").into(),
            picture: (artist.picture.clone().map(Picture::Artist))
                .or_else(|| cover().map(Picture::Cover)),
        }
    }
}

impl From<&Mix> for Door {
    fn from(mix: &Mix) -> Self {
        Self {
            to: List::Mix(mix.id.clone()),
            title: mix.title.clone().into(),
            more: mix.subtitle.clone().into(),
            picture: mix.image.clone().map(Picture::Url),
        }
    }
}

impl From<&Playlist> for Door {
    fn from(playlist: &Playlist) -> Self {
        Self {
            to: List::Playlist(playlist.uuid.clone()),
            title: playlist.title.clone().into(),
            more: tracks(playlist.number_of_tracks as usize),
            picture: playlist.square_image.clone().map(Picture::Playlist),
        }
    }
}

impl Row {
    pub fn song(&self) -> Option<&Arc<Song>> {
        match self {
            Self::Song(song) => Some(song),
            _ => None,
        }
    }

    /// Videos and pages outside TIDAL have no place here.
    fn of(item: &Item) -> Option<Self> {
        Some(match item {
            Item::Track(track) => Self::Song(Song::new(TrackInfo::from((**track).clone()))),
            Item::Album(album) => Self::Door((&**album).into()),
            Item::Artist(artist) => Self::Door((&**artist).into()),
            Item::Playlist(playlist) => Self::Door((&**playlist).into()),
            Item::Mix(mix) => Self::Door((&**mix).into()),
            Item::Link(link) => Self::Door(Door::link(link)?),
        })
    }
}

pub fn tracks(n: usize) -> SharedString {
    trn("{n} track", "{n} tracks", n as u64)
        .replace("{n}", &n.to_string())
        .into()
}

fn rows(songs: Vec<TrackInfo>) -> Vec<Row> {
    songs.into_iter().map(Song::new).map(Row::Song).collect()
}

/// The user's own lists.
pub fn collection(swell: &Swell, favourite: Option<Picture>) -> Vec<Row> {
    let loved = |i: &library::Item| matches!(i, library::Item::Track(_));
    let loved = (swell.library.is_loaded()).then(|| tracks(swell.library.favorite_count(loved)));
    let mut all = vec![
        Row::Door(Door::home()),
        Row::Door(Door::explore()),
        Row::Door(Door::history()),
        Row::Door(Door {
            more: loved.unwrap_or_default(),
            picture: favourite,
            ..Door::favourites()
        }),
    ];
    all.extend([Door::albums(), Door::artists(), Door::mixes()].map(Row::Door));
    all.push(Row::Heading(tr("Playlists").into(), None));
    if swell.library.is_loaded() {
        all.push(Row::New);
    }
    let playlists = swell.library.playlists();
    all.extend(playlists.iter().map(|p| Row::Door(p.into())));
    all
}

/// The current song and what comes after it.
pub fn queue(swell: &Swell) -> Vec<Row> {
    let now = swell.playback.current();
    rows(now.into_iter().chain(swell.playback.upcoming()).collect())
}

pub fn mixes(swell: &Swell) -> Vec<Row> {
    let mixes = swell.library.favorite_mixes();
    mixes.iter().map(|mix| Row::Door(mix.into())).collect()
}

/// The searches made before.
pub fn recent() -> Vec<Row> {
    let searches = search_data::recent_now().unwrap_or_default();
    if searches.is_empty() {
        return Vec::new();
    }
    let mut all = vec![Row::Heading(tr("Recent Searches").into(), None)];
    all.extend(searches.into_iter().map(|s| Row::Words(s.into())));
    all.push(Row::Forget);
    all
}

pub enum Arrival {
    /// What the page is about, once TIDAL has told.
    About(Door),
    /// Rows for the end of the list.
    More(Vec<Row>),
    /// The whole list, instead of what there was.
    All(Vec<Row>),
    Done,
}

type To = UnboundedSender<Result<Arrival>>;

impl List {
    pub fn target(&self) -> Option<Target> {
        Some(match self {
            Self::Favourites => Target::Collection("tracks".into()),
            Self::Playlist(id) => Target::Playlist(id.clone()),
            Self::Album(id) => Target::Album(*id),
            Self::Artist(id) => Target::Artist(*id),
            Self::Mix(id) => Target::Mix(id.clone()),
            _ => return None,
        })
    }

    /// Where the player says that its music comes from.
    pub fn of(target: &Target) -> Option<Self> {
        Some(match target {
            Target::Collection(view) if view == "tracks" => Self::Favourites,
            Target::Playlist(id) => Self::Playlist(id.clone()),
            Target::Album(id) => Self::Album(*id),
            Target::Artist(id) => Self::Artist(*id),
            Target::Mix(id) => Self::Mix(id.clone()),
            _ => return None,
        })
    }

    /// What the heart of the page is about.
    pub fn item(&self) -> Option<library::Item> {
        Some(match self {
            Self::Playlist(id) => library::Item::Playlist(id.clone()),
            Self::Album(id) => library::Item::Album(*id),
            Self::Artist(id) => library::Item::Artist(*id),
            Self::Mix(id) => library::Item::Mix(id.clone()),
            _ => return None,
        })
    }

    /// TIDAL's public address for it.
    pub fn link(&self) -> Option<String> {
        let (kind, id) = match self {
            Self::Playlist(id) => ("playlist", id.clone()),
            Self::Album(id) => ("album", id.to_string()),
            Self::Artist(id) => ("artist", id.to_string()),
            Self::Mix(id) => ("mix", id.clone()),
            _ => return None,
        };
        Some(format!("https://tidal.com/browse/{kind}/{id}"))
    }

    pub fn empty(&self) -> &'static str {
        match self {
            Self::Queue => tr("Queue Is Empty"),
            Self::Playlist(_) => tr("This Playlist Is Empty"),
            Self::Favourites => tr("No Favourite Tracks"),
            Self::Search => tr("Tracks, albums, artists and playlists"),
            Self::Home => tr("Play some music and TIDAL will suggest more here."),
            Self::Page(_) | Self::Explore => tr("TIDAL has nothing on this page in your country."),
            Self::Mix(_) => tr("This Mix Is Empty"),
            Self::TrackRadio(_) => {
                tr("TIDAL has no radio for this track yet. Try the artist's radio instead.")
            }
            Self::ArtistRadio(_) => tr("TIDAL has no radio for this artist yet."),
            Self::Albums => tr("No Favourite Albums"),
            Self::Artists => tr("No Followed Artists"),
            Self::Mixes => tr("No Saved Mixes"),
            Self::History => tr("Music you play appears here."),
            _ => tr("Nothing Here Yet"),
        }
    }

    pub fn failed(&self) -> &'static str {
        match self {
            Self::Playlist(_) => tr("Couldn't load the playlist"),
            Self::Album(_) => tr("Couldn't load the album"),
            Self::Artist(_) => tr("Couldn't load the artist"),
            Self::Search => tr("Couldn't search"),
            Self::Found(..) | Self::Rest(_) => tr("Couldn't load more results"),
            Self::Home => tr("Couldn't load Home"),
            Self::Explore | Self::Page(_) | Self::History => tr("Couldn't load the page"),
            Self::Mix(_) | Self::TrackRadio(_) | Self::ArtistRadio(_) => {
                tr("Couldn't load the mix")
            }
            Self::Albums | Self::Artists => tr("Couldn't update your collection"),
            _ => tr("Couldn't update your favourite tracks"),
        }
    }

    /// Whether the player or the library already has it, so nothing has to come.
    pub fn is_here(&self) -> bool {
        matches!(
            self,
            Self::Queue | Self::Collection | Self::Search | Self::Mixes
        )
    }

    /// Has the list sent bit by bit. What a search finds can go on for thousands of rows: those
    /// wait for `wanted` before each new part.
    pub fn fetch(
        &self,
        swell: &Rc<Swell>,
        wanted: Arc<Notify>,
    ) -> UnboundedReceiver<Result<Arrival>> {
        let (to, arrivals) = unbounded_channel();
        let api = swell.api.clone();
        let run = runtime::runtime();
        match self.clone() {
            // The playlists see to themselves, since they can be changed.
            Self::Queue | Self::Collection | Self::Search | Self::Mixes | Self::Playlist(_) => {}
            Self::Home => drop(run.spawn(home(api, to, wanted))),
            Self::Explore => drop(run.spawn(page(api, "pages/explore".into(), to))),
            Self::Page(path) => drop(run.spawn(page(api, path, to))),
            Self::Mix(id) => drop(run.spawn(mix(api, id, None, to))),
            Self::TrackRadio(id) => drop(run.spawn(radio(api, format!("tracks/{id}/mix"), to))),
            Self::ArtistRadio(id) => drop(run.spawn(radio(api, format!("artists/{id}/mix"), to))),
            Self::Albums => {
                let updates = api.sync_favorite_list::<Album>(Favorite::Album);
                drop(run.spawn(loved(updates, to)))
            }
            Self::Artists => {
                let updates = api.sync_favorite_list::<Artist>(Favorite::Artist);
                drop(run.spawn(loved(updates, to)))
            }
            Self::History => {
                let here = swell.playback.history();
                drop(run.spawn(history(api, here, to)))
            }
            Self::Favourites => drop(run.spawn(favourites(api, to))),
            Self::Album(id) => drop(run.spawn(album(api, id, to))),
            Self::Artist(id) => drop(run.spawn(artist(api, id, to))),
            Self::Found(query, filter) => drop(run.spawn(async move {
                let get = async |at| {
                    let found = search_data::fetch(api.clone(), query.clone(), filter, at).await?;
                    let (sent, total) = (found.sent(filter), found.total(filter));
                    Ok((found_rows(&found, filter), sent, total))
                };
                by_pages(get, to, Some(wanted)).await
            })),
            Self::Rest(more) => drop(run.spawn(async move {
                let get = async |at| {
                    let (items, total) = match &more {
                        More::Data(path) => {
                            let part = api.page_data(path, at, REST_PAGE).await?;
                            (part.items, part.total)
                        }
                        // These come whole.
                        More::ViewAll(path) => (api.view_all(path).await?.items, 0),
                        More::Page(path) => {
                            let sections = api.page(path).await?.sections;
                            (sections.into_iter().flat_map(|s| s.items).collect(), 0)
                        }
                    };
                    let sent = if items.is_empty() { 0 } else { REST_PAGE };
                    Ok((items.iter().filter_map(Row::of).collect(), sent, total))
                };
                by_pages(get, to, Some(wanted)).await
            })),
        }
        arrivals
    }
}

/// TIDAL's own page size for the lists behind its pages.
const REST_PAGE: usize = 50;

/// Asks for page after page. Each one says how many it was sent, whatever could be read of it,
/// and how many there are.
async fn by_pages<F, A>(get: F, to: To, wanted: Option<Arc<Notify>>)
where
    F: Fn(usize) -> A,
    A: Future<Output = Result<(Vec<Row>, usize, usize)>>,
{
    let mut at = 0;
    loop {
        let (rows, sent, total) = match get(at).await {
            Ok(page) => page,
            Err(err) => return drop(to.send(Err(err))),
        };
        at += sent;
        // Nobody listens once another page is opened.
        if to.send(Ok(Arrival::More(rows))).is_err() {
            return;
        }
        if sent == 0 || at >= total {
            return drop(to.send(Ok(Arrival::Done)));
        }
        if let Some(wanted) = &wanted {
            tokio::select! {
                _ = wanted.notified() => {}
                _ = to.closed() => return,
            }
        }
    }
}

/// An album's songs, and then what TIDAL shows under them.
async fn album(api: Arc<Api>, id: u64, to: To) {
    let path = format!("pages/album?albumId={id}");
    let mut answers = api.load_cached(Base::V1, path, FRESH, pages::parse_v1);
    while let Some(answer) = answers.recv().await {
        let sent = match answer.and_then(|page| {
            let Some(Header::Album { album, .. }) = page.header else {
                anyhow::bail!("TIDAL sent an album page without its album");
            };
            Ok((album, page.sections))
        }) {
            Ok((album, sections)) => album_rows(&api, &album, sections, &to).await,
            Err(err) => Err(err),
        };
        if let Err(err) = sent {
            let _ = to.send(Err(err));
        }
        if to.is_closed() {
            return;
        }
    }
    let _ = to.send(Ok(Arrival::Done));
}

async fn album_rows(api: &Api, album: &Album, sections: Vec<Section>, to: &To) -> Result<()> {
    let of_album = |section: &Section| section.kind == pages::SectionKind::Tracks;
    let (songs, others): (Vec<_>, Vec<_>) = sections.into_iter().partition(of_album);
    let mut total = album.number_of_tracks as usize;
    let mut tracks = Vec::new();
    for section in songs.into_iter().take(1) {
        total = total.max(section.total);
        for item in section.items {
            if let Item::Track(track) = item {
                tracks.push(complete(TrackInfo::from(*track), album));
            }
        }
    }
    let artists = album.artists.iter().filter(|a| a.id != 0);
    let artists: Vec<_> = artists
        .map(|a| {
            Row::Door(Door {
                more: tr("Artist").into(),
                picture: a.picture.clone().map(Picture::Artist),
                ..Door::new(List::Artist(a.id), a.name.clone())
            })
        })
        .collect();
    let under = |tracks: &[TrackInfo]| {
        let mut rows = by_disc(tracks);
        if !artists.is_empty() {
            rows.push(Row::Heading(tr("Artists").into(), None));
            rows.extend(artists.iter().cloned());
        }
        rows.extend(others.iter().flat_map(section_rows));
        rows
    };
    let _ = to.send(Ok(Arrival::About(album.into())));
    let _ = to.send(Ok(Arrival::All(under(&tracks))));
    let mut at = tracks.len();
    if at >= total {
        return Ok(());
    }
    // The page only has the start of a long album.
    while at < total && !to.is_closed() {
        let page = api.album_tracks(album.id, at, PAGE).await?;
        if page.sent == 0 {
            break;
        }
        at += page.sent;
        total = page.total;
        let more = page.items.into_iter().map(TrackInfo::from);
        tracks.extend(more.map(|t| complete(t, album)));
    }
    let _ = to.send(Ok(Arrival::All(under(&tracks))));
    Ok(())
}

/// An album's songs do not always say which album they are from.
fn complete(mut track: TrackInfo, album: &Album) -> TrackInfo {
    if track.cover.is_none() {
        track.cover = album.cover.clone();
    }
    if track.album_id == 0 {
        track.album_id = album.id;
    }
    if track.album.is_empty() {
        track.album = album.title.clone();
    }
    track
}

/// Songs under the disc they are on, if there are several.
fn by_disc(tracks: &[TrackInfo]) -> Vec<Row> {
    let several = tracks.iter().any(|t| t.volume_number > 1);
    let mut rows = Vec::new();
    let mut disc = 0;
    for track in tracks {
        if several && track.volume_number != disc {
            disc = track.volume_number;
            let name = tr("Disc {n}").replace("{n}", &disc.to_string());
            rows.push(Row::Heading(name.into(), None));
        }
        rows.push(Row::Song(Song::new(track.clone())));
    }
    rows
}

async fn artist(api: Arc<Api>, id: u64, to: To) {
    let path = format!("pages/artist?artistId={id}");
    let mut answers = api.load_cached(Base::V1, path, FRESH, pages::parse_v1);
    while let Some(answer) = answers.recv().await {
        let page = answer.and_then(|page| match page.header {
            Some(Header::Artist { ref artist, .. }) => Ok((Door::from(&**artist), page)),
            _ => Err(anyhow::anyhow!(
                "TIDAL sent an artist page without its artist"
            )),
        });
        let sent = match page {
            Ok((about, page)) => {
                let rows = page.sections.iter().flat_map(section_rows).collect();
                let _ = to.send(Ok(Arrival::About(about)));
                to.send(Ok(Arrival::All(rows)))
            }
            Err(err) => to.send(Err(err)),
        };
        if sent.is_err() {
            return;
        }
    }
    let _ = to.send(Ok(Arrival::Done));
}

/// What TIDAL suggests: the first part as it was kept, and then more of it when it is wanted.
async fn home(api: Arc<Api>, to: To, wanted: Arc<Notify>) {
    let path = "home/feed/static?platform=WEB".to_owned();
    let mut answers = api.load_cached(Base::V2, path, FRESH, pages::parse_feed);
    let mut next = None;
    let rows_of = |sections: &[Section]| sections.iter().flat_map(section_rows).collect();
    while let Some(answer) = answers.recv().await {
        let sent = match answer {
            Ok(feed) => {
                next = feed.cursor;
                to.send(Ok(Arrival::All(rows_of(&feed.sections))))
            }
            Err(err) => to.send(Err(err)),
        };
        if sent.is_err() {
            return;
        }
    }
    while let Some(cursor) = next.take() {
        tokio::select! {
            _ = wanted.notified() => {}
            _ = to.closed() => return,
        }
        match api.home(Some(&cursor)).await {
            Ok(feed) => {
                let _ = to.send(Ok(Arrival::More(rows_of(&feed.sections))));
                next = feed.cursor.filter(|next| *next != cursor);
            }
            Err(err) => return drop(to.send(Err(err))),
        }
    }
    let _ = to.send(Ok(Arrival::Done));
}

/// One of TIDAL's own pages: sections of songs, records and links to other pages.
async fn page(api: Arc<Api>, path: String, to: To) {
    let mut answers = api.load_cached(Base::V1, path, PAGE_FRESH, pages::parse_v1);
    while let Some(answer) = answers.recv().await {
        let rows = answer.map(|page| page.sections.iter().flat_map(section_rows).collect());
        if to.send(rows.map(Arrival::All)).is_err() {
            return;
        }
    }
    let _ = to.send(Ok(Arrival::Done));
}

/// What someone wrote about an album.
pub async fn review(api: Arc<Api>, id: u64) -> Result<String> {
    let page = api.album_page(id).await?;
    Ok(match page.header {
        Some(Header::Album { review, .. }) => review.unwrap_or_default(),
        _ => String::new(),
    })
}

/// Finds which mix a radio is, and opens it.
async fn radio(api: Arc<Api>, path: String, to: To) {
    let mut answers = api.load_cached(Base::V1, path, ALWAYS, |mix| {
        let id = mix["id"].as_str().filter(|id| !id.is_empty());
        id.map(str::to_owned)
    });
    match answers.recv().await {
        Some(Ok(Some(id))) => mix(api, id, Some(()), to).await,
        // TIDAL answers so when a song or an artist has none.
        Some(Err(err)) if !tidal::is_not_found(&err) => drop(to.send(Err(err))),
        _ => drop(to.send(Ok(Arrival::Done))),
    }
}

/// A mix. A radio keeps the name it was opened with: the mix's own says less.
async fn mix(api: Arc<Api>, id: String, radio: Option<()>, to: To) {
    let path = format!("pages/mix?mixId={id}");
    let mut answers = api.load_cached(Base::V1, path, MIX_FRESH, pages::parse_v1);
    while let Some(answer) = answers.recv().await {
        let page = match answer {
            Ok(page) => page,
            Err(err) => {
                let _ = to.send(Err(err));
                continue;
            }
        };
        if let (Some(Header::Mix(mix)), None) = (&page.header, radio) {
            let _ = to.send(Ok(Arrival::About((&**mix).into())));
        }
        let part = page.tracks();
        let total = part.map_or(0, |part| part.total);
        let items = part.map_or(&[][..], |part| &part.items);
        let of = |item: &Item| match item {
            Item::Track(track) => Some(TrackInfo::from((**track).clone())),
            _ => None,
        };
        let mut songs: Vec<_> = items.iter().filter_map(of).collect();
        let sent = items.len();
        let _ = to.send(Ok(Arrival::All(rows(songs.clone()))));
        // The page only has the start of a long one.
        let mut at = sent;
        while at < total && at > 0 && !to.is_closed() {
            match api.mix_tracks(&id, at, PAGE).await {
                Ok(part) if part.sent > 0 => {
                    at += part.sent;
                    songs.extend(part.items.into_iter().map(TrackInfo::from));
                }
                Ok(_) => break,
                Err(err) => {
                    log::warn!("the rest of the mix: {err:#}");
                    break;
                }
            }
        }
        let _ = to.send(Ok(Arrival::All(rows(songs))));
    }
    let _ = to.send(Ok(Arrival::Done));
}

/// Favourite albums or artists: the ones kept on disk, and then whatever changed since.
async fn loved<T>(mut updates: UnboundedReceiver<Result<ListUpdate<T>>>, to: To)
where
    for<'a> Door: From<&'a T>,
{
    let doors = |all: Vec<T>| all.iter().map(|one| Row::Door(one.into())).collect();
    while let Some(update) = updates.recv().await {
        let arrival = update.map(|update| match update {
            ListUpdate::Cached(all) | ListUpdate::Replace(all) => Arrival::All(doors(all)),
            ListUpdate::Append(more) => Arrival::More(doors(more)),
            ListUpdate::Finished => Arrival::Done,
        });
        if to.send(arrival).is_err() {
            return;
        }
    }
    let _ = to.send(Ok(Arrival::Done));
}

/// What was played since Marea was opened, and what TIDAL remembers from before.
async fn history(api: Arc<Api>, here: Vec<TrackInfo>, to: To) {
    let mut now = Vec::new();
    if !here.is_empty() {
        now.push(Row::Heading(tr("This Session").into(), None));
        now.extend(rows(here));
    }
    let _ = to.send(Ok(Arrival::All(now.clone())));
    let path = "home/pages/CONTINUE_LISTEN_TO/view-all?platform=WEB".to_owned();
    let mut answers = api.load_cached(Base::V2, path, HISTORY_FRESH, pages::parse_view_all);
    while let Some(answer) = answers.recv().await {
        let all = answer.map(|before| {
            let mut all = now.clone();
            let before: Vec<_> = before.items.iter().filter_map(Row::of).collect();
            if !before.is_empty() {
                all.push(Row::Heading(tr("On TIDAL").into(), None));
                all.extend(before);
            }
            Arrival::All(all)
        });
        if to.send(all).is_err() {
            return;
        }
    }
    let _ = to.send(Ok(Arrival::Done));
}

/// The start of a section, and where the rest of it is.
fn section_rows(section: &Section) -> Vec<Row> {
    let mut rows: Vec<_> = section.items.iter().filter_map(Row::of).collect();
    if rows.is_empty() {
        return rows;
    }
    let more = (section.more.clone()).filter(|_| section.total > SOME);
    let rest = more.map(|more| Door::new(List::Rest(more), section.title.clone()));
    if rest.is_some() {
        rows.truncate(SOME);
    }
    if !section.title.is_empty() || rest.is_some() {
        rows.insert(0, Row::Heading(section.title.clone().into(), rest));
    }
    rows
}

/// Every song of an album, a playlist or a mix that is not open.
pub async fn all_of(api: Arc<Api>, list: List) -> Result<Vec<TrackInfo>> {
    let mut all = Vec::new();
    let mut at = 0;
    loop {
        let page = match &list {
            List::Album(id) => api.album_tracks(*id, at, PAGE).await?,
            List::Playlist(id) => api.playlist_tracks(id, at, PAGE).await?,
            List::Mix(id) => api.mix_tracks(id, at, PAGE).await?,
            _ => return Ok(all),
        };
        at += page.sent;
        all.extend(page.items.into_iter().map(TrackInfo::from));
        if page.sent == 0 || at >= page.total {
            return Ok(all);
        }
    }
}

/// All that an artist is most heard for.
pub async fn top_tracks(api: Arc<Api>, artist: u64) -> Result<Vec<TrackInfo>> {
    let page = api.artist_top_tracks(artist, 0, PAGE).await?;
    Ok(page.items.into_iter().map(TrackInfo::from).collect())
}

fn found_rows(found: &Results, filter: Filter) -> Vec<Row> {
    match filter {
        Filter::Tracks => rows(found.tracks.clone()),
        other => found.cards(other).iter().filter_map(Row::of).collect(),
    }
}

/// What a search finds: some of each kind.
pub async fn search(api: Arc<Api>, query: String) -> Result<Vec<Row>> {
    // Links from TIDAL are pasted here too.
    if let Some(Target::Track(id)) = Target::from_url(&query) {
        return Ok(rows(vec![TrackInfo::from(api.track(id).await?)]));
    }
    let found = search_data::fetch(api, query.clone(), Filter::All, 0).await?;
    Ok(some_of_each(&found, &query))
}

/// The page a pasted link leads to.
pub fn link(query: &str) -> Option<Door> {
    door(Target::from_url(query)?)
}

/// The page of something in TIDAL; a song has none.
pub fn door(target: Target) -> Option<Door> {
    Some(match target {
        Target::Album(id) => Door::new(List::Album(id), tr("Open Album")),
        Target::Artist(id) => Door::new(List::Artist(id), tr("Open Artist")),
        Target::Playlist(id) => Door::new(List::Playlist(id), tr("Open Playlist")),
        Target::Mix(id) => Door::new(List::Mix(id), tr("Mix")),
        _ => return None,
    })
}

fn some_of_each(found: &Results, query: &str) -> Vec<Row> {
    let mut all = Vec::new();
    if let Some(best) = found.top_hit.as_ref().and_then(Row::of) {
        all.push(Row::Heading(tr("Top Hit").into(), None));
        all.push(best);
    }
    for kind in &Filter::ALL[1..] {
        let mut some = found_rows(found, *kind);
        if some.is_empty() {
            continue;
        }
        let rest = (some.len() > SOME || found.total(*kind) > some.len()).then(|| {
            let title = format!("{}: {query}", kind.title());
            Door::new(List::Found(query.to_owned(), *kind), title)
        });
        some.truncate(SOME);
        all.push(Row::Heading(kind.title().into(), rest));
        all.append(&mut some);
    }
    all
}

/// What was kept on disk, at once, and then whatever changed since.
async fn favourites(api: Arc<Api>, to: To) {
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
        let _ = to.send(Ok(Arrival::All(rows(kept.tracks))));
    }
    let (updates, mut changed) = unbounded_channel();
    let sync = runtime::runtime().spawn(api.sync_favorite_tracks(cache, head, updates));
    let _sync = runtime::AbortOnDrop(sync.abort_handle());
    while let Some(update) = changed.recv().await {
        let arrival = update.map(|update| match update {
            FavoritesUpdate::Append(songs) => Arrival::More(rows(songs)),
            FavoritesUpdate::Replace(songs) => Arrival::All(rows(songs)),
            FavoritesUpdate::Finished => Arrival::Done,
        });
        if to.send(arrival).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: u64, disc: u32) -> TrackInfo {
        TrackInfo {
            id,
            volume_number: disc,
            ..Default::default()
        }
    }

    fn shape(rows: &[Row]) -> String {
        rows.iter()
            .map(|row| match row {
                Row::Heading(_, None) => 'H',
                Row::Heading(_, Some(_)) => 'R',
                Row::Song(_) => 's',
                Row::Door(_) => 'd',
                Row::Words(_) | Row::Forget | Row::New => 'w',
            })
            .collect()
    }

    #[test]
    fn discs_are_named_only_when_there_are_several() {
        assert_eq!(shape(&by_disc(&[track(1, 1), track(2, 1)])), "ss");
        let two = [track(1, 1), track(2, 1), track(3, 2)];
        assert_eq!(shape(&by_disc(&two)), "HssHs");
    }

    #[test]
    fn a_search_shows_some_of_each_kind() {
        let mut found = Results::default();
        found.tracks = (1..9).map(|id| track(id, 1)).collect();
        found.total_tracks = 8;
        found.artists = vec![Item::Artist(Box::default())];
        found.total_artists = 1;
        assert_eq!(shape(&some_of_each(&found, "mar")), "RsssssHd");
    }

    #[test]
    fn a_section_without_a_rest_is_shown_whole() {
        let mut section = Section {
            title: "Albums".into(),
            subtitle: None,
            kind: pages::SectionKind::Cards,
            items: vec![Item::Album(Box::default()); 7],
            total: 7,
            more: None,
        };
        assert_eq!(shape(&section_rows(&section)), "Hddddddd");
        section.more = Some(More::Data("pages/data/x".into()));
        assert_eq!(shape(&section_rows(&section)), "Rddddd");
        section.items.clear();
        assert!(section_rows(&section).is_empty());
    }

    #[test]
    fn links_lead_to_their_page() {
        let to = |link: &str| super::link(link).map(|door| door.to);
        let album = "https://tidal.com/browse/album/77?u";
        assert_eq!(to(album), Some(List::Album(77)));
        assert_eq!(to("tidal://artist/5"), Some(List::Artist(5)));
        assert_eq!(to("tidal://track/5"), None);
        assert_eq!(to("album 77"), None);
    }
}

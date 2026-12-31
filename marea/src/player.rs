//! Swell itself, without its interface: the session, the library and the playback engine.

use gpui::{App, Context};
use gtk::{gio, prelude::*};
use std::{path::PathBuf, rc::Rc, sync::Arc};
use tokio::sync::mpsc::UnboundedSender;

use crate::{
    api::Api,
    glue,
    house::House,
    i18n::tr,
    library::{Item, Library},
    lists::Door,
    model::TrackInfo,
    playback::{Event, Playback, Source},
    runtime, settings,
    songs::Songs,
    tidal::{self, pages::Target},
};

/// What the player has to say. It speaks from inside its own calls, so the window hears it
/// through a channel, once it is done with whatever it was doing.
pub enum News {
    Player(Event),
    /// Favourites or playlists changed.
    Library,
    Problem(String),
    /// Something is done, and there is one more thing to do about it.
    Done(String, Offer),
    /// Something outside asks for the window: the tray, a notification, another Swell.
    Raise,
    /// The checks for newer versions have something else to say.
    Updates,
    /// Links to TIDAL, from outside.
    Links(Vec<Target>),
    Quit,
    /// TIDAL no longer takes the session.
    Expired,
}

pub type Undo = Box<dyn FnOnce(&mut Songs, &mut Context<Songs>)>;

pub enum Offer {
    Undo(Undo),
    Open(Door),
    /// A page for the browser.
    Page(String),
    /// A file for whatever opens it.
    File(PathBuf),
    /// Swell again, from the start.
    Restart,
}

impl Offer {
    /// What its button says.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Undo(_) => tr("Undo"),
            Self::Open(_) | Self::File(_) => tr("Open"),
            Self::Page(_) => tr("Details"),
            Self::Restart => tr("Restart"),
        }
    }

    /// Does it, if it takes nothing from the window.
    pub fn take(self, cx: &mut App) {
        match self {
            Self::Page(page) => cx.open_url(&page),
            Self::File(path) => cx.open_with_system(&path),
            Self::Restart => House::restart(cx),
            Self::Undo(_) | Self::Open(_) => {}
        }
    }

    /// Whether it waits to be seen: nothing says it again.
    pub fn stays(&self) -> bool {
        matches!(self, Self::Page(_) | Self::File(_) | Self::Restart)
    }
}

pub struct Swell {
    pub api: Arc<Api>,
    pub playback: Rc<Playback>,
    pub library: Rc<Library>,
    pub settings: Rc<settings::Store>,
    app: gio::Application,
    news: UnboundedSender<News>,
}

impl Swell {
    /// Has the player and the library of an account ready; what they say goes to `news`.
    pub fn new(
        api: Arc<Api>,
        settings: Rc<settings::Store>,
        app: gio::Application,
        news: UnboundedSender<News>,
    ) -> Rc<Self> {
        let playback = Playback::new(api.clone(), settings.clone());
        let library = Library::new(api.clone());
        playback.attach(&app);
        let tell = |make: fn() -> News| {
            let news = news.clone();
            move || drop(news.send(make()))
        };
        playback.set_app_hooks(tell(|| News::Raise), tell(|| News::Quit));
        let to = news.clone();
        playback.subscribe(move |event| drop(to.send(News::Player(event.clone()))));
        let changed = tell(|| News::Library);
        library.connect_changed(move |_| changed());

        playback.restore_session();
        glue::poke();
        Rc::new(Self {
            api,
            playback,
            library,
            settings,
            app,
            news,
        })
    }

    /// Loads which songs are favourites, and the playlists.
    pub async fn load_library(self: Rc<Self>) {
        if let Err(err) = self.library.clone().load().await {
            self.problem(tr("Couldn't update your collection"), &err);
        }
    }

    pub fn problem(&self, what: &str, err: &anyhow::Error) {
        // A late answer from a session that ended says nothing about the next one.
        if self.api.is_signed_out() {
            return;
        }
        log::warn!("{what}: {err:#}");
        if tidal::is_auth_error(err) {
            let _ = self.news.send(News::Expired);
        } else {
            self.say(what);
        }
    }

    /// Asks something of the player, which goes on by itself afterwards.
    pub fn ask(&self, what: impl FnOnce(&Rc<Playback>)) {
        what(&self.playback);
        glue::poke();
    }

    pub fn play(&self, songs: Vec<TrackInfo>, from: usize, title: String, target: Option<Target>) {
        self.ask(|p| p.play_tracks(songs, from, Source { title, target }));
    }

    /// Plays the song of a link.
    pub async fn play_link(self: Rc<Self>, id: u64) {
        let api = self.api.clone();
        match runtime::spawn(async move { api.track(id).await }).await {
            Ok(song) => {
                let song = TrackInfo::from(song);
                if !song.available {
                    let words = tr("“{title}” isn't available in your region");
                    return self.say(&words.replace("{title}", &song.title));
                }
                let title = song.title.clone();
                self.play(vec![song], 0, title, Some(Target::Track(id)));
            }
            Err(err) => self.problem(tr("Couldn't play this track"), &err),
        }
    }

    /// Plays the songs from one of them, whichever, and goes on without order.
    pub fn play_shuffled(&self, songs: Vec<TrackInfo>, title: String, target: Option<Target>) {
        let songs: Vec<_> = songs.into_iter().filter(|s| s.available).collect();
        if songs.is_empty() {
            return self.say(tr("None of these tracks are available in your region"));
        }
        let from = glib::random_int_range(0, songs.len() as i32) as usize;
        self.ask(|p| p.set_shuffle(true));
        self.play(songs, from, title, target);
    }

    pub fn say(&self, what: &str) {
        let _ = self.news.send(News::Problem(what.to_owned()));
    }

    pub fn offer(&self, what: String, offer: Offer) {
        let _ = self.news.send(News::Done(what, offer));
    }

    pub fn refresh_playlists(&self) {
        self.library.refresh_playlists();
        glue::poke();
    }

    pub fn like(self: &Rc<Self>, item: Item) {
        let liked = !self.library.is_favorite(&item);
        let this = self.clone();
        self.library.set_favorite(item, liked, move |done| {
            if let Err(err) = done {
                this.problem(tr("Couldn't update favourites"), &err);
            }
        });
        glue::poke();
    }

    pub fn is_liked(&self, item: &Item) -> bool {
        self.library.is_favorite(item)
    }

    /// What GTK does when the app ends: the player saves the queue and leaves the desktop.
    pub fn close(&self) {
        self.app.emit_by_name::<()>("shutdown", &[]);
        self.settings.save_now();
    }
}

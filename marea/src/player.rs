//! Swell itself, without its GTK interface: the session, the library and the playback engine.

use anyhow::Result;
use gpui::Context;
use gtk::{gio, prelude::*};
use std::{rc::Rc, sync::Arc};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::{
    api::{self, Api},
    glue,
    i18n::tr,
    library::{Item, Library},
    lists::Door,
    model::TrackInfo,
    playback::{Event, Playback, Source},
    runtime, session, settings,
    songs::Songs,
    tidal::pages::Target,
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
    Quit,
}

pub type Undo = Box<dyn FnOnce(&mut Songs, &mut Context<Songs>)>;

pub enum Offer {
    Undo(Undo),
    Open(Door),
}

pub struct Swell {
    pub api: Arc<Api>,
    pub playback: Rc<Playback>,
    pub library: Rc<Library>,
    settings: Rc<settings::Store>,
    app: gio::Application,
    news: UnboundedSender<News>,
}

impl Swell {
    /// Opens the session that Swell saved, if there is one.
    pub async fn open(
        app: gio::Application,
    ) -> Result<Option<(Rc<Self>, UnboundedReceiver<News>)>> {
        let settings = settings::Store::load();
        let http = api::http_client();
        api::preconnect(&http);
        let Some(stored) = runtime::spawn(session::load()).await? else {
            return Ok(None);
        };
        let api = Api::restore(stored, http);
        let playback = Playback::new(api.clone(), settings.clone());
        let library = Library::new(api.clone());
        playback.attach(&app);

        let (news, heard) = unbounded_channel();
        let tell = |make: fn() -> News| {
            let news = news.clone();
            move || drop(news.send(make()))
        };
        playback.set_app_hooks(tell(|| News::Raise), tell(|| News::Quit));
        gtk::on_present(tell(|| News::Raise));
        app.connect_activate(|_| gtk::Window.present());
        let to = news.clone();
        playback.subscribe(move |event| drop(to.send(News::Player(event.clone()))));
        let changed = tell(|| News::Library);
        library.connect_changed(move |_| changed());

        playback.restore_session();
        let this = Rc::new(Self {
            api,
            playback,
            library,
            settings,
            app,
            news,
        });
        glue::poke();
        Ok(Some((this, heard)))
    }

    /// Loads which songs are favourites, and the playlists.
    pub async fn load_library(self: Rc<Self>) {
        if let Err(err) = self.library.clone().load().await {
            self.problem(tr("Couldn't update your collection"), &err);
        }
    }

    pub fn problem(&self, what: &str, err: &anyhow::Error) {
        log::warn!("{what}: {err:#}");
        self.say(what);
    }

    /// Asks something of the player, which goes on by itself afterwards.
    pub fn ask(&self, what: impl FnOnce(&Rc<Playback>)) {
        what(&self.playback);
        glue::poke();
    }

    pub fn play(&self, songs: Vec<TrackInfo>, from: usize, title: String, target: Option<Target>) {
        self.ask(|p| p.play_tracks(songs, from, Source { title, target }));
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

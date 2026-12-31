//! What can be asked of TIDAL about the user's playlists as wholes. The changes to their songs
//! one by one are in `songs/edit.rs`.

use anyhow::Result;

use crate::{
    i18n::{tr, trn},
    lists::{Door, List},
    model::TrackInfo,
    player::{Offer, Swell},
    playlist_data as data, runtime,
    tidal::models::Playlist,
};

/// What the user writes about a playlist.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct About {
    pub title: String,
    pub description: String,
    pub public: bool,
}

impl From<&Playlist> for About {
    fn from(playlist: &Playlist) -> Self {
        Self {
            title: playlist.title.clone(),
            description: playlist.description.clone(),
            public: playlist.public_playlist,
        }
    }
}

fn named(words: &str, title: &str) -> String {
    words.replace("{title}", title)
}

impl Swell {
    /// What is known of a playlist no longer holds.
    async fn changed(&self, id: &str) {
        let (api, id) = (self.api.clone(), id.to_owned());
        let _ = runtime::spawn(async move {
            data::forget(&api, &id).await;
            Ok(())
        })
        .await;
        self.refresh_playlists();
    }

    fn opens(id: &str, title: &str) -> Offer {
        Offer::Open(Door::new(List::Playlist(id.to_owned()), title.to_owned()))
    }

    pub fn queue_up(&self, songs: Vec<TrackInfo>, next: bool) {
        let title = songs.first().map(|s| s.title.clone()).unwrap_or_default();
        let songs: Vec<_> = songs.into_iter().filter(|s| s.available).collect();
        let n = songs.len();
        if n == 0 {
            return self.say(tr("None of these tracks are available in your region"));
        }
        self.ask(|p| match next {
            true => p.play_next(songs),
            false => p.add_to_queue(songs),
        });
        self.say(&match (n, next) {
            (1, true) => named(tr("“{title}” will play next"), &title),
            (1, false) => named(tr("Added “{title}” to the queue"), &title),
            _ => trn(
                "Added {n} track to the queue",
                "Added {n} tracks to the queue",
                n as u64,
            )
            .replace("{n}", &n.to_string()),
        });
    }

    pub async fn add_to_playlist(&self, id: String, title: String, songs: Vec<u64>) {
        if songs.is_empty() {
            return self.say(tr("There's nothing to play here"));
        }
        let (api, to, n) = (self.api.clone(), id.clone(), songs.len());
        match runtime::spawn(async move { api.add_to_playlist(&to, &songs).await }).await {
            Ok(()) => {
                let words = match n {
                    1 => tr("Added to “{title}”").to_owned(),
                    _ => trn(
                        "Added {n} track to “{title}”",
                        "Added {n} tracks to “{title}”",
                        n as u64,
                    )
                    .replace("{n}", &n.to_string()),
                };
                self.offer(named(&words, &title), Self::opens(&id, &title));
                self.changed(&id).await;
            }
            Err(err) => self.problem(&named(tr("Couldn't add to “{title}”"), &title), &err),
        }
    }

    /// Makes a playlist, and puts songs in it if there are any. Whether it is there now.
    pub async fn create_playlist(&self, about: About, songs: Vec<u64>) -> bool {
        let (api, wanted) = (self.api.clone(), about.clone());
        let made = runtime::spawn(async move {
            api.create_playlist(&wanted.title, &wanted.description)
                .await
        });
        let id = match made.await {
            Ok(playlist) => playlist.uuid,
            Err(err) => {
                self.problem(tr("Couldn't create the playlist"), &err);
                return false;
            }
        };
        // From here on it exists: what fails is told, but asking again would make another.
        self.offer(
            named(tr("Created “{title}”"), &about.title),
            Self::opens(&id, &about.title),
        );
        if about.public {
            self.publish(&id, true).await;
        }
        if !songs.is_empty() {
            let (api, to) = (self.api.clone(), id.clone());
            let added = runtime::spawn(async move { api.add_to_playlist(&to, &songs).await }).await;
            if let Err(err) = added {
                self.problem(&named(tr("Couldn't add to “{title}”"), &about.title), &err);
            }
        }
        self.changed(&id).await;
        true
    }

    /// Whether the playlist is now as asked.
    pub async fn edit_playlist(&self, id: String, before: About, after: About) -> bool {
        if before == after {
            return true;
        }
        let (api, to) = (self.api.clone(), id.clone());
        let done: Result<()> = runtime::spawn(async move {
            if (&before.title, &before.description) != (&after.title, &after.description) {
                api.edit_playlist(&to, &after.title, &after.description)
                    .await?;
            }
            if before.public != after.public {
                api.set_playlist_public(&to, after.public).await?;
            }
            Ok(())
        })
        .await;
        match &done {
            Ok(()) => self.say(tr("Playlist updated")),
            Err(err) => self.problem(tr("Couldn't update the playlist"), err),
        }
        // Half of it may have been done.
        self.changed(&id).await;
        done.is_ok()
    }

    async fn publish(&self, id: &str, public: bool) -> bool {
        let (api, to) = (self.api.clone(), id.to_owned());
        let done = runtime::spawn(async move { api.set_playlist_public(&to, public).await }).await;
        if let Err(err) = &done {
            self.problem(tr("Couldn't change the playlist's visibility"), err);
        }
        done.is_ok()
    }

    pub async fn set_public(&self, id: String, public: bool) {
        if self.publish(&id, public).await {
            self.say(match public {
                true => tr("The playlist is now public"),
                false => tr("The playlist is now private"),
            });
            self.changed(&id).await;
        }
    }

    pub async fn delete_playlist(&self, id: String, title: String) {
        let (api, to) = (self.api.clone(), id.clone());
        match runtime::spawn(async move { api.delete_playlist(&to).await }).await {
            Ok(()) => {
                self.say(&named(tr("Deleted “{title}”"), &title));
                self.changed(&id).await;
            }
            Err(err) => self.problem(tr("Couldn't delete the playlist"), &err),
        }
    }
}

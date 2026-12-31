//! Swell's preferences, which are the same for both its interfaces.

use gpui::{Context, SharedString};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use super::{Known, Line, Panel, Store, Topic, Trail, act, button, cache_dir, check};
use crate::{
    house::House,
    i18n::{self, tr},
    link::Ask,
    playback::{self, MAX_CROSSFADE_SECS},
    player::Offer,
    runtime,
    session::LoginFlow,
    settings::{Normalization, QualityPreference, Settings},
    update, updates,
};

impl Store {
    const ALL: [Self; 3] = [Self::Covers, Self::Library, Self::Audio];

    fn name(self) -> &'static str {
        match self {
            Self::Covers => tr("Cover Cache"),
            Self::Library => tr("Library Cache"),
            Self::Audio => tr("Audio Cache"),
        }
    }

    pub(super) fn question(self) -> &'static str {
        match self {
            Self::Covers => tr("Clear the Cover Cache?"),
            Self::Library => tr("Clear the Library Cache?"),
            Self::Audio => tr("Clear the Audio Cache?"),
        }
    }

    fn consequence(self) -> &'static str {
        match self {
            Self::Covers => tr("Artwork is downloaded again as you browse."),
            Self::Library => {
                tr("Pages are loaded again from TIDAL. Your collection is not affected.")
            }
            Self::Audio => {
                tr("The first seconds of upcoming tracks are downloaded again as you listen.")
            }
        }
    }

    /// What is said once it is empty, and if it could not be.
    fn outcome(self) -> (&'static str, &'static str) {
        match self {
            Self::Covers => (
                tr("Cover Cache cleared"),
                tr("Couldn’t clear the Cover Cache"),
            ),
            Self::Library => (
                tr("Library Cache cleared"),
                tr("Couldn’t clear the Library Cache"),
            ),
            Self::Audio => (
                tr("Audio Cache cleared"),
                tr("Couldn’t clear the Audio Cache"),
            ),
        }
    }

    fn paths(self) -> Vec<PathBuf> {
        let dir = cache_dir();
        match self {
            Self::Covers => vec![dir.join("covers")],
            Self::Library => ["", "-wal", "-shm"]
                .map(|end| dir.join(format!("library.sqlite3{end}")))
                .into(),
            Self::Audio => vec![playback::audio_cache_dir()],
        }
    }
}

/// Bytes used by a file or a whole folder.
fn size_of(path: &Path) -> u64 {
    let Ok(about) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if !about.is_dir() {
        return about.len();
    }
    let inside = std::fs::read_dir(path).into_iter().flatten().flatten();
    inside.map(|entry| size_of(&entry.path())).sum()
}

fn seconds(n: u32) -> String {
    match n {
        0 => tr("Off").to_owned(),
        n => tr("{n} s").replace("{n}", &n.to_string()),
    }
}

fn normalization_name(how: Normalization) -> &'static str {
    match how {
        Normalization::Off => tr("Off"),
        Normalization::Track => tr("Track"),
        Normalization::Album => tr("Album"),
    }
}

/// The names of the outputs that GStreamer can see.
pub(super) fn audio_sinks() -> Vec<String> {
    use gst::prelude::*;
    if gst::init().is_err() {
        return Vec::new();
    }
    let monitor = gst::DeviceMonitor::new();
    monitor.add_filter(Some("Audio/Sink"), None);
    if monitor.start().is_err() {
        return Vec::new();
    }
    let mut names = Vec::new();
    for device in monitor.devices() {
        let name = device.display_name().to_string();
        if !names.contains(&name) {
            names.push(name);
        }
    }
    monitor.stop();
    names
}

impl Panel {
    pub(super) fn measure(&mut self, cx: &mut Context<Self>) {
        let sizes = runtime::spawn(async {
            let sizes =
                || Store::ALL.map(|store| store.paths().iter().map(|path| size_of(path)).sum());
            Ok(tokio::task::spawn_blocking(sizes).await?)
        });
        self.ask(sizes, "could not measure the caches", Known::Sizes, cx);
    }

    fn by_browser(&self) -> bool {
        (self.swell.as_ref()).is_some_and(|swell| swell.api.flow == LoginFlow::Pkce)
    }

    /// The qualities that this way of signing in allows.
    fn quality_names(&self) -> Vec<(&'static str, QualityPreference)> {
        let best = (tr("Hi-Res Lossless"), QualityPreference::Best);
        let mut all = vec![
            (tr("Lossless"), QualityPreference::Lossless),
            (tr("High"), QualityPreference::High),
            (tr("Low"), QualityPreference::Low),
        ];
        if self.by_browser() {
            all.insert(0, best);
        }
        all
    }

    fn quality(&self) -> (&'static str, QualityPreference) {
        let names = self.quality_names();
        let wanted = self.settings.get().quality;
        let found = names.iter().find(|(_, quality)| *quality == wanted);
        *found.unwrap_or(&names[0])
    }

    pub(super) fn preferences(&self, cx: &gpui::App) -> Vec<Line> {
        let now = self.settings.get();
        let switch =
            |title: &'static str, more: &'static str, on, set: fn(&mut Settings, bool)| Line::Do {
                title: title.into(),
                more: more.into(),
                trail: Trail::Switch(on),
                act: act(move |this, _, cx| {
                    this.set(|s| set(s, !on));
                    cx.notify();
                }),
            };
        let choice =
            |title: &'static str, more: &'static str, value: SharedString, topic| Line::Do {
                title: title.into(),
                more: more.into(),
                trail: Trail::Value(value),
                act: Self::go(topic),
            };
        let sizes = match &self.level().known {
            Known::Sizes(sizes) => Some(*sizes),
            _ => None,
        };
        let hires = match self.by_browser() {
            true => "",
            false => tr("Hi-Res Lossless requires browser sign-in"),
        };
        let device = now.output_device.clone();
        let mut lines = vec![
            Line::Head(tr("Playback").into()),
            choice(
                tr("Streaming Quality"),
                hires,
                self.quality().0.into(),
                Topic::Quality,
            ),
            choice(
                tr("Volume Normalisation"),
                tr("Off keeps the output bit-perfect"),
                normalization_name(now.normalization).into(),
                Topic::Normalization,
            ),
            switch(tr("Gapless Playback"), "", now.gapless, |s, on| {
                s.gapless = on
            }),
            choice(
                tr("Crossfade"),
                "",
                seconds(now.crossfade_secs).into(),
                Topic::Crossfade,
            ),
            switch(
                tr("Smooth Transitions"),
                tr("Short fades when pausing, seeking and skipping"),
                now.fade_transitions,
                |s, on| s.fade_transitions = on,
            ),
            choice(
                tr("Output Device"),
                "",
                device.unwrap_or_else(|| tr("System Default").into()).into(),
                Topic::Output,
            ),
            Line::Head(tr("Behaviour").into()),
            switch(
                tr("Run in Background"),
                tr("Keep playing when the window is closed"),
                now.background,
                |s, on| s.background = on,
            ),
            switch(
                tr("Track Change Notifications"),
                tr("When the window is not focused"),
                now.notifications,
                |s, on| s.notifications = on,
            ),
            switch(
                tr("Restore Queue on Start"),
                "",
                now.restore_session,
                |s, on| s.restore_session = on,
            ),
            choice(
                tr("Language"),
                "",
                language_name(&now.language).into(),
                Topic::Language,
            ),
        ];
        if update::enabled() {
            let on = now.check_updates;
            lines.push(Line::Head(tr("Updates").into()));
            lines.push(Line::Do {
                title: tr("Check for Updates").into(),
                more: updates::policy().into(),
                trail: Trail::Switch(on),
                act: act(move |this, _, cx| {
                    this.settings.update(|s| s.check_updates = !on);
                    cx.notify();
                }),
            });
        }
        if update::enabled() && now.check_updates {
            let status = &cx.global::<House>().updates;
            let offer = status.offer().map_or(tr("Check Now"), |offer| offer.name());
            lines.push(Line::Do {
                title: status.describe().into(),
                more: "".into(),
                trail: Trail::Value(if status.is_busy() { "" } else { offer }.into()),
                act: act(|_, _, cx| match cx.global::<House>().updates.offer() {
                    Some(offer) => offer.take(cx),
                    None => House::ask(Ask::CheckUpdates, cx),
                }),
            });
        }
        lines.push(Line::Head(tr("Storage").into()));
        lines.extend(Store::ALL.iter().enumerate().map(|(i, store)| {
            let size = sizes.map(|sizes| gtk::glib::format_size(sizes[i]).to_string());
            let size = size.unwrap_or_else(|| tr("Calculating…").to_owned());
            choice(store.name(), "", size.into(), Topic::Clear(*store))
        }));
        let (how, quality) = match self.by_browser() {
            true => (
                tr("Signed in with the browser"),
                tr("Up to Hi-Res Lossless"),
            ),
            false => (
                tr("Signed in with a device code"),
                tr("Up to Lossless (16-bit/44.1 kHz)"),
            ),
        };
        lines.extend([
            Line::Head(tr("Account").into()),
            Line::Pair(how.into(), quality.into()),
            choice(
                tr("Blocked Artists"),
                tr("Skipped in radios and mixes."),
                "".into(),
                Topic::Blocked,
            ),
            super::entry(super::bare(tr("Sign _Out…")), Self::go(Topic::SignOut)),
        ]);
        lines
    }

    pub(super) fn qualities(&self) -> Vec<Line> {
        let now = self.quality().1;
        let names = self.quality_names().into_iter();
        names
            .map(|(name, quality)| {
                let set = act(move |this, window, cx| {
                    this.set(|s| s.quality = quality);
                    this.back(window, cx);
                });
                check(name, quality == now, set)
            })
            .collect()
    }

    pub(super) fn normalizations(&self) -> Vec<Line> {
        let now = self.settings.get().normalization;
        let all = [
            Normalization::Off,
            Normalization::Track,
            Normalization::Album,
        ];
        let line = |how| {
            let set = act(move |this, window, cx| {
                this.set(|s| s.normalization = how);
                this.back(window, cx);
            });
            check(normalization_name(how), how == now, set)
        };
        let mut lines: Vec<_> = all.map(line).into();
        lines.push(Line::Words(tr("Off keeps the output bit-perfect").into()));
        lines
    }

    pub(super) fn crossfades(&self) -> Vec<Line> {
        let now = self.settings.get().crossfade_secs;
        let line = |n| {
            let set = act(move |this, window, cx| {
                this.set(|s| s.crossfade_secs = n);
                this.back(window, cx);
            });
            check(seconds(n), n == now, set)
        };
        let why = tr(
            "Overlapping tracks are mixed, so those seconds are not bit-perfect; consecutive album tracks stay gapless",
        );
        let mut lines = vec![Line::Words(why.into())];
        lines.extend((0..=MAX_CROSSFADE_SECS).map(line));
        lines
    }

    pub(super) fn outputs(&self) -> Vec<Line> {
        let now = self.settings.get().output_device;
        let line = |device: Option<String>| {
            let name = device
                .clone()
                .unwrap_or_else(|| tr("System Default").into());
            let chosen = device == now;
            let set = act(move |this, window, cx| {
                this.set(|s| s.output_device = device.clone());
                this.back(window, cx);
            });
            check(name, chosen, set)
        };
        let mut all = vec![None];
        // The chosen one is offered even while it is unplugged.
        all.extend(now.clone().map(Some));
        let mut waiting = true;
        match &self.level().known {
            Known::Devices(found) => {
                waiting = false;
                let other = |name: &&String| now.as_ref() != Some(name);
                all.extend(found.iter().filter(other).cloned().map(Some));
            }
            Known::Failed(_) => waiting = false,
            _ => {}
        }
        let mut lines: Vec<_> = all.into_iter().map(line).collect();
        if waiting {
            lines.push(Line::Words(tr("Loading…").into()));
        }
        lines
    }

    pub(super) fn languages(&self) -> Vec<Line> {
        let now = self.settings.get().language;
        let all = std::iter::once(("auto", tr("Automatic"))).chain(i18n::languages());
        all.map(|(code, name)| {
            let set = act(move |this, window, cx| {
                this.set(|s| s.language = code.to_owned());
                if code != i18n::preference()
                    && let Some(swell) = &this.swell
                {
                    let words = tr("Restart Swell to change the language");
                    swell.offer(words.to_owned(), Offer::Restart);
                }
                this.back(window, cx);
            });
            check(name, code == now, set)
        })
        .collect()
    }

    // ---- What asks first --------------------------------------------------------------

    pub(super) fn clear(&self, store: Store) -> Vec<Line> {
        let clear = act(move |this, window, cx| this.empty(store, window, cx));
        vec![
            Line::Words(store.consequence().into()),
            button(tr("_Clear"), true, clear),
            button(
                tr("_Cancel"),
                false,
                act(|this, window, cx| this.back(window, cx)),
            ),
        ]
    }

    fn empty(&mut self, store: Store, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let Some(swell) = self.swell.clone() else {
            return;
        };
        self.back(window, cx);
        let api = swell.api.clone();
        let desk = cx.global::<House>().desk.clone();
        let emptied = runtime::spawn(async move {
            match store {
                Store::Covers => {
                    let folder = cache_dir().join("covers");
                    match tokio::fs::remove_dir_all(folder).await {
                        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.into()),
                        _ => Ok(()),
                    }
                }
                Store::Library => match api.cache().await {
                    Some(cache) => cache.prune(Duration::ZERO).await,
                    None => Ok(()),
                },
                Store::Audio => desk.clear_audio().await,
            }
        });
        cx.spawn(async move |this, cx| {
            let (done, failed) = store.outcome();
            match emptied.await {
                Ok(()) => swell.say(done),
                Err(err) => swell.problem(failed, &err),
            }
            let _ = this.update(cx, |this, cx| {
                if *this.topic() == Topic::Preferences {
                    this.measure(cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn sign_out(&self) -> Vec<Line> {
        let words = tr(
            "You will need to sign in again to listen. Your library cached on this computer is deleted.",
        );
        vec![
            Line::Words(words.into()),
            button(
                tr("_Sign Out"),
                true,
                act(|_, _, cx| cx.defer(|cx| House::leave(None, cx))),
            ),
            button(
                tr("_Cancel"),
                false,
                act(|this, window, cx| this.back(window, cx)),
            ),
        ]
    }

    // ---- Blocked artists ----------------------------------------------------------------

    pub(super) fn blocked(&self) -> Vec<Line> {
        let artists = match &self.level().known {
            Known::Artists(artists) => artists,
            Known::Failed(why) => return vec![Line::Bad(why.clone())],
            _ => return vec![Line::Words(tr("Loading…").into())],
        };
        let words = match artists.is_empty() {
            true => tr("Nothing blocked. Blocked artists are skipped in radios and mixes."),
            false => tr("Skipped in radios and mixes."),
        };
        let mut lines = vec![Line::Words(words.into())];
        lines.extend(artists.iter().map(|artist| {
            let (id, name) = (artist.id, artist.name.clone());
            Line::Do {
                title: name.clone().into(),
                more: "".into(),
                trail: Trail::Value(tr("Unblock").into()),
                act: act(move |this, _, cx| this.unblock(id, name.clone(), cx)),
            }
        }));
        lines
    }

    fn unblock(&mut self, id: u64, name: String, cx: &mut Context<Self>) {
        let Some(swell) = self.swell.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            if !swell.block(id, name, false).await {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                for level in &mut this.levels {
                    if let Known::Artists(artists) = &mut level.known {
                        artists.retain(|artist| artist.id != id);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn language_name(code: &str) -> &'static str {
    let found = i18n::languages().find(|(other, _)| *other == code);
    found.map_or(tr("Automatic"), |(_, name)| name)
}

impl crate::player::Swell {
    /// Keeps an artist out of radios and mixes, or lets them back in.
    pub async fn block(self: &std::rc::Rc<Self>, id: u64, name: String, blocked: bool) -> bool {
        let api = self.api.clone();
        let done = runtime::spawn(async move { api.set_artist_blocked(id, blocked).await }).await;
        match done {
            Ok(()) if blocked => {
                let (swell, words) = (self.clone(), tr("Blocked {name}").replace("{name}", &name));
                let undo = Offer::Undo(Box::new(move |_, cx| {
                    cx.spawn(async move |_, _| swell.block(id, name, false).await)
                        .detach();
                }));
                self.offer(words, undo);
            }
            Ok(()) => self.say(&tr("Unblocked {name}").replace("{name}", &name)),
            Err(err) => {
                self.problem(tr("Couldn't update blocked artists"), &err);
                return false;
            }
        }
        true
    }
}

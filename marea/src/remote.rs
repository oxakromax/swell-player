//! The player as the window sees it: asked for the same things, by the same names, though it
//! lives in another process.
//!
//! The window asks how the player is at every picture, so a copy is kept here. What changes the
//! queue or the volume changes the copy at once, as the player will; whatever the player then
//! says replaces it, unless something it has not heard of is still on its way.

use anyhow::{Result, anyhow};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};
use tokio::sync::{mpsc::UnboundedSender, oneshot};

use crate::{
    glue,
    link::{Act, Ask, Mirror, Now, Refusal},
    model::TrackInfo,
    playback::{Event, FormatDetails, PlayState, QueueSnapshot, SleepTimer, Source, queue::Queue},
    settings::{Repeat, Settings, Store},
    tidal::{self, Authz},
};

/// Says things to the player.
#[derive(Clone)]
pub struct Voice(UnboundedSender<Ask>);

impl Voice {
    pub fn new(asks: UnboundedSender<Ask>) -> Self {
        Self(asks)
    }

    pub fn say(&self, ask: Ask) {
        let _ = self.0.send(ask);
        // The player may be in this very thread.
        glue::poke();
    }
}

/// Questions that wait for their answer, from any thread.
pub struct Desk {
    voice: Voice,
    waiting: Mutex<Waiting>,
}

#[derive(Default)]
struct Waiting {
    last: u64,
    tokens: HashMap<u64, oneshot::Sender<Result<Authz, Refusal>>>,
    clearing: HashMap<u64, oneshot::Sender<Option<String>>>,
}

impl Desk {
    pub fn new(voice: Voice) -> Arc<Self> {
        Arc::new(Self {
            voice,
            waiting: Mutex::default(),
        })
    }

    fn with<T>(&self, change: impl FnOnce(&mut Waiting) -> T) -> T {
        change(&mut self.waiting.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Tokens newer than `stale`.
    pub async fn renew(&self, stale: String) -> Result<Authz> {
        let (answer, answered) = oneshot::channel();
        let id = self.with(|waiting| {
            waiting.last += 1;
            waiting.tokens.insert(waiting.last, answer);
            waiting.last
        });
        self.voice.say(Ask::Renew(id, stale));
        match answered.await {
            Ok(Ok(authz)) => Ok(authz),
            Ok(Err(Refusal::Expired)) => Err(tidal::Error::SessionExpired.into()),
            Ok(Err(Refusal::Other(why))) => Err(anyhow!(why)),
            Err(_) => Err(anyhow!("the player is gone")),
        }
    }

    pub fn renewed(&self, id: u64, tokens: Result<Authz, Refusal>) {
        if let Some(answer) = self.with(|waiting| waiting.tokens.remove(&id)) {
            let _ = answer.send(tokens);
        }
    }

    /// Empties the audio cache, which the player has open.
    pub async fn clear_audio(&self) -> Result<()> {
        let (answer, answered) = oneshot::channel();
        let id = self.with(|waiting| {
            waiting.last += 1;
            waiting.clearing.insert(waiting.last, answer);
            waiting.last
        });
        self.voice.say(Ask::ClearAudio(id));
        match answered.await {
            Ok(None) => Ok(()),
            Ok(Some(why)) => Err(anyhow!(why)),
            Err(_) => Err(anyhow!("the player is gone")),
        }
    }

    pub fn cleared(&self, id: u64, wrong: Option<String>) {
        if let Some(answer) = self.with(|waiting| waiting.clearing.remove(&id)) {
            let _ = answer.send(wrong);
        }
    }
}

pub struct Remote {
    voice: Voice,
    settings: Rc<Store>,
    /// The settings as the player has them, or will once it hears what was said.
    known: RefCell<Settings>,
    /// How many settings and acts were said.
    said: Cell<u64>,
    now: RefCell<Now>,
    /// When it was so.
    at: Cell<Instant>,
    queue: RefCell<Queue>,
    history: RefCell<Vec<TrackInfo>>,
    /// What the player said before it had heard everything.
    early: RefCell<Option<Mirror>>,
}

impl Remote {
    pub fn new(voice: Voice, settings: Rc<Store>) -> Rc<Self> {
        let this = Rc::new(Self {
            voice,
            known: RefCell::new(settings.get()),
            settings,
            said: Cell::new(0),
            now: RefCell::default(),
            at: Cell::new(Instant::now()),
            queue: RefCell::default(),
            history: RefCell::default(),
            early: RefCell::default(),
        });
        let weak = Rc::downgrade(&this);
        this.settings.connect_changed(move |settings| {
            let Some(this) = weak.upgrade() else { return };
            let changes = this.known.replace(settings.clone()).changes(settings);
            if !changes.is_empty() {
                this.count(Ask::Settings(changes));
            }
        });
        this
    }

    fn count(&self, ask: Ask) {
        self.said.set(self.said.get() + 1);
        self.voice.say(ask);
    }

    fn act(&self, act: Act) {
        self.count(Ask::Act(act));
    }

    /// Takes in how the player is; answers with what there is to tell about it.
    pub fn hear(&self, mirror: Mirror) -> Vec<Event> {
        let mirror = match self.early.take() {
            Some(mut early) => {
                early.then(mirror);
                early
            }
            None => mirror,
        };
        if mirror.heard < self.said.get() {
            self.early.replace(Some(mirror));
            return Vec::new();
        }
        self.now.replace(mirror.now);
        self.at.set(Instant::now());
        if let Some(line) = mirror.queue {
            let context = line
                .context
                .unwrap_or_else(|| self.queue.take().into_context());
            let snapshot = QueueSnapshot {
                context,
                ..line.outline
            };
            self.queue.replace(Queue::restore(snapshot, line.source));
            self.history.replace(line.history);
        }
        if let Some(settings) = mirror.settings {
            self.known.replace(settings.clone());
            self.settings.update(|s| *s = settings);
        }
        mirror.events
    }

    // ---- How it is ----------------------------------------------------------------

    pub fn state(&self) -> PlayState {
        self.now.borrow().state
    }

    fn since(&self) -> Duration {
        self.at.get().elapsed()
    }

    /// Seconds into the song, which go on by themselves between one word and the next.
    pub fn position(&self) -> Option<f64> {
        let now = self.now.borrow();
        let mut position = now.position?;
        if now.state == PlayState::Playing {
            position += self.since().as_secs_f64();
            if let Some(duration) = now.duration {
                position = position.min(duration);
            }
        }
        Some(position)
    }

    pub fn shuffle(&self) -> bool {
        self.now.borrow().shuffle
    }

    pub fn repeat(&self) -> Repeat {
        self.now.borrow().repeat
    }

    pub fn volume(&self) -> f64 {
        self.settings.get().volume
    }

    pub fn is_muted(&self) -> bool {
        self.settings.get().muted
    }

    pub fn format(&self) -> Option<String> {
        self.now.borrow().format.clone()
    }

    pub fn format_details(&self) -> Option<FormatDetails> {
        self.now.borrow().details.clone()
    }

    pub fn sleep_timer(&self) -> Option<SleepTimer> {
        self.now.borrow().sleep.map(|(timer, _)| timer)
    }

    pub fn sleep_timer_remaining(&self) -> Option<Duration> {
        let (timer, left) = self.now.borrow().sleep?;
        match timer {
            SleepTimer::After(_) => Some(left?.saturating_sub(self.since())),
            SleepTimer::EndOfTrack => {
                let duration = self.now.borrow().duration?;
                let left = duration - self.position().unwrap_or(0.0);
                Some(Duration::from_secs_f64(left.max(0.0)))
            }
        }
    }

    pub fn current(&self) -> Option<TrackInfo> {
        self.queue.borrow().current().cloned()
    }

    pub fn source(&self) -> Option<Source> {
        self.queue.borrow().source().cloned()
    }

    pub fn next_upcoming(&self) -> Option<TrackInfo> {
        self.queue.borrow().first_upcoming().cloned()
    }

    pub fn upcoming(&self) -> Vec<TrackInfo> {
        self.queue.borrow().upcoming()
    }

    pub fn history(&self) -> Vec<TrackInfo> {
        self.history.borrow().clone()
    }

    pub fn snapshot_queue(&self) -> QueueSnapshot {
        self.queue.borrow().snapshot()
    }

    // ---- What is asked of it --------------------------------------------------------

    pub fn play_tracks(&self, songs: Vec<TrackInfo>, from: usize, source: Source) {
        self.act(Act::Play {
            songs,
            from,
            source,
        });
    }

    pub fn toggle(&self) {
        self.act(Act::Toggle);
    }

    pub fn next(&self) {
        self.act(Act::Next);
    }

    pub fn previous(&self) {
        self.act(Act::Previous);
    }

    pub fn seek(&self, to: f64) {
        let position = self.position();
        self.now.borrow_mut().position = position.map(|_| to);
        self.at.set(Instant::now());
        self.act(Act::Seek(to));
    }

    pub fn set_volume(&self, volume: f64) {
        self.settings.update(|s| s.volume = volume.clamp(0.0, 1.0));
    }

    pub fn set_muted(&self, muted: bool) {
        self.settings.update(|s| s.muted = muted);
    }

    pub fn set_shuffle(&self, shuffle: bool) {
        self.now.borrow_mut().shuffle = shuffle;
        self.act(Act::Shuffle(shuffle));
    }

    pub fn set_repeat(&self, repeat: Repeat) {
        self.now.borrow_mut().repeat = repeat;
        self.act(Act::Repeat(repeat));
    }

    pub fn set_sleep_timer(&self, timer: Option<SleepTimer>) {
        // Kept with the instant the rest was told, so what has passed since is added.
        let since = self.since();
        self.now.borrow_mut().sleep = timer.map(|timer| match timer {
            SleepTimer::After(time) => (timer, Some(time + since)),
            SleepTimer::EndOfTrack => (timer, None),
        });
        self.act(Act::Sleep(timer));
    }

    pub fn jump_to(&self, index: usize) {
        self.act(Act::Jump(index));
    }

    pub fn play_next(&self, songs: Vec<TrackInfo>) {
        self.queue.borrow_mut().play_next(songs.clone());
        self.act(Act::PlayNext(songs));
    }

    pub fn add_to_queue(&self, songs: Vec<TrackInfo>) {
        self.queue.borrow_mut().add_to_queue(songs.clone());
        self.act(Act::Add(songs));
    }

    pub fn remove(&self, index: usize) {
        self.queue.borrow_mut().remove(index);
        self.act(Act::Remove(index));
    }

    pub fn move_item(&self, from: usize, to: usize) {
        self.queue.borrow_mut().move_item(from, to);
        self.act(Act::Move(from, to));
    }

    pub fn clear_upcoming(&self) {
        self.queue.borrow_mut().clear_upcoming();
        self.act(Act::Clear);
    }

    pub fn restore_queue(&self, snapshot: QueueSnapshot) {
        self.queue.borrow_mut().undo_clear(snapshot.clone());
        self.act(Act::Restore(snapshot));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::Line;
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    fn songs(ids: impl IntoIterator<Item = u64>) -> Vec<TrackInfo> {
        let song = |id| TrackInfo {
            id,
            available: true,
            ..TrackInfo::default()
        };
        ids.into_iter().map(song).collect()
    }

    fn remote() -> (Rc<Remote>, UnboundedReceiver<Ask>) {
        let (asks, asked) = unbounded_channel();
        (Remote::new(Voice::new(asks), Store::load_only()), asked)
    }

    /// The queue as a player would tell it.
    fn told(queue: &Queue, whole: bool, heard: u64) -> Mirror {
        Mirror {
            heard,
            queue: Some(Line {
                context: whole.then(|| queue.context().to_vec()),
                outline: queue.outline(),
                source: queue.source().cloned(),
                history: queue.history(),
            }),
            events: vec![Event::Queue],
            ..Mirror::default()
        }
    }

    fn ids(remote: &Remote) -> Vec<u64> {
        remote.upcoming().iter().map(|song| song.id).collect()
    }

    #[test]
    fn what_was_asked_is_seen_at_once_and_late_news_do_not_undo_it() {
        let (remote, mut asked) = remote();
        let source = Source {
            title: "Lista".into(),
            target: None,
        };
        let mut there = Queue::default();
        there.set_context(songs(1..=5), 0, source);
        assert_eq!(remote.hear(told(&there, true, 0)).len(), 1);
        assert_eq!(ids(&remote), [2, 3, 4, 5]);

        remote.remove(0);
        remote.play_next(songs([9]));
        assert_eq!(ids(&remote), [9, 3, 4, 5]);
        // Said before the player heard of either: it waits, events and all.
        assert!(remote.hear(told(&there, false, 0)).is_empty());
        assert_eq!(ids(&remote), [9, 3, 4, 5]);

        for _ in 0..2 {
            match asked.try_recv() {
                Ok(Ask::Act(Act::Remove(at))) => there.remove(at),
                Ok(Ask::Act(Act::PlayNext(songs))) => there.play_next(songs),
                _ => panic!("not what was asked"),
            }
        }
        there.advance(true);
        // The context did not travel again, and is still here.
        assert_eq!(remote.hear(told(&there, false, 2)).len(), 2);
        assert_eq!(remote.current().unwrap().id, 9);
        assert_eq!(ids(&remote), [3, 4, 5]);
        assert_eq!(remote.history()[0].id, 1);
    }

    #[test]
    fn settings_go_once_and_do_not_come_back_as_new() {
        let (remote, mut asked) = remote();
        let volume = remote.volume();
        remote.set_volume(volume / 2.0);
        let Ok(Ask::Settings(changes)) = asked.try_recv() else {
            panic!("the volume was not said");
        };
        assert_eq!(changes.len(), 1);
        let mut settings = remote.settings.get();
        settings.gapless = !settings.gapless;
        remote.hear(Mirror {
            heard: 1,
            settings: Some(settings.clone()),
            ..Mirror::default()
        });
        assert_eq!(remote.settings.get(), settings);
        assert!(asked.try_recv().is_err());
    }

    #[test]
    fn the_song_goes_on_between_one_word_and_the_next() {
        let (remote, _asked) = remote();
        let now = |state| Mirror {
            now: Now {
                state,
                position: Some(10.0),
                duration: Some(10.01),
                sleep: Some((SleepTimer::EndOfTrack, None)),
                ..Now::default()
            },
            ..Mirror::default()
        };
        remote.hear(now(PlayState::Paused));
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(remote.position(), Some(10.0));
        remote.hear(now(PlayState::Playing));
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(remote.position(), Some(10.01));
        assert_eq!(remote.sleep_timer_remaining(), Some(Duration::ZERO));
    }
}

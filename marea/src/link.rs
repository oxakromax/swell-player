//! What the window and the player say to each other.
//!
//! The music is carried by a small process that stays; the window lives in another one, which
//! ends when it is closed and takes everything that was drawn with it. They talk through the
//! window's standard input and output, one message a line. On macOS both live in one process
//! and the very same messages go through channels.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    io::{BufRead, BufReader, BufWriter, Read, Write},
    thread::{self, JoinHandle},
    time::Duration,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::{
    model::TrackInfo,
    playback::{Event, FormatDetails, PlayState, QueueSnapshot, SleepTimer, Source},
    session::StoredSession,
    settings::{Changes, Repeat, Settings},
    tidal::{Authz, pages::Target},
    updates::Status,
};

/// What makes this program the window of another one.
pub const WINDOW: &str = "--window";

/// What the window says. It carries the session, so it is never printed.
#[derive(Serialize, Deserialize)]
pub enum Ask {
    /// It can be seen.
    Open,
    /// It was closed.
    Closed,
    Focused(bool),
    /// Someone has signed in, and the keyring has the session.
    Enter(StoredSession),
    /// Signs out, and why if nobody asked for it.
    Leave(Option<String>),
    Quit {
        again: bool,
    },
    Settings(Changes),
    Act(Act),
    CheckUpdates,
    /// Asks for tokens newer than this one.
    Renew(u64, String),
    ClearAudio(u64),
    /// The last thing it says.
    Bye,
}

/// What is asked of the player.
#[derive(Serialize, Deserialize)]
pub enum Act {
    Play {
        songs: Vec<TrackInfo>,
        from: usize,
        source: Source,
    },
    PlayNext(Vec<TrackInfo>),
    Add(Vec<TrackInfo>),
    Toggle,
    Next,
    Previous,
    Seek(f64),
    Shuffle(bool),
    Repeat(Repeat),
    Sleep(Option<SleepTimer>),
    Jump(usize),
    Remove(usize),
    Move(usize, usize),
    Clear,
    Restore(QueueSnapshot),
}

/// What the player says. The same about printing it.
#[derive(Serialize, Deserialize)]
pub enum Told {
    Seat(Seat),
    Mirror(Box<Mirror>),
    Say(String),
    Raise,
    Links(Vec<Target>),
    Quit,
    Renewed(u64, Result<Authz, Refusal>),
    /// The audio cache is empty, or why it is not.
    Cleared(u64, Option<String>),
    Updates(Status),
    /// The newer version is worth a word.
    Announce,
}

/// Whether there is a session.
#[derive(Clone, Serialize, Deserialize)]
pub enum Seat {
    Opening,
    In(StoredSession),
    /// Nobody is signed in, and why if something went wrong.
    Out(Option<String>),
}

/// Why there are no newer tokens.
#[derive(Debug, Serialize, Deserialize)]
pub enum Refusal {
    Expired,
    Other(String),
}

/// How the player is, for a window that asks at every moment.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Mirror {
    /// How many settings and acts had been heard: with some still on their way, it is late.
    pub heard: u64,
    pub now: Now,
    /// Only what has changed.
    pub settings: Option<Settings>,
    pub queue: Option<Line>,
    /// What there is to tell once all of it is known.
    pub events: Vec<Event>,
}

impl Mirror {
    /// Adds a later one.
    pub fn then(&mut self, later: Self) {
        self.heard = later.heard;
        self.now = later.now;
        self.settings = later.settings.or(self.settings.take());
        self.queue = match (self.queue.take(), later.queue) {
            (Some(before), Some(mut queue)) => {
                queue.context = queue.context.or(before.context);
                Some(queue)
            }
            (before, queue) => queue.or(before),
        };
        self.events.extend(later.events);
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Now {
    pub state: PlayState,
    pub position: Option<f64>,
    pub duration: Option<f64>,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub format: Option<String>,
    pub details: Option<FormatDetails>,
    pub sleep: Option<(SleepTimer, Option<Duration>)>,
}

/// The queue. A context may be thousands of songs, so it only travels when it changes.
#[derive(Clone, Serialize, Deserialize)]
pub struct Line {
    pub context: Option<Vec<TrackInfo>>,
    pub outline: QueueSnapshot,
    pub source: Option<Source>,
    pub history: Vec<TrackInfo>,
}

/// The window's end.
pub struct Link {
    pub asks: UnboundedSender<Ask>,
    pub told: UnboundedReceiver<Told>,
}

/// The player's end.
pub struct Post {
    pub told: UnboundedSender<Told>,
    pub asks: UnboundedReceiver<Ask>,
}

/// Both ends, within one process.
pub fn pair() -> (Link, Post) {
    let (asks, asked) = unbounded_channel();
    let (tell, told) = unbounded_channel();
    (
        Link { asks, told },
        Post {
            told: tell,
            asks: asked,
        },
    )
}

/// A message, of which one may be the last.
trait Message {
    fn is_last(&self) -> bool {
        false
    }
}

impl Message for Told {}

impl Message for Ask {
    fn is_last(&self) -> bool {
        matches!(self, Self::Bye)
    }
}

/// The window's end in a process of its own. The thread ends once [`Ask::Bye`] has gone.
pub fn inherited() -> (Link, JoinHandle<()>) {
    let (link, post) = pair();
    let writing = carry(std::io::stdin(), std::io::stdout(), post.told, post.asks);
    (link, writing)
}

/// The player's end, given the window's standard output and input.
pub fn across(from: impl Read + Send + 'static, to: impl Write + Send + 'static) -> Post {
    let (link, post) = pair();
    carry(from, to, link.asks, link.told);
    post
}

/// Carries what is said both ways, off the threads that say it.
fn carry<In, Out>(
    from: impl Read + Send + 'static,
    to: impl Write + Send + 'static,
    heard: UnboundedSender<In>,
    said: UnboundedReceiver<Out>,
) -> JoinHandle<()>
where
    In: DeserializeOwned + Send + 'static,
    Out: Message + Serialize + Send + 'static,
{
    let start = |name: &str| thread::Builder::new().name(name.into());
    start("link-read")
        .spawn(move || read(from, &heard))
        .expect("a thread can be started");
    start("link-write")
        .spawn(move || write(to, said))
        .expect("a thread can be started")
}

fn read<T: DeserializeOwned>(from: impl Read, heard: &UnboundedSender<T>) {
    let mut from = BufReader::new(from);
    loop {
        // A new one each time: a whole collection may come in one line.
        let mut line = Vec::new();
        match from.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        match serde_json::from_slice(&line) {
            Ok(message) => {
                if heard.send(message).is_err() {
                    return;
                }
            }
            // Some library may have written there. What it says stays out of the log.
            Err(err) => log::warn!("a message was not understood ({:?})", err.classify()),
        }
    }
}

fn write<T: Message + Serialize>(to: impl Write, mut said: UnboundedReceiver<T>) {
    let mut to = BufWriter::new(to);
    while let Some(message) = said.blocking_recv() {
        if let Err(err) = serde_json::to_writer(&mut to, &message) {
            if err.is_io() {
                return;
            }
            log::warn!("a message could not be written: {err}");
        }
        let sent = to.write_all(b"\n").and_then(|()| to.flush());
        if sent.is_err() || message.is_last() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_arrive_whole_and_what_is_not_one_is_skipped() {
        let (from, mut to) = std::io::pipe().unwrap();
        let (from_player, to_window) = std::io::pipe().unwrap();
        let mut post = across(from, to_window);
        to.write_all(b"libfoo: hello\n\"Open\"\n").unwrap();
        assert!(matches!(post.asks.blocking_recv(), Some(Ask::Open)));
        let song = TrackInfo {
            title: "Línea\nnueva".into(),
            ..TrackInfo::default()
        };
        let asked = Ask::Act(Act::PlayNext(vec![song.clone()]));
        writeln!(to, "{}", serde_json::to_string(&asked).unwrap()).unwrap();
        let Some(Ask::Act(Act::PlayNext(songs))) = post.asks.blocking_recv() else {
            panic!("not what was said");
        };
        assert_eq!(songs, [song]);
        // The window goes: the player hears that nothing more comes.
        drop(to);
        assert!(post.asks.blocking_recv().is_none());

        post.told.send(Told::Raise).unwrap();
        drop(post);
        let mut all = String::new();
        BufReader::new(from_player)
            .read_to_string(&mut all)
            .unwrap();
        assert_eq!(all, "\"Raise\"\n");
    }

    #[test]
    fn a_context_is_not_lost_between_two_mirrors() {
        let line = |context: Option<Vec<TrackInfo>>, next| Line {
            context,
            outline: QueueSnapshot {
                next,
                ..QueueSnapshot::default()
            },
            source: None,
            history: Vec::new(),
        };
        let mut first = Mirror {
            queue: Some(line(Some(vec![TrackInfo::default()]), 1)),
            settings: Some(Settings::default()),
            events: vec![Event::Queue],
            ..Mirror::default()
        };
        first.then(Mirror {
            heard: 3,
            queue: Some(line(None, 2)),
            events: vec![Event::Options],
            ..Mirror::default()
        });
        assert_eq!(first.heard, 3);
        assert_eq!(first.events.len(), 2);
        assert!(first.settings.is_some());
        let queue = first.queue.unwrap();
        assert_eq!(queue.outline.next, 2);
        assert_eq!(queue.context.unwrap().len(), 1);
    }
}

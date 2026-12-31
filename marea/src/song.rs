//! A song as the window shows it, and its lyrics.

use gpui::SharedString;
use std::sync::Arc;

use crate::{covers::Picture, i18n::tr, model::TrackInfo, tidal::models::Lyrics};

/// Lines are lit a moment early: reading takes a while.
const LEAD: f32 = 0.2;

pub struct Song {
    pub id: u64,
    pub title: SharedString,
    pub artists: SharedString,
    pub seconds: f32,
    /// Which cover it wears; empty if it has none.
    pub cover: SharedString,
    pub info: TrackInfo,
}

impl PartialEq for Song {
    fn eq(&self, other: &Self) -> bool {
        // What is said while no song plays has no id of its own.
        self.id == other.id
            && (self.id != 0 || (&self.title, &self.artists) == (&other.title, &other.artists))
    }
}

impl Song {
    pub fn new(info: TrackInfo) -> Arc<Self> {
        Arc::new(Self {
            id: info.id,
            title: info.title.clone().into(),
            artists: info.artist_names().into(),
            seconds: info.duration as f32,
            cover: info.cover.clone().unwrap_or_default().into(),
            info,
        })
    }

    /// What there is when nothing plays.
    pub fn nothing() -> Arc<Self> {
        Self::saying(
            tr("Nothing Playing"),
            tr("Pick something from your collection."),
        )
    }

    pub fn saying(title: &'static str, more: impl Into<SharedString>) -> Arc<Self> {
        Arc::new(Self {
            id: 0,
            title: title.into(),
            artists: more.into(),
            seconds: 0.0,
            cover: SharedString::default(),
            info: TrackInfo::default(),
        })
    }

    pub fn is_real(&self) -> bool {
        self.id != 0
    }

    pub fn picture(&self) -> Option<Picture> {
        (!self.cover.is_empty()).then(|| Picture::Cover(self.cover.to_string()))
    }
}

/// The words of a song.
#[derive(Default)]
pub struct Words {
    pub lines: Vec<SharedString>,
    /// When each line starts; empty if TIDAL only has the text.
    pub starts: Vec<f32>,
}

impl Words {
    pub fn new(lyrics: &Lyrics) -> Self {
        let timed = lyrics.subtitles.as_deref().map(parse).unwrap_or_default();
        if !timed.is_empty() {
            let (starts, lines) = timed.into_iter().unzip();
            return Self { lines, starts };
        }
        let text = lyrics.lyrics.as_deref().unwrap_or_default();
        Self {
            lines: text
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(|line| line.to_owned().into())
                .collect(),
            starts: Vec::new(),
        }
    }

    /// The line being sung; before the first one, a place above it.
    pub fn sung(&self, seconds: f32) -> f32 {
        let begun = self.starts.partition_point(|s| *s <= seconds + LEAD);
        begun as f32 - 1.0
    }
}

/// Lines such as `[01:02.30] words`, in order. An instrumental part has no words.
fn parse(text: &str) -> Vec<(f32, SharedString)> {
    let mut lines = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut times = Vec::new();
        while let Some((tag, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']'))
            && let Some(time) = time(tag)
        {
            times.push(time);
            rest = after.trim_start();
        }
        let words: SharedString = match rest.trim() {
            "" => "♪".into(),
            words => words.to_owned().into(),
        };
        lines.extend(times.into_iter().map(|time| (time, words.clone())));
    }
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    lines
}

fn time(tag: &str) -> Option<f32> {
    let (minutes, seconds) = tag.split_once(':')?;
    let minutes: u16 = minutes.trim().parse().ok()?;
    let seconds: f32 = seconds.trim().replace(',', ".").parse().ok()?;
    (0.0..60.0)
        .contains(&seconds)
        .then_some(minutes as f32 * 60.0 + seconds)
}

/// Breaks a line into the fewest rows that fit in `room`, given how wide a text is.
pub fn fold(line: &str, room: f32, wide: impl Fn(&str) -> f32) -> Vec<String> {
    let mut rows = vec![String::new()];
    for word in line.split_whitespace() {
        let row = rows.last_mut().expect("there is always a row");
        let longer = if row.is_empty() {
            word.to_owned()
        } else {
            format!("{row} {word}")
        };
        if row.is_empty() || wide(&longer) <= room {
            *row = longer;
        } else {
            rows.push(word.to_owned());
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timed_lines_are_read_in_order() {
        let words = Words::new(&Lyrics {
            subtitles: Some("[ar:X]\n[00:10.50][01:00.00] A coro\n[00:02,00] B\n[00:20.00]".into()),
            ..Default::default()
        });
        assert_eq!(words.starts, [2.0, 10.5, 20.0, 60.0]);
        assert_eq!(words.lines, ["B", "A coro", "♪", "A coro"]);
        assert_eq!(words.sung(0.0), -1.0);
        assert_eq!(words.sung(2.0), 0.0);
        assert_eq!(words.sung(19.0), 1.0);
        assert_eq!(words.sung(500.0), 3.0);
    }

    #[test]
    fn lyrics_without_times_have_no_false_ones() {
        let words = Words::new(&Lyrics {
            lyrics: Some("Uno\n\n Dos ".into()),
            ..Default::default()
        });
        assert_eq!(words.lines, ["Uno", "Dos"]);
        assert!(words.starts.is_empty());
    }

    #[test]
    fn long_lines_fold_between_words() {
        let wide = |text: &str| text.chars().count() as f32;
        assert_eq!(
            fold("una frase muy larga", 9.0, wide),
            ["una frase", "muy larga"]
        );
        assert_eq!(
            fold("inconstitucional sí", 5.0, wide),
            ["inconstitucional", "sí"]
        );
        assert_eq!(fold("", 5.0, wide), [""]);
    }
}

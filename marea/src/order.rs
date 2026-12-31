//! Which rows of a favourites page are shown, and in what order.

use std::cmp::Ordering;

use crate::{
    i18n::tr,
    lists::{List, Row},
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Sort {
    /// As TIDAL sends them.
    #[default]
    Added,
    Title,
    Artist,
    Album,
    Duration,
    Released,
}

impl Sort {
    /// The ways to sort a page; none if its order is its own.
    pub fn of(to: &List) -> &'static [Self] {
        match to {
            List::Favourites => &[
                Self::Added,
                Self::Title,
                Self::Artist,
                Self::Album,
                Self::Duration,
            ],
            List::Albums => &[Self::Added, Self::Title, Self::Artist, Self::Released],
            List::Artists | List::Mixes => &[Self::Added, Self::Title],
            _ => &[],
        }
    }

    pub fn name(self, to: &List) -> &'static str {
        match self {
            Self::Added => tr("Date Added"),
            Self::Title if *to == List::Artists => tr("Name"),
            Self::Title => tr("Title"),
            Self::Artist => tr("Artist"),
            Self::Album => tr("Album"),
            Self::Duration => tr("Duration"),
            Self::Released => tr("Release Date"),
        }
    }

    /// The latest comes first, but A comes before Z.
    pub fn starts_down(self) -> bool {
        matches!(self, Self::Added | Self::Released)
    }
}

pub fn filter_hint(to: &List) -> &'static str {
    match to {
        List::Albums => tr("Filter albums"),
        List::Artists => tr("Filter artists"),
        List::Mixes => tr("Filter mixes"),
        _ => tr("Filter tracks"),
    }
}

/// How a page is being looked at.
#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    pub sort: Sort,
    pub down: bool,
    /// What is typed to filter it, while the field is open.
    pub filter: Option<String>,
}

impl Default for Order {
    fn default() -> Self {
        Self {
            sort: Sort::Added,
            down: true,
            filter: None,
        }
    }
}

impl Order {
    /// The rows are shown as they come.
    pub fn is_plain(&self) -> bool {
        (self.sort, self.down) == (Sort::Added, true) && self.query().is_empty()
    }

    pub fn query(&self) -> &str {
        self.filter.as_deref().unwrap_or_default().trim()
    }

    /// Every word typed has to be somewhere in a row.
    pub fn view(&self, all: &[Row]) -> Vec<Row> {
        let words = fold(self.query());
        let words: Vec<_> = words.split_whitespace().collect();
        let mut keyed: Vec<_> = all
            .iter()
            .filter(|row| {
                let text = text_of(row);
                words.iter().all(|word| text.contains(word))
            })
            .map(|row| (self.key(row), row))
            .collect();
        if self.sort != Sort::Added {
            keyed.sort_by(|a, b| {
                let way = compare(&a.0, &b.0);
                if self.down { way.reverse() } else { way }
            });
        } else if !self.down {
            keyed.reverse();
        }
        keyed.into_iter().map(|(_, row)| row.clone()).collect()
    }

    fn key(&self, row: &Row) -> (f32, String) {
        let words = |text: &str| (0.0, fold(text));
        match (self.sort, row) {
            (Sort::Added, _) => (0.0, String::new()),
            (Sort::Title, Row::Song(song)) => words(&song.title),
            (Sort::Artist, Row::Song(song)) => words(&song.artists),
            (Sort::Album, Row::Song(song)) => words(&song.info.album),
            (Sort::Duration, Row::Song(song)) => (song.seconds, String::new()),
            (Sort::Title, Row::Door(door)) => words(&door.title),
            (Sort::Released, Row::Door(door)) => (year(&door.more), String::new()),
            (_, Row::Door(door)) => words(&door.more),
            _ => (0.0, String::new()),
        }
    }
}

fn compare(a: &(f32, String), b: &(f32, String)) -> Ordering {
    a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1))
}

/// An album says its year last.
fn year(more: &str) -> f32 {
    let digits = |word: &&str| word.len() == 4 && word.bytes().all(|b| b.is_ascii_digit());
    more.split(|c: char| !c.is_alphanumeric())
        .rfind(digits)
        .and_then(|year| year.parse().ok())
        .unwrap_or(0.0)
}

fn text_of(row: &Row) -> String {
    match row {
        Row::Song(song) => fold(&format!(
            "{} {} {}",
            song.title, song.artists, song.info.album
        )),
        Row::Door(door) => fold(&format!("{} {}", door.title, door.more)),
        _ => String::new(),
    }
}

/// The same letters without capitals or accents, so that "bjork" finds Björk.
fn fold(text: &str) -> String {
    let bare = |c: char| match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'ē' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'ī' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ō' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'ū' => 'u',
        'ñ' => 'n',
        'ç' | 'ć' | 'č' => 'c',
        'š' | 'ś' => 's',
        'ž' | 'ź' | 'ż' => 'z',
        'ý' | 'ÿ' => 'y',
        c => c,
    };
    let lower = text.chars().flat_map(char::to_lowercase);
    // Accents that come apart from their letter.
    let whole = lower.filter(|c| !('\u{300}'..='\u{36f}').contains(c));
    whole.map(bare).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::Door;

    fn albums() -> Vec<Row> {
        let album = |title: &'static str, more: &'static str| {
            Row::Door(Door {
                more: more.into(),
                ..Door::new(List::Album(1), title)
            })
        };
        vec![
            album("Vespertine", "Björk, 2001"),
            album("Amnesiac", "Radiohead, 2001"),
            album("Kid A", "Radiohead, 2000"),
        ]
    }

    fn names(order: &Order) -> Vec<String> {
        let rows = order.view(&albums()).into_iter();
        rows.map(|row| match row {
            Row::Door(door) => door.title.to_string(),
            _ => String::new(),
        })
        .collect()
    }

    #[test]
    fn rows_are_found_without_their_accents() {
        let typed = |text: &str| {
            names(&Order {
                filter: Some(text.into()),
                ..Default::default()
            })
        };
        assert_eq!(typed("bjork"), ["Vespertine"]);
        assert_eq!(typed(" radio  2000"), ["Kid A"]);
        assert_eq!(typed("").len(), 3);
        assert!(typed("nada").is_empty());
    }

    #[test]
    fn rows_are_sorted_both_ways() {
        let by = |sort, down| {
            names(&Order {
                sort,
                down,
                filter: None,
            })
        };
        assert_eq!(by(Sort::Title, false), ["Amnesiac", "Kid A", "Vespertine"]);
        assert_eq!(by(Sort::Title, true)[0], "Vespertine");
        assert_eq!(by(Sort::Released, false)[0], "Kid A");
        assert_eq!(by(Sort::Added, false), ["Kid A", "Amnesiac", "Vespertine"]);
        assert!(Order::default().is_plain());
    }
}

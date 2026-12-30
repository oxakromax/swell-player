//! What there is to read: about a song, a record, an artist, and Swell itself.

use gpui::{Context, SharedString};
use std::sync::Arc;

use super::{Known, Line, Panel, Topic};
use crate::{
    api::Api,
    i18n::tr,
    lists::{self, Door, List},
    playback::FormatDetails,
    runtime,
    settings::{Normalization, QualityPreference},
    tidal::{Quality, pages::strip_links},
};

/// Swell's own version, whose engine this is.
const SWELL: &str = include_str!("../../../Cargo.toml");

impl Panel {
    pub(super) fn read(&mut self, topic: Topic, api: Arc<Api>, cx: &mut Context<Self>) {
        let failed = tr("Couldn't load the credits");
        let text = |text: String| Known::Text(plain(&text));
        match topic {
            Topic::TrackCredits(id) => {
                let answer = runtime::spawn(async move { api.track_credits(id).await });
                self.ask(answer, failed, Known::Credits, cx);
            }
            Topic::AlbumCredits(id) => {
                let answer = runtime::spawn(async move { api.album_credits(id).await });
                self.ask(answer, failed, Known::Credits, cx);
            }
            Topic::Biography(id) => {
                let answer = runtime::spawn(async move {
                    let bio = api.artist_bio(id).await?;
                    Ok(if bio.text.is_empty() {
                        bio.summary
                    } else {
                        bio.text
                    })
                });
                self.ask(answer, tr("Couldn't load the page"), text, cx);
            }
            Topic::Review(id) => {
                let answer = runtime::spawn(lists::review(api, id));
                self.ask(answer, tr("Couldn't load the page"), text, cx);
            }
            Topic::Blocked => {
                let answer = runtime::spawn(async move { api.blocked_artists().await });
                let failed = tr("Couldn’t load blocked artists.");
                self.ask(answer, failed, |page| Known::Artists(page.items), cx);
            }
            _ => {}
        }
    }

    pub(super) fn credits(&self) -> Vec<Line> {
        let credits = match &self.level().known {
            Known::Credits(credits) => credits,
            Known::Failed(why) => return vec![Line::Bad(why.clone())],
            _ => return vec![Line::Words(tr("Loading…").into())],
        };
        if credits.is_empty() {
            return vec![Line::Words(
                match self.topic() {
                    Topic::TrackCredits(_) => tr("TIDAL has no credits for this track."),
                    _ => tr("TIDAL has no credits for this album."),
                }
                .into(),
            )];
        }
        let mut lines = Vec::new();
        for credit in credits {
            lines.push(Line::Head(credit.role.clone().into()));
            lines.extend(credit.contributors.iter().map(|one| match one.id {
                Some(id) if id > 0 => {
                    let door = Door::new(List::Artist(id), one.name.clone());
                    super::entry(one.name.clone(), Self::open(door))
                }
                _ => Line::Words(one.name.clone().into()),
            }));
        }
        lines
    }

    pub(super) fn text(&self) -> Vec<Line> {
        match &self.level().known {
            Known::Text(text) if text.is_empty() => {
                vec![Line::Words(tr("Nothing Here Yet").into())]
            }
            Known::Text(text) => {
                let parts = text.split('\n').filter(|part| !part.trim().is_empty());
                parts
                    .map(|part| Line::Words(part.trim().to_owned().into()))
                    .collect()
            }
            Known::Failed(why) => vec![Line::Bad(why.clone())],
            _ => vec![Line::Words(tr("Loading…").into())],
        }
    }

    /// How the song that plays was delivered, and what happens to it on its way out.
    pub(super) fn format(&self) -> Vec<Line> {
        let playback = self.swell.as_ref().map(|swell| &swell.playback);
        let details = playback.and_then(|p| p.format_details().filter(|_| p.current().is_some()));
        let Some(details) = details else {
            return vec![Line::Words(tr("Nothing Playing").into())];
        };
        let settings = self.settings.get();
        let altered = alterations(&details, settings.volume, settings.muted);
        let output = if altered.is_empty() {
            tr("Bit-perfect").to_owned()
        } else {
            tr("Not bit-perfect: {reasons}").replace("{reasons}", &altered.join(tr(", ")))
        };
        let gain = details.replay_gain_db.map(|db| {
            let words = match settings.normalization {
                Normalization::Album => tr("{gain} (album)"),
                _ => tr("{gain} (track)"),
            };
            words.replace("{gain}", &format!("{db:+.1} dB").replace('-', "−"))
        });
        let device = settings.output_device.clone();
        let rows = [
            (tr("Quality"), Some(quality_name(&details).to_owned())),
            (tr("Codec"), Some(details.codec.name().to_owned())),
            (
                tr("Bit depth"),
                (details.bit_depth).map(|n| tr("{n}-bit").replace("{n}", &n.to_string())),
            ),
            (
                tr("Sample rate"),
                details.sample_rate.map(|rate| format!("{} kHz", khz(rate))),
            ),
            (
                tr("Bitrate"),
                details.bitrate.map(|rate| format!("{rate} kbit/s")),
            ),
            (
                tr("ReplayGain"),
                Some(gain.unwrap_or_else(|| tr("Off").into())),
            ),
            (tr("Output"), Some(output)),
            (
                tr("Output device"),
                Some(device.unwrap_or_else(|| tr("System default").into())),
            ),
        ];
        let mut lines: Vec<_> = rows
            .into_iter()
            .filter_map(|(name, value)| Some(Line::Pair(name.into(), value?.into())))
            .collect();
        let could = playback
            .and_then(|p| p.current())
            .is_some_and(|song| song.hires);
        if could && !details.is_hires() {
            lines.push(Line::Words(
                match settings.quality {
                    QualityPreference::Best => {
                        tr("Lossless delivered: this track has no Hi-Res master")
                    }
                    _ => tr("Lossless delivered: Hi-Res is turned off in Preferences"),
                }
                .into(),
            ));
        }
        lines
    }
}

/// TIDAL's texts have links of its own and some HTML.
fn plain(text: &str) -> SharedString {
    let text = text.replace("<br/>", "\n").replace("<br />", "\n");
    strip_links(&text.replace("<br>", "\n")).into()
}

/// 44100 is "44.1", 96000 is "96".
fn khz(rate: u32) -> String {
    (rate as f64 / 1000.0).to_string()
}

fn quality_name(details: &FormatDetails) -> &'static str {
    match details.quality {
        Some(Quality::HiResLossless) => tr("Hi-Res Lossless"),
        Some(Quality::Lossless) => tr("Lossless"),
        Some(Quality::High) => tr("High"),
        Some(Quality::Low) => tr("Low"),
        None if details.is_hires() => tr("Hi-Res Lossless"),
        None if details.is_lossless() => tr("Lossless"),
        None => tr("Lossy"),
    }
}

/// What keeps the sound from being the file's own.
fn alterations(details: &FormatDetails, volume: f64, muted: bool) -> Vec<String> {
    let mut reasons = Vec::new();
    if details.replay_gain_db.is_some() {
        reasons.push(tr("normalisation is on").to_owned());
    }
    if muted {
        reasons.push(tr("muted").to_owned());
    } else if volume < 0.999 {
        let percent = format!("{:.0}", volume * 100.0);
        reasons.push(tr("volume at {percent} %").replace("{percent}", &percent));
    }
    if !details.is_lossless() {
        reasons.push(tr("lossy stream").to_owned());
    }
    reasons
}

fn swell_version() -> &'static str {
    let version = |line: &'static str| line.strip_prefix("version = \"")?.strip_suffix('"');
    SWELL.lines().find_map(version).unwrap_or_default()
}

pub(super) fn about() -> Vec<Line> {
    let words = tr("A native TIDAL client for Linux.\n\nNot affiliated with TIDAL.");
    let mut lines = vec![Line::Big(format!("Swell {}", swell_version()).into())];
    let parts = words.split('\n').filter(|part| !part.is_empty());
    lines.extend(parts.map(|part| Line::Words(part.to_owned().into())));
    lines.extend([
        Line::Words(tr("Swell contributors").into()),
        Line::Pair("Marea".into(), env!("CARGO_PKG_VERSION").into()),
        Line::Pair("GStreamer".into(), gst::version_string().to_string().into()),
        super::entry(
            "github.com/oxakromax/swell-player",
            super::act(|_, _, cx| cx.open_url("https://github.com/oxakromax/swell-player")),
        ),
        super::entry(
            "GPL-3.0-or-later",
            super::act(|_, _, cx| cx.open_url("https://www.gnu.org/licenses/gpl-3.0.html")),
        ),
    ]);
    lines
}

pub(super) fn shortcuts() -> Vec<Line> {
    let groups: [(&str, &[(&str, &str)]); 4] = [
        (
            tr("General"),
            &[
                (tr("Main Menu"), "F10"),
                (tr("Preferences"), "Ctrl ,"),
                (tr("Keyboard Shortcuts"), "Ctrl ?"),
                (tr("Undo"), "Ctrl Z"),
                (tr("Close Window"), "Ctrl W"),
                (tr("Quit"), "Ctrl Q"),
            ],
        ),
        (
            tr("Navigation"),
            &[
                (tr("Go to Home"), "H"),
                (tr("Go to Explore"), "E"),
                (tr("Go to Search"), "/  Ctrl F"),
                (tr("Go to Collection"), "C"),
                (tr("Go to Album"), "A"),
                (tr("Go to Artist"), "T"),
                (tr("Queue"), "Q"),
                (tr("Sidebar"), "F9"),
                (tr("Now Playing"), "2"),
                (tr("Lyrics"), "3"),
                (tr("Back"), "Esc  Alt ←"),
            ],
        ),
        (
            tr("Playback"),
            &[
                (tr("Play/Pause"), "␣"),
                (tr("Next Track"), "N"),
                (tr("Previous Track"), "P"),
                (tr("Seek"), "←  →"),
                (tr("Volume"), "↑  ↓"),
                (tr("Mute"), "M"),
                (tr("Shuffle"), "S"),
                (tr("Repeat"), "R"),
                (tr("Toggle Favourite"), "L"),
            ],
        ),
        (tr("Lists"), &[(tr("Context Menu"), "Shift F10")]),
    ];
    let mut lines = Vec::new();
    for (name, keys) in groups {
        lines.push(Line::Head(name.into()));
        let pair = |(name, key): &(&'static str, &'static str)| {
            Line::Pair(SharedString::from(*name), SharedString::from(*key))
        };
        lines.extend(keys.iter().map(pair));
    }
    lines
}

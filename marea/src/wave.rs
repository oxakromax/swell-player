//! How loud a song is from beginning to end, and where its beats fall.
//!
//! TIDAL does not say, so the song is listened to: its smallest version (about 3 MB for four
//! minutes) is decoded in the background, much faster than it plays, and the result, some ten
//! thousand bytes, is kept for good. Nothing is invented: until it is known, the song's wave
//! stays low, and no beat shows.

use anyhow::{Context, Result, bail};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gst::prelude::*;
use std::{path::PathBuf, sync::Arc};

use crate::{api::Api, covers, tidal::Quality};

pub const POINTS: usize = 400;
/// Samples a second are plenty for loudness.
const RATE: usize = 8000;
/// How many measures there are in a second.
pub const MEASURES: usize = 40;
const MEASURE: usize = RATE / MEASURES;

/// What was heard in a song.
#[derive(Clone, Debug, Default)]
pub struct Heard {
    /// Its loudness, in [`POINTS`] parts.
    pub wave: Vec<f32>,
    /// How strongly it beats at each measure; empty if that was not listened for yet.
    pub beat: Vec<u8>,
}

/// What a measure holds: everything, and only what drums and basses play.
#[derive(Clone, Copy, Default)]
struct Measure {
    all: f32,
    low: f32,
}

fn file(song: u64) -> PathBuf {
    glib::user_cache_dir()
        .join("swell-player/waves")
        .join(song.to_string())
}

/// The wave of a song listened to before.
pub async fn known(song: u64) -> Option<Heard> {
    let bytes = tokio::fs::read(file(song)).await.ok()?;
    // The first ones were kept without the beat.
    let (wave, beat) = bytes.split_at_checked(POINTS)?;
    Some(Heard {
        wave: wave.iter().map(|b| *b as f32 / 255.0).collect(),
        beat: beat.to_vec(),
    })
}

pub async fn of(api: Arc<Api>, song: u64) -> Result<Heard> {
    if let Some(heard) = known(song).await.filter(|heard| !heard.beat.is_empty()) {
        return Ok(heard);
    }
    let info = api.playback_info(song, Quality::Low).await?;
    let manifest = STANDARD.decode(info.manifest.as_bytes())?;
    let heard = if info.manifest_mime_type.starts_with("application/dash+xml") {
        // Addresses in it are signed: it lives in memory, for this user only, and briefly.
        let path =
            glib::user_runtime_dir().join(format!("marea-{}-{song}.mpd", std::process::id()));
        tokio::fs::write(&path, &manifest).await?;
        let uri = glib::filename_to_uri(&path, None)?.to_string();
        let heard = tokio::task::spawn_blocking(move || listen(&uri)).await?;
        let _ = tokio::fs::remove_file(&path).await;
        heard?
    } else {
        let manifest: serde_json::Value = serde_json::from_slice(&manifest)?;
        let uri = manifest["urls"][0]
            .as_str()
            .context("no address")?
            .to_owned();
        tokio::task::spawn_blocking(move || listen(&uri)).await??
    };
    let wave = heard.wave.iter().map(|v| (v * 255.0 + 0.5) as u8);
    let bytes: Vec<u8> = wave.chain(heard.beat.iter().copied()).collect();
    if let Err(err) = covers::store(&file(song), &bytes).await {
        log::debug!("could not keep a wave: {err:#}");
    }
    Ok(heard)
}

/// Decodes a song without playing it. Blocks.
fn listen(uri: &str) -> Result<Heard> {
    gst::init()?;
    let line = "uridecodebin3 name=source ! audioconvert ! audioresample ! appsink name=sink";
    let pipeline = gst::parse::launch(line)?
        .downcast::<gst::Pipeline>()
        .map_err(|_| anyhow::anyhow!("not a pipeline"))?;
    let part = |name| {
        pipeline
            .by_name(name)
            .context("the pipeline has every part")
    };
    part("source")?.set_property("uri", uri);
    let sink = part("sink")?
        .downcast::<gst_app::AppSink>()
        .map_err(|_| anyhow::anyhow!("not a sink"))?;
    sink.set_caps(Some(
        &gst::Caps::builder("audio/x-raw")
            .field("format", "S16LE")
            .field("layout", "interleaved")
            .field("channels", 1i32)
            .field("rate", RATE as i32)
            .build(),
    ));
    sink.set_property("sync", false);
    sink.set_max_buffers(16);
    let heard = hear(&pipeline, &sink);
    let _ = pipeline.set_state(gst::State::Null);
    let measures = heard?;
    if measures.len() < MEASURES {
        bail!("nothing to hear");
    }
    let loudness: Vec<_> = measures.iter().map(|m| m.all).collect();
    Ok(Heard {
        wave: shape(&loudness),
        beat: beat(&measures),
    })
}

fn hear(pipeline: &gst::Pipeline, sink: &gst_app::AppSink) -> Result<Vec<Measure>> {
    pipeline.set_state(gst::State::Playing)?;
    let mut measures = Vec::new();
    let (mut all, mut low, mut count) = (0.0f64, 0.0f64, 0);
    // Lets through what is under some 150 Hz.
    let (slow, mut under) = (
        1.0 - (-std::f64::consts::TAU * 150.0 / RATE as f64).exp(),
        0.0,
    );
    while !sink.is_eos() {
        let Some(sample) = sink.try_pull_sample(gst::ClockTime::from_seconds(20)) else {
            if sink.is_eos() {
                break;
            }
            let bus = pipeline.bus().context("a pipeline has a bus")?;
            match bus.pop_filtered(&[gst::MessageType::Error]) {
                Some(message) => bail!("could not decode it: {message:?}"),
                None => bail!("it stopped coming"),
            }
        };
        let buffer = sample.buffer().context("no sound")?.map_readable()?;
        for two in buffer.as_chunks::<2>().0 {
            let sound = i16::from_le_bytes(*two) as f64 / 32768.0;
            under += (sound - under) * slow;
            all += sound * sound;
            low += under * under;
            count += 1;
            if count == MEASURE {
                let mean = |sum: f64| (sum / MEASURE as f64).sqrt() as f32;
                measures.push(Measure {
                    all: mean(all),
                    low: mean(low),
                });
                (all, low, count) = (0.0, 0.0, 0);
            }
        }
    }
    Ok(measures)
}

/// Turns measures into the shape that is drawn: 0 where the song is quietest, 1 where loudest.
fn shape(measures: &[f32]) -> Vec<f32> {
    let part = |i: usize| i * measures.len() / POINTS;
    let points: Vec<f32> = (0..POINTS)
        .map(|i| {
            let of = &measures[part(i)..part(i + 1).max(part(i) + 1).min(measures.len())];
            let power = of.iter().map(|m| m * m).sum::<f32>() / of.len() as f32;
            // Closer to how loudness is felt than to what is measured.
            power.sqrt().powf(0.6)
        })
        .collect();
    let mut sorted = points.clone();
    sorted.sort_by(f32::total_cmp);
    let high = sorted[POINTS * 98 / 100].max(1e-4);
    // A song that is loud throughout is drawn so: small differences are not blown up.
    let low = sorted[POINTS * 4 / 100].min(high * 0.55);
    let level: Vec<f32> = points
        .iter()
        .map(|p| ((p - low) / (high - low)).clamp(0.0, 1.0))
        .collect();
    (0..POINTS)
        .map(|i| {
            let (before, after) = (level[i.saturating_sub(1)], level[(i + 1).min(POINTS - 1)]);
            before * 0.25 + level[i] * 0.5 + after * 0.25
        })
        .collect()
}

/// Where the song beats: 255 at a blow as strong as any near it, dying away after.
fn beat(measures: &[Measure]) -> Vec<u8> {
    /// A blow stands out from this many measures before it.
    const BEFORE: usize = 4;
    /// It is compared with those this close, four seconds.
    const NEAR: usize = MEASURES * 4;
    let rise = |i: usize, of: fn(&Measure) -> f32| {
        // The very first one has nothing to stand out from.
        let before = &measures[i.saturating_sub(BEFORE)..i.max(1)];
        let mean = before.iter().map(of).sum::<f32>() / before.len() as f32;
        (of(&measures[i]) - mean).max(0.0)
    };
    let blows: Vec<f32> = (0..measures.len())
        .map(|i| rise(i, |m| m.low) * 1.5 + rise(i, |m| m.all))
        .collect();
    let loudest = measures.iter().map(|m| m.all).fold(0.0, f32::max);
    // Without drums there is little to follow, and the hiss of a pause is not a beat.
    let least = (loudest * 0.12).max(0.004);
    let fade = (-1.0 / (0.17 * MEASURES as f32)).exp();
    let mut level = 0.0f32;
    let tops: Vec<f32> = blows
        .chunks(NEAR)
        .map(|part| part.iter().copied().fold(0.0, f32::max))
        .collect();
    let strength = |(i, blow): (usize, &f32)| {
        let part = i / NEAR;
        let near = &tops[part.saturating_sub(1)..(part + 2).min(tops.len())];
        let top = near.iter().copied().fold(least, f32::max);
        level = (blow / top).powf(0.8).max(level * fade);
        (level * 255.0 + 0.5) as u8
    };
    blows.iter().enumerate().map(strength).collect()
}

/// How strongly a song beats at a moment, from 0 to 1.
pub fn beat_at(beat: &[u8], seconds: f32) -> f32 {
    let at = seconds * MEASURES as f32;
    if at < 0.0 {
        return 0.0;
    }
    let value = |i: usize| beat.get(i).map_or(0.0, |b| *b as f32 / 255.0);
    let i = at as usize;
    value(i) + (value(i + 1) - value(i)) * at.fract()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shape_follows_the_song() {
        let song: Vec<f32> = (0..4000)
            .map(|i| if (1000..3000).contains(&i) { 0.4 } else { 0.02 })
            .collect();
        let shape = shape(&song);
        assert_eq!(shape.len(), POINTS);
        assert!(shape[200] > 0.95 && shape[20] < 0.05 && shape[380] < 0.05);
    }

    #[test]
    fn an_even_song_and_a_silent_one_have_shapes_too() {
        assert!(shape(&[0.3; 900]).iter().all(|v| *v > 0.9));
        assert!(shape(&[0.0; 30]).iter().all(|v| (0.0..=1.0).contains(v)));
    }

    #[test]
    fn a_file_is_listened_to() {
        gst::init().unwrap();
        let path = std::env::temp_dir().join(format!("marea-wave-{}.wav", std::process::id()));
        let line =
            "audiotestsrc num-buffers=300 ! audio/x-raw,rate=44100 ! wavenc ! filesink name=file";
        let make = gst::parse::launch(line)
            .unwrap()
            .downcast::<gst::Pipeline>()
            .unwrap();
        // Set here and not in the text, where Windows's backslashes would be escapes.
        make.by_name("file")
            .unwrap()
            .set_property("location", path.to_str().unwrap());
        make.set_state(gst::State::Playing).unwrap();
        let bus = make.bus().unwrap();
        bus.timed_pop_filtered(gst::ClockTime::from_seconds(10), &[gst::MessageType::Eos])
            .unwrap();
        make.set_state(gst::State::Null).unwrap();
        let heard = listen(&glib::filename_to_uri(&path, None).unwrap());
        std::fs::remove_file(&path).unwrap();
        let heard = heard.unwrap();
        assert!(heard.wave[POINTS / 2] > 0.9);
        // An even tone begins once and never beats.
        assert!(beat_at(&heard.beat, 3.0) < 0.05);
    }

    #[test]
    fn a_drum_beats_when_it_is_struck() {
        // Two blows a second under a held chord.
        let song: Vec<Measure> = (0..MEASURES * 10)
            .map(|i| {
                let blow = (-((i % 20) as f32) / 2.0).exp();
                Measure {
                    all: 0.2 + 0.2 * blow,
                    low: 0.05 + 0.3 * blow,
                }
            })
            .collect();
        let beat = beat(&song);
        assert_eq!(beat.len(), song.len());
        for blow in [2.0, 2.5, 7.0] {
            assert!(beat_at(&beat, blow) > 0.9, "{blow}");
            assert!(beat_at(&beat, blow + 0.4) < 0.2, "{blow}");
        }
        assert_eq!(beat_at(&beat, -1.0), 0.0);
        assert_eq!(beat_at(&beat, 99.0), 0.0);
        assert!(
            super::beat(&[Measure::default(); 90])
                .iter()
                .all(|b| *b == 0)
        );
    }
}

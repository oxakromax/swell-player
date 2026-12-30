//! How loud a song is from beginning to end.
//!
//! TIDAL does not say, so the song is listened to: its smallest version (about 3 MB for four
//! minutes) is decoded in the background, much faster than it plays, and the result, 400 bytes,
//! is kept for good. Nothing is invented: until it is known, the song's wave stays low.

use anyhow::{Context, Result, bail};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gst::prelude::*;
use std::{path::PathBuf, sync::Arc};

use crate::{api::Api, covers, tidal::Quality};

pub const POINTS: usize = 400;
/// Samples a second are plenty for loudness.
const RATE: usize = 8000;
/// Each measure lasts a twentieth of a second.
const MEASURE: usize = RATE / 20;

fn file(song: u64) -> PathBuf {
    glib::user_cache_dir()
        .join("swell-player/waves")
        .join(song.to_string())
}

/// The wave of a song listened to before.
pub async fn known(song: u64) -> Option<Vec<f32>> {
    let bytes = tokio::fs::read(file(song)).await.ok()?;
    (bytes.len() == POINTS).then(|| bytes.iter().map(|b| *b as f32 / 255.0).collect())
}

pub async fn of(api: Arc<Api>, song: u64) -> Result<Vec<f32>> {
    if let Some(wave) = known(song).await {
        return Ok(wave);
    }
    let info = api.playback_info(song, Quality::Low).await?;
    let manifest = STANDARD.decode(info.manifest.as_bytes())?;
    let wave = if info.manifest_mime_type.starts_with("application/dash+xml") {
        // Addresses in it are signed: it lives in memory, for this user only, and briefly.
        let path =
            glib::user_runtime_dir().join(format!("marea-{}-{song}.mpd", std::process::id()));
        tokio::fs::write(&path, &manifest).await?;
        let uri = glib::filename_to_uri(&path, None)?.to_string();
        let wave = tokio::task::spawn_blocking(move || listen(&uri)).await?;
        let _ = tokio::fs::remove_file(&path).await;
        wave?
    } else {
        let manifest: serde_json::Value = serde_json::from_slice(&manifest)?;
        let uri = manifest["urls"][0]
            .as_str()
            .context("no address")?
            .to_owned();
        tokio::task::spawn_blocking(move || listen(&uri)).await??
    };
    let bytes: Vec<u8> = wave.iter().map(|v| (v * 255.0 + 0.5) as u8).collect();
    if let Err(err) = covers::store(&file(song), &bytes).await {
        log::debug!("could not keep a wave: {err:#}");
    }
    Ok(wave)
}

/// Decodes a song without playing it. Blocks.
fn listen(uri: &str) -> Result<Vec<f32>> {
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
    let loudness = heard?;
    if loudness.len() < 20 {
        bail!("nothing to hear");
    }
    Ok(shape(&loudness))
}

fn hear(pipeline: &gst::Pipeline, sink: &gst_app::AppSink) -> Result<Vec<f32>> {
    pipeline.set_state(gst::State::Playing)?;
    let mut measures = Vec::new();
    let (mut sum, mut count) = (0.0f64, 0);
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
            sum += (i16::from_le_bytes(*two) as f64 / 32768.0).powi(2);
            count += 1;
            if count == MEASURE {
                measures.push((sum / MEASURE as f64).sqrt() as f32);
                (sum, count) = (0.0, 0);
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
        let line = format!(
            "audiotestsrc num-buffers=300 ! audio/x-raw,rate=44100 ! wavenc ! filesink location={}",
            path.display()
        );
        let make = gst::parse::launch(&line).unwrap();
        make.set_state(gst::State::Playing).unwrap();
        let bus = make.bus().unwrap();
        bus.timed_pop_filtered(gst::ClockTime::from_seconds(10), &[gst::MessageType::Eos])
            .unwrap();
        make.set_state(gst::State::Null).unwrap();
        let heard = listen(&glib::filename_to_uri(&path, None).unwrap());
        std::fs::remove_file(&path).unwrap();
        assert!(heard.unwrap()[POINTS / 2] > 0.9);
    }
}

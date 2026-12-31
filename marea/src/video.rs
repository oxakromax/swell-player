//! An album's animated cover: a short silent film that repeats, as pictures for the sun.

use anyhow::{Context, Result, anyhow};
use gpui::{App, RenderImage};
use gst::prelude::*;
use std::{
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

/// Wide enough for the sun on a large screen; the film itself is 1280.
const SIDE: usize = 960;

/// The cover at one moment, and as the water shows it.
pub struct Frame {
    pub image: Arc<RenderImage>,
    pub mirrored: Arc<RenderImage>,
}

impl Frame {
    /// Frees the graphics card's copy too.
    pub fn discard(self, cx: &mut App) {
        cx.drop_image(self.image, None);
        cx.drop_image(self.mirrored, None);
    }
}

pub struct Film {
    pipeline: gst::Pipeline,
    latest: Arc<Mutex<Option<Frame>>>,
    playing: bool,
    _bus: gst::bus::BusWatchGuard,
}

impl Film {
    pub fn open(path: &Path) -> Result<Self> {
        gst::init()?;
        let line = "uridecodebin3 name=source ! videoconvertscale ! appsink name=sink";
        let pipeline = gst::parse::launch(line)?
            .downcast::<gst::Pipeline>()
            .map_err(|_| anyhow!("not a pipeline"))?;
        let part = |name| {
            pipeline
                .by_name(name)
                .context("the pipeline has every part")
        };
        part("source")?.set_property("uri", glib::filename_to_uri(path, None)?.as_str());
        let sink = part("sink")?
            .downcast::<gst_app::AppSink>()
            .map_err(|_| anyhow!("not a sink"))?;
        sink.set_caps(Some(
            &gst::Caps::builder("video/x-raw")
                .field("format", "BGRA")
                .field("width", SIDE as i32)
                .field("height", SIDE as i32)
                .build(),
        ));
        sink.set_max_buffers(2);
        sink.set_property("drop", true);
        let latest = Arc::new(Mutex::new(None));
        let to = latest.clone();
        sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    // Nobody took the last one: the window is hidden, so more would be wasted.
                    if to.lock().unwrap_or_else(PoisonError::into_inner).is_some() {
                        return Ok(gst::FlowSuccess::Ok);
                    }
                    let buffer = sample.buffer().ok_or(gst::FlowError::Error)?;
                    let pixels = buffer.map_readable().map_err(|_| gst::FlowError::Error)?;
                    if let Some(frame) = frame(&pixels) {
                        *to.lock().unwrap_or_else(PoisonError::into_inner) = Some(frame);
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );
        let bus = pipeline.bus().context("a pipeline has a bus")?;
        let of = pipeline.downgrade();
        let watch = bus.add_watch_local(move |_, message| {
            match message.view() {
                gst::MessageView::Eos(_) => {
                    if let Some(film) = of.upgrade() {
                        let flags = gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT;
                        let _ = film.seek_simple(flags, gst::ClockTime::ZERO);
                    }
                }
                // The cover stays as it was: still, or stopped.
                gst::MessageView::Error(err) => log::info!("animated cover: {}", err.error()),
                _ => {}
            }
            glib::ControlFlow::Continue
        })?;
        Ok(Self {
            pipeline,
            latest,
            playing: false,
            _bus: watch,
        })
    }

    pub fn play(&mut self, playing: bool) {
        if self.playing != playing {
            self.playing = playing;
            let state = if playing {
                gst::State::Playing
            } else {
                gst::State::Paused
            };
            if let Err(err) = self.pipeline.set_state(state) {
                log::info!("animated cover: {err}");
            }
        }
    }

    /// The next picture, if there is one that was not taken yet.
    pub fn take(&self) -> Option<Frame> {
        self.latest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

impl Drop for Film {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

fn frame(pixels: &[u8]) -> Option<Frame> {
    if pixels.len() != SIDE * SIDE * 4 {
        return None;
    }
    // The reflection is torn by the waves: half the detail is plenty.
    let half = SIDE / 2;
    let mut mirrored = Vec::with_capacity(half * half * 4);
    for y in (0..half).rev() {
        let row = &pixels[y * 2 * SIDE * 4..][..SIDE * 4];
        for pixel in row.as_chunks::<8>().0 {
            mirrored.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 209]);
        }
    }
    Some(Frame {
        image: picture(pixels.to_vec(), SIDE),
        mirrored: picture(mirrored, half),
    })
}

fn picture(pixels: Vec<u8>, side: usize) -> Arc<RenderImage> {
    let picture = image::RgbaImage::from_raw(side as u32, side as u32, pixels)
        .expect("the buffer was made for this size");
    Arc::new(RenderImage::new(vec![image::Frame::new(picture)]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reflection_is_upside_down() {
        let mut pixels = vec![0; SIDE * SIDE * 4];
        pixels[..4].copy_from_slice(&[9, 8, 7, 255]);
        let frame = frame(&pixels).unwrap();
        let mirrored = frame.mirrored.as_bytes(0).unwrap();
        let last_row = (SIDE / 2 - 1) * (SIDE / 2) * 4;
        assert_eq!(&mirrored[last_row..last_row + 4], &[9, 8, 7, 209]);
        assert!(super::frame(&pixels[4..]).is_none());
    }
}

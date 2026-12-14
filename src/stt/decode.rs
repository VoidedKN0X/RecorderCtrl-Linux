// SPDX-License-Identifier: GPL-3.0-only
//! A recording's sound as 16 kHz mono float samples for whisper (AudioDecoder.kt, Resampler.kt),
//! read a block at a time, so a long recording never needs all its audio in memory.

use std::path::Path;

use gst::prelude::*;

pub const SAMPLE_RATE: usize = 16_000;

pub struct Decoder {
    pipeline: gst::Pipeline,
    sink: gst_app::AppSink,
    pending: Vec<f32>,
    done: bool,
}

impl Decoder {
    pub fn open(f: &Path) -> Option<Decoder> {
        let p = gst::parse::launch("filesrc name=in ! decodebin ! audioconvert ! audioresample ! audio/x-raw,format=F32LE,channels=1,rate=16000,layout=interleaved ! appsink name=out sync=false max-buffers=32")
            .ok()?
            .downcast::<gst::Pipeline>()
            .ok()?;
        p.by_name("in")?.set_property("location", f.to_string_lossy().to_string());
        let sink = p.by_name("out")?.downcast::<gst_app::AppSink>().ok()?;
        p.set_state(gst::State::Playing).ok()?;
        Some(Decoder { pipeline: p, sink, pending: vec![], done: false })
    }

    /// Up to [n] samples; empty at the end. Err when the audio can't be read.
    pub fn read(&mut self, n: usize) -> Result<Vec<f32>, ()> {
        while self.pending.len() < n && !self.done {
            match self.sink.pull_sample() {
                Ok(s) => {
                    let Some(b) = s.buffer() else { continue };
                    let Ok(map) = b.map_readable() else { return Err(()) };
                    self.pending.extend(map.as_slice().as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])));
                }
                Err(_) => {
                    // The end, or an error.
                    let err = self.pipeline.bus().and_then(|b| b.pop_filtered(&[gst::MessageType::Error])).is_some();
                    if err && self.pending.is_empty() {
                        return Err(());
                    }
                    self.done = true;
                }
            }
        }
        let take = n.min(self.pending.len());
        Ok(self.pending.drain(..take).collect())
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

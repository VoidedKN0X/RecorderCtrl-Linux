// SPDX-License-Identifier: GPL-3.0-only
//! GStreamer helpers: which elements the phone has, and how long a recording is.

use std::path::Path;
use std::sync::{Arc, Mutex};

use gst::prelude::*;

pub fn has(name: &str) -> bool {
    gst::ElementFactory::find(name).is_some()
}

/// The AAC encoder to use (AAC .m4a recordings): the best one the phone has.
pub fn aac_encoder() -> Option<&'static str> {
    ["fdkaacenc", "avenc_aac", "voaacenc", "faac"].into_iter().find(|e| has(e))
}

pub fn uri(f: &Path) -> String {
    gtk::glib::filename_to_uri(f, None).map(|u| u.to_string()).unwrap_or_default()
}

/// The length of an audio file in ms, 0 when it can't be read. Worker thread.
pub fn duration_ms(f: &Path) -> i64 {
    if !f.is_file() {
        return 0;
    }
    if let Ok(d) = gst_pbutils::Discoverer::new(gst::ClockTime::from_seconds(15)) {
        if let Ok(info) = d.discover_uri(&uri(f)) {
            let has_audio = !info.audio_streams().is_empty();
            if let Some(dur) = info.duration().filter(|d| d.mseconds() > 0) {
                if has_audio {
                    return dur.mseconds() as i64;
                }
            }
            if !has_audio {
                return 0;
            }
        }
    }
    // A recording that was cut off may not say how long it is: decode it through to the end.
    scan(f)
}

/// Decodes [f] through to the end: how long it really is (a recording cut off by a crash may say
/// something else in its header).
pub fn scan(f: &Path) -> i64 {
    let Ok(pipeline) = gst::parse::launch("filesrc name=src ! decodebin ! audioconvert ! fakesink name=sink sync=false") else { return 0 };
    let Ok(pipeline) = pipeline.downcast::<gst::Pipeline>() else { return 0 };
    let Some(src) = pipeline.by_name("src") else { return 0 };
    src.set_property("location", f.to_string_lossy().to_string());
    let end = Arc::new(Mutex::new(0u64));
    if let Some(pad) = pipeline.by_name("sink").and_then(|s| s.static_pad("sink")) {
        let e = end.clone();
        pad.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
            if let Some(gst::PadProbeData::Buffer(b)) = &info.data {
                let t = b.pts().map(|p| p.nseconds()).unwrap_or(0) + b.duration().map(|d| d.nseconds()).unwrap_or(0);
                let mut m = e.lock().unwrap();
                *m = (*m).max(t);
            }
            gst::PadProbeReturn::Ok
        });
    }
    if pipeline.set_state(gst::State::Playing).is_err() {
        let _ = pipeline.set_state(gst::State::Null);
        return 0;
    }
    let bus = pipeline.bus().unwrap();
    let mut ok = false;
    while let Some(msg) = bus.timed_pop(gst::ClockTime::from_seconds(120)) {
        match msg.view() {
            gst::MessageView::Eos(_) => {
                ok = true;
                break;
            }
            gst::MessageView::Error(_) => break,
            _ => {}
        }
    }
    let _ = pipeline.set_state(gst::State::Null);
    // Cut off in the middle of a packet: what plays up to there still counts.
    let ms = (*end.lock().unwrap() / 1_000_000) as i64;
    if ok || ms >= 1000 { ms } else { 0 }
}

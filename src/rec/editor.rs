// SPDX-License-Identifier: GPL-3.0-only
//! Trim (keep a part) and cut (remove a part) without re-encoding (AudioEditor.kt, EditMath.kt):
//! the audio is copied as it is, so nothing is lost. WAV is copied byte for byte; AAC (.m4a) and
//! Opus (.ogg) are copied packet by packet through GStreamer, so the edges fall on the nearest
//! packet (about 20 ms). The original file is only read; the result goes to a new file.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use gst::prelude::*;

/// The shortest piece that can be kept or removed.
pub const MIN_MS: i64 = 500;

/// Keep the selection, or remove it and join what's before and after.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Trim,
    Cut,
}

/// Whether start..end of a recording [duration] long gives a usable result with [mode].
pub fn valid(mode: Mode, start: i64, end: i64, duration: i64) -> bool {
    if start < 0 || end > duration || end - start < MIN_MS {
        return false;
    }
    match mode {
        Mode::Trim => start > 0 || end < duration,
        Mode::Cut => duration - (end - start) >= MIN_MS,
    }
}

/// Where a moment [t] ends up after the edit, or None when it's removed.
pub fn map_time(mode: Mode, t: i64, start: i64, end: i64) -> Option<i64> {
    match mode {
        Mode::Trim => (start..end).contains(&t).then(|| t - start),
        Mode::Cut if t < start => Some(t),
        Mode::Cut if t >= end => Some(t - (end - start)),
        Mode::Cut => None,
    }
}

/// Bookmarks after the edit: moved along, the ones in a removed part dropped.
pub fn map_bookmarks(mode: Mode, marks: &[i64], start: i64, end: i64) -> Vec<i64> {
    let mut v: Vec<i64> = marks.iter().filter_map(|m| map_time(mode, *m, start, end)).collect();
    v.sort();
    v.dedup();
    v
}

/// A byte position in PCM data, rounded down to whole frames.
pub fn byte_at(ms: i64, bytes_per_ms: f64, frame: u64, data: u64) -> u64 {
    let raw = ((ms as f64 * bytes_per_ms) as i64).clamp(0, data as i64) as u64;
    raw - raw % frame
}

/// Writes the edited audio from [src] into [dst]. Worker thread.
pub fn edit(src: &Path, dst: &Path, mode: Mode, start: i64, end: i64) -> Result<(), String> {
    match src.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).as_deref() {
        Some("wav") => edit_wav(src, dst, mode, start, end),
        Some("m4a") | Some("mp4") => edit_packets(src, dst, "qtdemux", "mp4mux", mode, start, end),
        Some("ogg") | Some("opus") => edit_packets(src, dst, "oggdemux", "oggmux", mode, start, end),
        _ => Err("unsupported file".into()),
    }
}

fn edit_wav(src: &Path, dst: &Path, mode: Mode, start: i64, end: i64) -> Result<(), String> {
    let l = crate::rec::wav::read_layout(src).ok_or("not a WAV file")?;
    let a = byte_at(start, l.bytes_per_ms(), l.frame_bytes(), l.data_bytes);
    let b = byte_at(end, l.bytes_per_ms(), l.frame_bytes(), l.data_bytes);
    let ranges: Vec<(u64, u64)> = match mode {
        Mode::Trim => vec![(a, b)],
        Mode::Cut => vec![(0, a), (b, l.data_bytes)],
    }
    .into_iter()
    .filter(|(x, y)| y > x)
    .collect();
    let total: u64 = ranges.iter().map(|(x, y)| y - x).sum();
    if total == 0 {
        return Err("nothing left".into());
    }
    let mut input = std::fs::File::open(src).map_err(|e| e.to_string())?;
    let mut out = std::fs::File::create(dst).map_err(|e| e.to_string())?;
    out.write_all(&crate::rec::wav::header(l.rate, l.channels, total)).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 256 * 1024];
    for (from, to) in ranges {
        input.seek(SeekFrom::Start(l.data_offset + from)).map_err(|e| e.to_string())?;
        let mut left = to - from;
        while left > 0 {
            let want = left.min(buf.len() as u64) as usize;
            let n = input.read(&mut buf[..want]).map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("file ended early".into());
            }
            out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            left -= n as u64;
        }
    }
    out.sync_all().map_err(|e| e.to_string())
}

fn wait_end(p: &gst::Pipeline, secs: u64) -> Result<(), String> {
    let bus = p.bus().ok_or("no bus")?;
    match bus.timed_pop_filtered(gst::ClockTime::from_seconds(secs), &[gst::MessageType::Eos, gst::MessageType::Error]) {
        Some(m) => match m.view() {
            gst::MessageView::Eos(_) => Ok(()),
            gst::MessageView::Error(e) => Err(e.error().to_string()),
            _ => Err("stopped".into()),
        },
        None => Err("timed out".into()),
    }
}

fn edit_packets(src: &Path, dst: &Path, demux: &str, mux: &str, mode: Mode, start: i64, end: i64) -> Result<(), String> {
    let reader = gst::parse::launch(&format!("filesrc name=in ! {demux} ! appsink name=out sync=false max-buffers=64"))
        .map_err(|e| e.to_string())?
        .downcast::<gst::Pipeline>()
        .map_err(|_| "pipeline")?;
    reader.by_name("in").ok_or("in")?.set_property("location", src.to_string_lossy().to_string());
    let sink = reader.by_name("out").ok_or("out")?.downcast::<gst_app::AppSink>().map_err(|_| "appsink")?;
    let parse = if mux == "mp4mux" { "aacparse" } else { "opusparse" };
    let parse = if crate::rec::media::has(parse) { format!("{parse} ! ") } else { String::new() };
    let writer = gst::parse::launch(&format!("{mux} name=mux ! filesink name=out appsrc name=in format=time ! {parse}mux.audio_%u"))
        .map_err(|e| e.to_string())?
        .downcast::<gst::Pipeline>()
        .map_err(|_| "pipeline")?;
    writer.by_name("out").ok_or("out")?.set_property("location", dst.to_string_lossy().to_string());
    let appsrc = writer.by_name("in").ok_or("in")?.downcast::<gst_app::AppSrc>().map_err(|_| "appsrc")?;
    let result = (|| {
        reader.set_state(gst::State::Playing).map_err(|e| e.to_string())?;
        let (s_ns, e_ns) = (start as u64 * 1_000_000, end as u64 * 1_000_000);
        let mut started = false;
        let mut written = 0usize;
        let mut last: Option<u64> = None;
        loop {
            let Ok(sample) = sink.pull_sample() else { break };
            let Some(buf) = sample.buffer() else { continue };
            if !started {
                if let Some(c) = sample.caps() {
                    appsrc.set_caps(Some(&c.to_owned()));
                }
                writer.set_state(gst::State::Playing).map_err(|e| e.to_string())?;
                started = true;
            }
            let Some(pts) = buf.pts().map(|p| p.nseconds()) else {
                // Stream headers (Opus) go along as they are.
                appsrc.push_buffer(buf.copy()).map_err(|e| format!("{e:?}"))?;
                continue;
            };
            let keep = match mode {
                Mode::Trim => pts >= s_ns && pts < e_ns,
                Mode::Cut => pts < s_ns || pts >= e_ns,
            };
            if keep {
                let mut out_ns = match mode {
                    Mode::Trim => pts - s_ns,
                    Mode::Cut if pts < s_ns => pts,
                    Mode::Cut => pts - (e_ns - s_ns),
                };
                // Timestamps must keep going up.
                if let Some(l) = last {
                    if out_ns <= l {
                        out_ns = l + 1;
                    }
                }
                last = Some(out_ns);
                let mut b = buf.copy();
                {
                    let bm = b.make_mut();
                    bm.set_pts(gst::ClockTime::from_nseconds(out_ns));
                    bm.set_dts(gst::ClockTime::from_nseconds(out_ns));
                }
                appsrc.push_buffer(b).map_err(|e| format!("{e:?}"))?;
                written += 1;
            }
            if mode == Mode::Trim && pts >= e_ns {
                break;
            }
        }
        if written == 0 {
            return Err("nothing left".to_string());
        }
        appsrc.end_of_stream().map_err(|e| format!("{e:?}"))?;
        wait_end(&writer, 120)
    })();
    let _ = reader.set_state(gst::State::Null);
    let _ = writer.set_state(gst::State::Null);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validity() {
        assert!(valid(Mode::Trim, 1000, 5000, 10_000));
        assert!(!valid(Mode::Trim, 0, 10_000, 10_000));
        assert!(!valid(Mode::Trim, 1000, 1200, 10_000));
        assert!(valid(Mode::Cut, 0, 9000, 10_000));
        assert!(!valid(Mode::Cut, 0, 9800, 10_000));
    }

    #[test]
    fn bookmarks() {
        assert_eq!(map_bookmarks(Mode::Trim, &[500, 1500, 4000, 6000], 1000, 5000), vec![500, 3000]);
        assert_eq!(map_bookmarks(Mode::Cut, &[500, 1500, 5000, 6000], 1000, 5000), vec![500, 1000, 2000]);
    }

    #[test]
    fn bytes() {
        assert_eq!(byte_at(1000, 96.0, 2, 1_000_000), 96_000);
        assert_eq!(byte_at(1, 96.5, 4, 1_000_000), 96);
        assert_eq!(byte_at(99_999, 96.0, 2, 1000), 1000);
    }
}

#[cfg(test)]
mod media_tests {
    use super::*;

    /// A 6-second test tone in [ext], as RecorderCtrl records it.
    fn make(dir: &Path, ext: &str) -> std::path::PathBuf {
        let f = dir.join(format!("tone.{ext}"));
        let enc = match ext {
            "m4a" => format!("audioconvert ! {} bitrate=96000 ! mp4mux fragment-duration=1000", crate::rec::media::aac_encoder().unwrap()),
            "ogg" => "audioconvert ! opusenc bitrate=64000 ! oggmux".to_string(),
            _ => "audioconvert ! audio/x-raw,format=S16LE ! wavenc".to_string(),
        };
        let desc = format!("audiotestsrc num-buffers=282 samplesperbuffer=1024 ! audio/x-raw,rate=48000,channels=1 ! {enc} ! filesink location={}", f.display());
        let p = gst::parse::launch(&desc).unwrap().downcast::<gst::Pipeline>().unwrap();
        p.set_state(gst::State::Playing).unwrap();
        wait_end(&p, 30).unwrap();
        p.set_state(gst::State::Null).unwrap();
        f
    }

    #[test]
    fn trim_and_cut_every_format() {
        gst::init().unwrap();
        let dir = std::env::temp_dir().join(format!("rc-edit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for ext in ["wav", "m4a", "ogg"] {
            let src = make(&dir, ext);
            let d = crate::rec::media::duration_ms(&src);
            assert!((5900..=6100).contains(&d), "{ext}: {d}");
            let trimmed = dir.join(format!("t.{ext}"));
            edit(&src, &trimmed, Mode::Trim, 1000, 3000).unwrap();
            let dt = crate::rec::media::duration_ms(&trimmed);
            assert!((1850..=2150).contains(&dt), "{ext} trim: {dt}");
            let cut = dir.join(format!("c.{ext}"));
            edit(&src, &cut, Mode::Cut, 1000, 3000).unwrap();
            let dc = crate::rec::media::duration_ms(&cut);
            assert!((3850..=4150).contains(&dc), "{ext} cut: {dc}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

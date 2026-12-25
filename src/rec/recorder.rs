// SPDX-License-Identifier: GPL-3.0-only
//! Recording (RecorderService.kt) with GStreamer: the microphone through PipeWire, AAC .m4a,
//! Opus .ogg or 16-bit WAV, with a level meter, Pause and Resume, bookmarks, pausing during
//! calls, and the Recording notification with Pause, Bookmark and Stop. It keeps going with the
//! window closed or the screen off (see app.rs).
//!
//! The file is written as `rec_<millis>.<ext>.part` and gets its real name when it's saved. An
//! .m4a is written in fragments, so even a recording cut off by a crash or power loss can be read.
//!
//! The phone's sound service can stop answering (restarted, or stuck), and a call that reaches it then waits for as
//! long as it likes. So no such call is made on the main thread, and stopping doesn't wait for one: what was
//! recorded up to then is saved.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use gst::prelude::*;
use gtk::{gio, glib};

use crate::data::recordings::{self, Recording};
use crate::data::settings::{self, Mic, Quality, Source};
use crate::events::{self, Event};
use crate::i18n::{f, t};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Idle,
    Recording,
    Paused,
    Saving,
}

#[derive(Clone, Debug)]
pub struct RecState {
    pub status: Status,
    /// Recorded time before the current stretch (pauses don't count).
    pub accumulated_ms: i64,
    /// When the current stretch started; None while paused.
    pub running_since: Option<Instant>,
    pub part: Option<PathBuf>,
    /// Moments marked while recording (ms of recorded time).
    pub bookmarks: Vec<i64>,
    /// Paused by RecorderCtrl itself because a call started; it carries on when the call ends.
    pub paused_for_call: bool,
    /// The microphone chosen in Settings isn't connected, so the phone's own choice is used.
    pub mic_fallback: bool,
    /// Nothing has come from the microphone for a while (the phone's sound service doesn't answer).
    pub no_sound: bool,
    pub created_at: i64,
}

impl Default for RecState {
    fn default() -> Self {
        RecState { status: Status::Idle, accumulated_ms: 0, running_since: None, part: None, bookmarks: vec![], paused_for_call: false, mic_fallback: false, no_sound: false, created_at: 0 }
    }
}

impl RecState {
    pub fn elapsed(&self) -> i64 {
        self.accumulated_ms + self.running_since.map(|s| s.elapsed().as_millis() as i64).unwrap_or(0)
    }
    pub fn active(&self) -> bool {
        matches!(self.status, Status::Recording | Status::Paused)
    }
}

/// What a save ended with, for the screen to show once.
#[derive(Clone, Debug)]
pub enum SaveResult {
    Saved(Recording),
    Failed,
    /// It can't be read now; its file stays.
    Kept,
    Discarded,
}

pub const LEVELS: usize = 120;
const MAX_BOOKMARKS: usize = 500;
const NOTICE: &str = "recording";
/// Without any sound for this long, the screen and the notification say so.
const NO_SOUND: Duration = Duration::from_secs(6);

struct Rec {
    state: RecState,
    pipeline: Option<gst::Pipeline>,
    /// Pauses (false) and resumes (true) the pipeline, in order, on a thread of its own.
    run: Option<Sender<bool>>,
    /// Set when this recording has ended, for a start that is still waiting.
    over: Arc<AtomicBool>,
    last_sound: Instant,
    sound_timer: Option<glib::SourceId>,
    bus_watch: Option<gst::bus::BusWatchGuard>,
    levels: VecDeque<f32>,
    result: Option<SaveResult>,
    call_timer: Option<glib::SourceId>,
    /// Called once with the saved recording ("Record for an app"), instead of opening it.
    on_saved: Vec<Box<dyn FnOnce(Option<Recording>)>>,
}

thread_local! {
    static REC: RefCell<Rec> = RefCell::new(Rec { state: RecState::default(), pipeline: None, run: None, over: Arc::default(), last_sound: Instant::now(), sound_timer: None, bus_watch: None, levels: VecDeque::new(), result: None, call_timer: None, on_saved: vec![] });
}

pub fn state() -> RecState {
    REC.with(|r| r.borrow().state.clone())
}

pub fn levels() -> Vec<f32> {
    REC.with(|r| r.borrow().levels.iter().copied().collect())
}

/// The last save, once (the screen shows it).
pub fn take_result() -> Option<SaveResult> {
    REC.with(|r| r.borrow_mut().result.take())
}

fn set_state(s: RecState) {
    let active = s.active() || s.status == Status::Saving;
    REC.with(|r| r.borrow_mut().state = s);
    crate::app::hold("record", active);
    notify_state();
    events::emit(Event::Recorder);
}

// ---------- The microphone ----------

/// The source to record from, and whether the chosen microphone wasn't there.
struct MicPick {
    element: Option<gst::Element>,
    bluetooth: bool,
    fallback: bool,
    /// Voice processing is done by the source itself (PipeWire's echo-cancel source).
    processed: bool,
}

fn prop(s: &gst::StructureRef, k: &str) -> String {
    s.get::<String>(k).unwrap_or_default().to_lowercase()
}

fn is_bluetooth(s: &gst::StructureRef) -> bool {
    prop(s, "device.api") == "bluez5" || prop(s, "device.bus") == "bluetooth" || prop(s, "node.name").starts_with("bluez")
}

fn is_virtual(s: &gst::StructureRef) -> bool {
    let n = prop(s, "node.name");
    n.contains("echo-cancel") || n.contains("echo_cancel") || n.contains("filter") || prop(s, "node.virtual") == "true" || (prop(s, "device.api").is_empty() && prop(s, "api.alsa.path").is_empty() && !is_bluetooth(s))
}

fn is_wired(s: &gst::StructureRef) -> bool {
    let ff = prop(s, "device.form-factor");
    prop(s, "device.bus") == "usb" || ff == "headset" || ff == "headphone" || ff == "microphone" && prop(s, "device.bus") != "pci"
}

fn sources() -> Vec<gst::Device> {
    let m = gst::DeviceMonitor::new();
    m.add_filter(Some("Audio/Source"), None);
    if m.start().is_err() {
        return vec![];
    }
    let d: Vec<gst::Device> = m.devices().into_iter().collect();
    m.stop();
    if crate::hook!("RECORDERCTRL_DEBUG").ok().is_some() {
        for x in &d {
            eprintln!("source: {} {:?}", x.display_name(), x.properties().map(|p| p.to_string()));
        }
    }
    d
}

fn pick(mic: Mic, source: Source) -> MicPick {
    let none = |fallback| MicPick { element: None, bluetooth: false, fallback, processed: false };
    let devices = sources();
    let props = |d: &gst::Device| d.properties();
    let find = |f: &dyn Fn(&gst::StructureRef) -> bool| devices.iter().find(|d| props(d).is_some_and(|p| f(&p))).cloned();
    let make = |d: &gst::Device| d.create_element(None).ok();
    match mic {
        Mic::Auto => {
            if source == Source::Voice
                && let Some(d) = find(&|p| { let n = prop(p, "node.name"); n.contains("echo-cancel") || n.contains("echo_cancel") }) {
                    return MicPick { element: make(&d), bluetooth: false, fallback: false, processed: true };
                }
            if source == Source::Unprocessed {
                // Straight from the hardware, past any filter PipeWire may put in between.
                if let Some(d) = find(&|p| !is_virtual(p) && !is_bluetooth(p) && !is_wired(p)) {
                    return MicPick { element: make(&d), bluetooth: false, fallback: false, processed: false };
                }
            }
            none(false)
        }
        Mic::BuiltIn => match find(&|p| !is_virtual(p) && !is_bluetooth(p) && !is_wired(p)) {
            Some(d) => MicPick { element: make(&d), bluetooth: false, fallback: false, processed: false },
            None => none(true),
        },
        Mic::Wired => match find(&|p| !is_virtual(p) && !is_bluetooth(p) && is_wired(p)) {
            Some(d) => MicPick { element: make(&d), bluetooth: false, fallback: false, processed: false },
            None => none(true),
        },
        Mic::Bluetooth => match find(&|p| is_bluetooth(p)) {
            Some(d) => MicPick { element: make(&d), bluetooth: true, fallback: false, processed: false },
            None => none(true),
        },
    }
}

fn default_source() -> Option<gst::Element> {
    // For tests and checks on a device: a test tone instead of the microphone.
    if let Ok(w) = crate::hook!("RECORDERCTRL_TEST_SOURCE") {
        let e = gst::ElementFactory::make("audiotestsrc").property("is-live", true).build().ok()?;
        e.set_property_from_str("wave", if w.is_empty() { "sine" } else { &w });
        return Some(e);
    }
    for name in ["pipewiresrc", "pulsesrc", "autoaudiosrc"] {
        if let Ok(e) = gst::ElementFactory::make(name).build() {
            return Some(e);
        }
    }
    None
}

// ---------- The pipeline ----------

fn make(name: &str) -> Result<gst::Element, ()> {
    gst::ElementFactory::make(name).build().map_err(|_| ())
}

fn build(part: &std::path::Path, s: &settings::Settings, pick: MicPick) -> Result<gst::Pipeline, ()> {
    let test = crate::hook!("RECORDERCTRL_TEST_SOURCE").ok().is_some();
    let src = if test { default_source() } else { pick.element.clone().or_else(default_source) }.ok_or(())?;
    build_with(part, s, src, &pick)
}

fn build_with(part: &std::path::Path, s: &settings::Settings, src: gst::Element, pick: &MicPick) -> Result<gst::Pipeline, ()> {
    let pipeline = gst::Pipeline::new();
    src.set_property("name", "src");
    if src.has_property("client-name") {
        src.set_property("client-name", "RecorderCtrl");
    }
    let channels = if s.stereo && !pick.bluetooth { 2 } else { 1 };
    let mut chain: Vec<gst::Element> = vec![src, make("audioconvert")?];
    // Voice: less rumble and wind (PipeWire's echo-cancel source does more, when the phone has it).
    if (s.source == Source::Voice || pick.bluetooth) && !pick.processed
        && let Ok(hp) = gst::ElementFactory::make("audiocheblimit").property_from_str("mode", "high-pass").property("cutoff", 100f32).property("poles", 4i32).build() {
            chain.push(hp);
            chain.push(make("audioconvert")?);
        }
    chain.push(make("audioresample")?);
    let caps = gst::Caps::builder("audio/x-raw").field("rate", 48_000i32).field("channels", channels).build();
    chain.push(gst::ElementFactory::make("capsfilter").property("caps", &caps).build().map_err(|_| ())?);
    chain.push(gst::ElementFactory::make("level").name("level").property("interval", 50_000_000u64).property("post-messages", true).build().map_err(|_| ())?);
    match s.quality {
        Quality::Lossless => {
            chain.push(make("audioconvert")?);
            let c16 = gst::Caps::builder("audio/x-raw").field("format", "S16LE").build();
            chain.push(gst::ElementFactory::make("capsfilter").property("caps", &c16).build().map_err(|_| ())?);
            chain.push(make("wavenc")?);
        }
        Quality::Opus => {
            chain.push(make("audioconvert")?);
            chain.push(gst::ElementFactory::make("opusenc").property("bitrate", if s.stereo { 128_000i32 } else { 64_000i32 }).build().map_err(|_| ())?);
            chain.push(make("oggmux")?);
        }
        Quality::Standard | Quality::High => {
            let bitrate = match (s.quality, s.stereo) {
                (Quality::High, true) => 320_000,
                (Quality::High, false) => 192_000,
                (_, true) => 192_000,
                _ => 96_000,
            };
            let enc_name = crate::rec::media::aac_encoder().ok_or(())?;
            chain.push(make("audioconvert")?);
            let enc = make(enc_name)?;
            enc.set_property("bitrate", bitrate);
            chain.push(enc);
            if crate::rec::media::has("aacparse") {
                chain.push(make("aacparse")?);
            }
            // Fragments of a second: a recording cut off by a crash can still be read.
            chain.push(gst::ElementFactory::make("mp4mux").property("fragment-duration", 1000u32).build().map_err(|_| ())?);
        }
    }
    // Straight to the file: by default the sink keeps back up to 64 KB, 8 seconds of Opus, and a
    // recording cut off by a crash lost that (a short one was empty).
    // (async: false, or a paused recording never got its end and lost its last second.)
    chain.push(gst::ElementFactory::make("filesink").name("file").property("async", false).property_from_str("buffer-mode", "unbuffered").property("location", part.to_string_lossy().to_string()).build().map_err(|_| ())?);
    pipeline.add_many(&chain).map_err(|_| ())?;
    gst::Element::link_many(&chain).map_err(|_| ())?;
    Ok(pipeline)
}

/// Starts recording (the Record button).
pub fn start() {
    if state().status != Status::Idle {
        return;
    }
    crate::rec::player::stop();
    let s = settings::load();
    let created_at = crate::data::paths::now_ms();
    let part = recordings::new_part_file(s.quality.ext(), created_at);
    let over = Arc::new(AtomicBool::new(false));
    REC.with(|r| {
        let mut r = r.borrow_mut();
        r.over = over.clone();
        r.last_sound = Instant::now();
        r.levels.clear();
    });
    set_state(RecState { status: Status::Recording, running_since: Some(Instant::now()), part: Some(part.clone()), created_at, ..RecState::default() });
    watch_sound();
    if s.pause_on_call {
        watch_calls();
    }
    let (p2, o2) = (part.clone(), over.clone());
    crate::rt::spawn(
        move || {
            let pick = if crate::hook!("RECORDERCTRL_TEST_SOURCE").ok().is_some() { MicPick { element: None, bluetooth: false, fallback: false, processed: false } } else { pick(s.mic, s.source) };
            let fallback = pick.fallback;
            let pipeline = build(&p2, &s, pick)?;
            if o2.load(Ordering::SeqCst) || pipeline.set_state(gst::State::Playing).is_err() {
                let _ = pipeline.set_state(gst::State::Null);
                return Err(());
            }
            #[cfg(feature = "testhooks")]
            if let Some(n) = std::env::var("RECORDERCTRL_TEST_DEAF").ok().and_then(|n| n.parse().ok()) {
                // For checks on a device: the source hangs after n seconds, as a silent sound service does.
                let t = Instant::now();
                if let Some(pad) = pipeline.by_name("src").and_then(|e| e.static_pad("src")) {
                    pad.add_probe(gst::PadProbeType::BUFFER, move |_, _| {
                        while t.elapsed() > Duration::from_secs(n) {
                            std::thread::sleep(Duration::from_millis(50));
                        }
                        gst::PadProbeReturn::Ok
                    });
                }
            }
            Ok((pipeline, fallback))
        },
        move |started| {
            if over.load(Ordering::SeqCst) {
                // Stopped before the sound service answered: there is nothing to keep.
                if let Ok((p, _)) = started {
                    let_go(p);
                }
                let _ = std::fs::remove_file(&part);
                return;
            }
            match started {
                Ok((p, fallback)) => started_with(p, fallback),
                Err(()) => {
                    forget_pipeline();
                    failed(&part);
                    set_state(RecState::default());
                }
            }
        },
    );
}

/// The pipeline runs: its messages, Pause and Resume from now on.
fn started_with(pipeline: gst::Pipeline, fallback: bool) {
    let watch = pipeline.bus().and_then(|b| {
        b.add_watch_local(move |_, msg| {
            on_message(msg);
            glib::ControlFlow::Continue
        })
        .ok()
    });
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    let p = pipeline.clone();
    std::thread::spawn(move || {
        while let Ok(on) = rx.recv() {
            if p.set_state(if on { gst::State::Playing } else { gst::State::Paused }).is_err() {
                gst::element_error!(p, gst::CoreError::StateChange, ("can't pause or go on"));
            }
        }
    });
    let mut s = state();
    if s.status == Status::Paused {
        let _ = tx.send(false);
    }
    REC.with(|r| {
        let mut r = r.borrow_mut();
        r.pipeline = Some(pipeline);
        r.run = Some(tx);
        r.bus_watch = watch;
    });
    if fallback {
        s.mic_fallback = true;
        set_state(s);
    }
}

/// Ends [p] for good without waiting for the sound service.
fn let_go(p: gst::Pipeline) {
    std::thread::spawn(move || {
        if let Some(src) = p.by_name("src") {
            src.set_locked_state(false);
        }
        let _ = p.set_state(gst::State::Null);
    });
}

/// Says so when nothing comes from the microphone while recording, and when it does again.
fn watch_sound() {
    let id = glib::timeout_add_local(Duration::from_secs(2), || {
        let mut s = state();
        let quiet = s.status == Status::Recording && REC.with(|r| r.borrow().last_sound.elapsed()) >= NO_SOUND;
        if s.status == Status::Recording && s.no_sound != quiet {
            s.no_sound = quiet;
            set_state(s);
        }
        glib::ControlFlow::Continue
    });
    if let Some(old) = REC.with(|r| r.borrow_mut().sound_timer.replace(id)) {
        old.remove();
    }
}

/// Takes the pipeline out of use; it's stopped on another thread.
fn forget_pipeline() {
    stop_watching_calls();
    let (pipeline, watch, run, timer) = REC.with(|r| {
        let mut r = r.borrow_mut();
        r.over.store(true, Ordering::SeqCst);
        (r.pipeline.take(), r.bus_watch.take(), r.run.take(), r.sound_timer.take())
    });
    if let Some(t) = timer {
        t.remove();
    }
    drop((watch, run));
    if let Some(p) = pipeline {
        // Nothing more goes to the file, whatever the sound service still sends.
        if let Some(pad) = p.by_name("file").and_then(|e| e.static_pad("sink")) {
            pad.add_probe(gst::PadProbeType::BUFFER | gst::PadProbeType::BUFFER_LIST, |_, _| gst::PadProbeReturn::Drop);
        }
        let_go(p);
    }
}

fn failed(part: &std::path::Path) {
    let _ = std::fs::remove_file(part);
    REC.with(|r| r.borrow_mut().result = Some(SaveResult::Failed));
    run_on_saved(None);
    set_state(RecState::default());
}

fn on_message(msg: &gst::Message) {
    match msg.view() {
        gst::MessageView::Element(e) => {
            let Some(s) = e.structure() else { return };
            if s.name() != "level" {
                return;
            }
            // The loudest channel's peak, on a log scale: quiet speech shows, shouting doesn't pin it.
            let peak = s.get::<glib::ValueArray>("peak").ok().map(|a| a.iter().filter_map(|v| v.get::<f64>().ok()).fold(-200f64, f64::max)).unwrap_or(-200.0);
            let level = ((peak + 60.0) / 60.0).clamp(0.0, 1.0) as f32;
            REC.with(|r| {
                let mut r = r.borrow_mut();
                r.last_sound = Instant::now();
                if r.state.status != Status::Recording {
                    return;
                }
                r.levels.push_back(level);
                while r.levels.len() > LEVELS {
                    r.levels.pop_front();
                }
            });
            events::emit(Event::Levels);
        }
        gst::MessageView::Eos(_) => end_pipeline(),
        gst::MessageView::Error(e) => {
            if crate::hook!("RECORDERCTRL_DEBUG").ok().is_some() {
                eprintln!("recording error: {} {:?}", e.error(), e.debug());
            }
            // The microphone was taken away, storage full …: keep what was recorded up to then.
            if state().status == Status::Saving {
                end_pipeline();
            } else {
                finish(true);
            }
        }
        _ => {}
    }
}

/// Pause or go on. (Before the pipeline is there, [started_with] looks at the state.)
fn run(on: bool) {
    REC.with(|r| {
        if let Some(tx) = &r.borrow().run {
            let _ = tx.send(on);
        }
    });
}

pub fn pause() {
    let s = state();
    if s.status != Status::Recording {
        return;
    }
    run(false);
    set_state(RecState { status: Status::Paused, accumulated_ms: s.elapsed(), running_since: None, paused_for_call: false, no_sound: false, ..s });
}

pub fn resume() {
    let s = state();
    if s.status != Status::Paused {
        return;
    }
    run(true);
    REC.with(|r| r.borrow_mut().last_sound = Instant::now());
    set_state(RecState { status: Status::Recording, running_since: Some(Instant::now()), paused_for_call: false, ..s });
}

/// Marks the current moment of the recording.
pub fn bookmark() {
    let mut s = state();
    if !s.active() || s.bookmarks.len() >= MAX_BOOKMARKS {
        return;
    }
    let at = s.elapsed();
    if s.bookmarks.last().is_some_and(|b| at - b < 1000) {
        return;
    }
    s.bookmarks.push(at);
    set_state(s);
}

thread_local! {
    static SAVE: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    static EOS_TIMER: RefCell<Option<glib::SourceId>> = const { RefCell::new(None) };
}

/// Stops recording; saves the file ([save]) or deletes it.
pub fn finish(save: bool) {
    let s = state();
    if !s.active() {
        return;
    }
    stop_watching_calls();
    SAVE.with(|c| c.set(save));
    let pipeline = REC.with(|r| r.borrow().pipeline.clone());
    let was_paused = s.status == Status::Paused;
    set_state(RecState { status: Status::Saving, accumulated_ms: s.elapsed(), running_since: None, ..s });
    let Some(p) = pipeline else {
        end_pipeline();
        return;
    };
    // The end of the stream lets the muxer finish the file. It's sent from just after the microphone, which may
    // not answer; a paused one is held still. On another thread: the sound service may hold this too.
    std::thread::spawn(move || end_stream(&p, was_paused));
    let id = glib::timeout_add_local_once(std::time::Duration::from_secs(5), || {
        EOS_TIMER.with(|t| t.replace(None));
        end_pipeline();
    });
    EOS_TIMER.with(|t| t.replace(Some(id)));
}

fn end_stream(p: &gst::Pipeline, was_paused: bool) {
    let src = p.by_name("src");
    if was_paused {
        if let Some(src) = &src {
            src.set_locked_state(true);
        }
        let _ = p.set_state(gst::State::Playing);
    }
    match src.and_then(|s| s.static_pad("src")).and_then(|pad| pad.peer()) {
        Some(peer) => peer.send_event(gst::event::Eos::new()),
        // ([build] gives every source that name; without it the end goes through the whole pipeline.)
        None => p.send_event(gst::event::Eos::new()),
    };
}

/// The pipeline ended (or never will): the file is saved or deleted.
fn end_pipeline() {
    if let Some(id) = EOS_TIMER.with(|t| t.borrow_mut().take()) {
        id.remove();
    }
    forget_pipeline();
    let s = state();
    if s.status != Status::Saving {
        return;
    }
    let save = SAVE.with(|c| c.get());
    let Some(part) = s.part.clone() else {
        set_state(RecState::default());
        return;
    };
    let name = default_name(s.created_at);
    let marks = s.bookmarks.clone();
    let created = s.created_at;
    crate::rt::spawn(
        move || {
            if !save {
                let _ = std::fs::remove_file(&part);
                return SaveResult::Discarded;
            }
            if part.to_string_lossy().ends_with(".wav.part") {
                crate::rec::wav::repair(&part);
            }
            match recordings::add(&part, &name, created, &marks) {
                Ok(r) => SaveResult::Saved(r),
                Err(recordings::NotAdded::Kept) => SaveResult::Kept,
                Err(recordings::NotAdded::Empty) => SaveResult::Failed,
            }
        },
        |result| {
            let saved = if let SaveResult::Saved(r) = &result { Some(r.clone()) } else { None };
            REC.with(|r| {
                let mut r = r.borrow_mut();
                r.result = Some(result);
                r.levels.clear();
            });
            set_state(RecState::default());
            run_on_saved(saved.clone());
            if saved.is_some() {
                crate::stt::auto::kick();
            }
        },
    );
}

fn run_on_saved(r: Option<Recording>) {
    let list = REC.with(|x| std::mem::take(&mut x.borrow_mut().on_saved));
    for f in list {
        f(r.clone());
    }
}

/// "Recording 3 Jan 2026 14.05.09".
pub fn default_name(at: i64) -> String {
    let dt = glib::DateTime::from_unix_local(at / 1000).ok();
    let when = dt.map(|d| crate::util::date_long(&d)).unwrap_or_default();
    f("Recording {when}", &[("when", &when)])
}

// ---------- Pause during calls ----------

fn watch_calls() {
    stop_watching_calls();
    let id = glib::timeout_add_local(std::time::Duration::from_millis(1500), || {
        glib::spawn_future_local(async {
            let call = crate::rec::calls::in_call().await;
            on_call(call);
        });
        glib::ControlFlow::Continue
    });
    REC.with(|r| r.borrow_mut().call_timer = Some(id));
}

fn stop_watching_calls() {
    if let Some(id) = REC.with(|r| r.borrow_mut().call_timer.take()) {
        id.remove();
    }
}

fn on_call(call: bool) {
    let s = state();
    if call && s.status == Status::Recording {
        pause();
        let mut s = state();
        s.paused_for_call = true;
        set_state(s);
    } else if !call && s.status == Status::Paused && s.paused_for_call {
        resume();
    }
}

// ---------- The notification ----------

fn notify_state() {
    let s = state();
    if !s.active() {
        crate::app::withdraw(NOTICE);
        return;
    }
    let paused = s.status == Status::Paused;
    let title = if paused && s.paused_for_call {
        t("Paused for a call")
    } else if paused {
        t("Recording paused")
    } else if s.no_sound {
        t("No sound is coming in")
    } else {
        t("Recording now")
    };
    let n = gio::Notification::new(title);
    // The time only while paused: a notification can't count along by itself.
    let mut body = if paused { crate::util::format_duration(s.elapsed(), false) } else { String::new() };
    if !s.bookmarks.is_empty() {
        if !body.is_empty() {
            body.push_str(" · ");
        }
        body.push_str(&crate::i18n::plural(s.bookmarks.len() as i64, "{n} bookmark", "{n} bookmarks", &[]));
    }
    if !body.is_empty() {
        n.set_body(Some(&body));
    }
    n.set_priority(gio::NotificationPriority::Low);
    n.set_default_action("app.show-record");
    if paused {
        n.add_button(t("Resume"), "app.rec-resume");
    } else {
        n.add_button(t("Pause"), "app.rec-pause");
    }
    n.add_button(t("Add bookmark"), "app.rec-bookmark");
    n.add_button(t("Stop and save"), "app.rec-stop");
    crate::app::notify(NOTICE, &n);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every kind of source gets the name and has the pad that [end_stream] looks for. (Built, never started.)
    #[test]
    fn every_source_can_be_ended() {
        gst::init().unwrap();
        let mut tried = 0;
        for name in ["pipewiresrc", "pulsesrc", "autoaudiosrc", "alsasrc", "audiotestsrc"] {
            for (bluetooth, processed) in [(false, false), (true, false), (false, true)] {
                let Ok(e) = gst::ElementFactory::make(name).name("something-else").build() else { continue };
                let part = std::env::temp_dir().join("rc-never-written.part");
                // (As in [build], but not with the test tone that other tests ask for.)
                let p = build_with(&part, &settings::Settings::default(), e, &MicPick { element: None, bluetooth, fallback: false, processed }).unwrap();
                let src = p.by_name("src").unwrap_or_else(|| panic!("{name}"));
                assert_eq!(src.factory().unwrap().name(), name);
                assert!(src.static_pad("src").and_then(|pad| pad.peer()).is_some(), "{name}");
                tried += 1;
            }
        }
        assert!(tried >= 3);
    }

    /// The sound service stops answering in the middle (the source's thread hangs): the end still comes at once and
    /// the file holds what was recorded; stopping the pipeline itself waits, and nobody waits for that.
    #[test]
    fn stopping_doesnt_need_the_sound_service() {
        gst::init().unwrap();
        unsafe { std::env::set_var("RECORDERCTRL_TEST_SOURCE", "sine") };
        let dir = std::env::temp_dir().join(format!("rc-deaf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (q, paused) in [(Quality::Standard, false), (Quality::Opus, false), (Quality::Lossless, false), (Quality::Standard, true)] {
            let s = settings::Settings { quality: q, ..Default::default() };
            let part = dir.join(format!("r{paused}.{}.part", q.ext()));
            let p = build(&part, &s, MicPick { element: None, bluetooth: false, fallback: false, processed: false }).unwrap();
            let hang = Arc::new(AtomicBool::new(false));
            let h = hang.clone();
            p.by_name("src").unwrap().static_pad("src").unwrap().add_probe(gst::PadProbeType::BUFFER, move |_, _| {
                while h.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(20));
                }
                gst::PadProbeReturn::Ok
            });
            p.set_state(gst::State::Playing).unwrap();
            std::thread::sleep(Duration::from_millis(2500));
            if paused {
                p.set_state(gst::State::Paused).unwrap();
            }
            hang.store(true, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(200));
            let asked = Instant::now();
            let p2 = p.clone();
            std::thread::spawn(move || end_stream(&p2, paused));
            let m = p.bus().unwrap().timed_pop_filtered(gst::ClockTime::from_seconds(5), &[gst::MessageType::Eos, gst::MessageType::Error]);
            assert!(matches!(m.as_ref().map(|m| m.view()), Some(gst::MessageView::Eos(_))), "{q:?} {paused}: {m:?}");
            let_go(p);
            assert!(asked.elapsed() < Duration::from_secs(2), "{q:?} {paused}: {:?}", asked.elapsed());
            let f = dir.join(format!("r{paused}.{}", q.ext()));
            std::fs::rename(&part, &f).unwrap();
            let d = crate::rec::media::duration_ms(&f);
            assert!((2000..=3000).contains(&d), "{q:?} {paused}: {d}");
            hang.store(false, Ordering::SeqCst);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Records a test tone for 1.5 s, pauses 1.5 s, records 1.5 s more: the file is 3 s long.
    #[test]
    fn pause_leaves_no_gap() {
        gst::init().unwrap();
        unsafe { std::env::set_var("RECORDERCTRL_TEST_SOURCE", "sine") };
        let dir = std::env::temp_dir().join(format!("rc-rec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for q in [Quality::Standard, Quality::Opus, Quality::Lossless] {
            let mut s = settings::Settings::default();
            s.quality = q;
            s.stereo = q == Quality::Lossless;
            let part = dir.join(format!("r.{}.part", q.ext()));
            let p = build(&part, &s, MicPick { element: None, bluetooth: false, fallback: false, processed: false }).unwrap();
            p.set_state(gst::State::Playing).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(1500));
            p.set_state(gst::State::Paused).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(1500));
            p.set_state(gst::State::Playing).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(1500));
            p.send_event(gst::event::Eos::new());
            let bus = p.bus().unwrap();
            let m = bus.timed_pop_filtered(gst::ClockTime::from_seconds(5), &[gst::MessageType::Eos, gst::MessageType::Error]);
            assert!(matches!(m.as_ref().map(|m| m.view()), Some(gst::MessageView::Eos(_))), "{q:?}: {m:?}");
            p.set_state(gst::State::Null).unwrap();
            let f = dir.join(format!("r.{}", q.ext()));
            std::fs::rename(&part, &f).unwrap();
            let d = crate::rec::media::duration_ms(&f);
            assert!((2700..=3400).contains(&d), "{q:?}: {d}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

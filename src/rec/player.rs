// SPDX-License-Identifier: GPL-3.0-only
//! Plays one recording at a time from RecorderCtrl's private storage (Player.kt,
//! PlaybackControls.kt): play, pause, seek, 0.75× to 2× speed without changing the pitch, and
//! the controls in a notification and on Phosh's lock screen (MPRIS). Those only say "Playing a
//! recording", not its name, and can pause but never start playback while the app is locked.

use std::cell::RefCell;

use gst::prelude::*;
use gtk::{gio, glib};

use crate::data::recordings::Recording;
use crate::events::{self, Event};
use crate::i18n::t;

/// The media controls' title follows its setting at once.
pub fn refresh_controls() {
    let s = PLAYER.with(|p| p.borrow().state.clone());
    crate::rec::mpris::title_changed(&s);
}

/// The name of the recording that is loaded ("" when none).
pub fn title() -> String {
    PLAYER.with(|p| p.borrow().title.clone())
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlayState {
    pub id: Option<i64>,
    pub playing: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub speed: f64,
}

impl Default for PlayState {
    fn default() -> Self {
        PlayState { id: None, playing: false, position_ms: 0, duration_ms: 0, speed: 1.0 }
    }
}

pub const SPEEDS: [f64; 5] = [1.0, 1.25, 1.5, 2.0, 0.75];
const SKIP_MS: i64 = 10_000;
const NOTICE: &str = "playback";

struct P {
    state: PlayState,
    bin: Option<gst::Element>,
    watch: Option<gst::bus::BusWatchGuard>,
    ticker: Option<glib::SourceId>,
    title: String,
}

thread_local! {
    static PLAYER: RefCell<P> = RefCell::new(P { state: PlayState::default(), bin: None, watch: None, ticker: None, title: String::new() });
}

pub fn state() -> PlayState {
    PLAYER.with(|p| p.borrow().state.clone())
}

fn bin() -> Option<gst::Element> {
    PLAYER.with(|p| p.borrow().bin.clone())
}

fn set(f: impl FnOnce(&mut PlayState)) {
    PLAYER.with(|p| f(&mut p.borrow_mut().state));
    publish();
    events::emit(Event::Player);
}

fn position_now() -> Option<i64> {
    bin()?.query_position::<gst::ClockTime>().map(|t| t.mseconds() as i64)
}

/// Plays [r] from the start, or toggles it when it's already loaded.
pub fn toggle(r: &Recording) {
    let s = state();
    if s.id == Some(r.id) && bin().is_some() {
        if s.playing { pause() } else { resume() }
        return;
    }
    load(r);
    resume();
}

fn load(r: &Recording) {
    stop();
    let Ok(pb) = gst::ElementFactory::make("playbin").build() else { return };
    pb.set_property("uri", crate::rec::media::uri(&r.path()));
    pb.set_property_from_str("flags", "audio+soft-volume");
    if let Ok(st) = gst::ElementFactory::make("scaletempo").build() {
        pb.set_property("audio-filter", &st);
    }
    let bus = pb.bus().unwrap();
    let watch = bus.add_watch_local(|_, msg| {
        match msg.view() {
            gst::MessageView::Eos(_) => {
                if let Some(b) = bin() {
                    let _ = b.set_state(gst::State::Paused);
                    let _ = b.seek_simple(gst::SeekFlags::FLUSH, gst::ClockTime::ZERO);
                }
                stop_ticker();
                crate::app::hold("play", false);
                set(|s| {
                    s.playing = false;
                    s.position_ms = 0;
                });
            }
            gst::MessageView::Error(_) => stop(),
            gst::MessageView::AsyncDone(_) => {
                // The length, and the speed (a seek needs a running pipeline).
                let d = bin().and_then(|b| b.query_duration::<gst::ClockTime>()).map(|d| d.mseconds() as i64);
                if let Some(d) = d
                    && d > 0 && state().duration_ms != d {
                        set(|s| s.duration_ms = d);
                    }
            }
            _ => {}
        }
        glib::ControlFlow::Continue
    });
    let _ = pb.set_state(gst::State::Paused);
    let _ = pb.state(gst::ClockTime::from_seconds(3));
    PLAYER.with(|p| {
        let mut p = p.borrow_mut();
        let speed = p.state.speed;
        p.bin = Some(pb);
        p.watch = watch.ok();
        p.title = r.name.clone();
        p.state = PlayState { id: Some(r.id), playing: false, position_ms: 0, duration_ms: r.duration_ms, speed };
    });
    crate::rec::mpris::start();
    publish();
    events::emit(Event::Player);
}

/// Plays [r] from [ms] (a bookmark or a transcript line); loads it first when needed.
pub fn play_from(r: &Recording, ms: i64) {
    if state().id != Some(r.id) || bin().is_none() {
        load(r);
    }
    if state().id != Some(r.id) {
        return;
    }
    seek(ms);
    if !state().playing {
        resume();
    }
}

fn apply_rate(b: &gst::Element, speed: f64, pos_ms: i64) {
    let pos = gst::ClockTime::from_mseconds(pos_ms.max(0) as u64);
    let _ = b.seek(speed, gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE, gst::SeekType::Set, pos, gst::SeekType::None, gst::ClockTime::NONE);
}

pub fn resume() {
    let Some(b) = bin() else { return };
    if crate::rec::recorder::state().active() {
        return;
    }
    let s = state();
    if b.set_state(gst::State::Playing).is_err() {
        return;
    }
    if (s.speed - 1.0).abs() > 0.01 {
        apply_rate(&b, s.speed, position_now().unwrap_or(s.position_ms));
    }
    crate::app::hold("play", true);
    start_ticker();
    set(|s| s.playing = true);
}

/// Carries on with the loaded recording (notification, lock screen): not while locked.
pub fn resume_from_outside() {
    if crate::data::lock::enabled() && crate::data::lock::is_locked() {
        return;
    }
    resume();
}

pub fn pause() {
    let Some(b) = bin() else { return };
    let _ = b.set_state(gst::State::Paused);
    stop_ticker();
    crate::app::hold("play", false);
    let pos = position_now();
    set(|s| {
        s.playing = false;
        if let Some(p) = pos {
            s.position_ms = p;
        }
    });
}

pub fn toggle_loaded() {
    if state().playing { pause() } else { resume_from_outside() }
}

pub fn seek(ms: i64) {
    let Some(b) = bin() else { return };
    let s = state();
    let ms = ms.clamp(0, s.duration_ms.max(0));
    apply_rate(&b, s.speed, ms);
    crate::rec::mpris::seeked(ms);
    set(|s| s.position_ms = ms);
}

/// Moves [delta] ms forward (or back) in the loaded recording.
pub fn skip(delta: i64) {
    if bin().is_none() {
        return;
    }
    let now = position_now().unwrap_or(state().position_ms);
    seek(now + delta);
}

pub fn set_speed(speed: f64) {
    let s = state();
    if let Some(b) = bin()
        && s.playing {
            apply_rate(&b, speed, position_now().unwrap_or(s.position_ms));
        }
    set(|s| s.speed = speed);
}

pub fn stop() {
    stop_ticker();
    let (b, w) = PLAYER.with(|p| {
        let mut p = p.borrow_mut();
        (p.bin.take(), p.watch.take())
    });
    drop(w);
    if let Some(b) = b {
        let _ = b.set_state(gst::State::Null);
    }
    crate::app::hold("play", false);
    let had = state().id.is_some();
    PLAYER.with(|p| {
        let mut p = p.borrow_mut();
        let speed = p.state.speed;
        p.state = PlayState { speed, ..PlayState::default() };
    });
    crate::rec::mpris::stop();
    crate::app::withdraw(NOTICE);
    if had {
        events::emit(Event::Player);
    }
}

/// Stops if [id] is the loaded recording (it was deleted or is being edited).
pub fn forget(id: i64) {
    if state().id == Some(id) {
        stop();
    }
}

fn start_ticker() {
    stop_ticker();
    let id = glib::timeout_add_local(std::time::Duration::from_millis(100), || {
        if let Some(p) = position_now() {
            PLAYER.with(|x| x.borrow_mut().state.position_ms = p);
            events::emit(Event::Player);
        }
        glib::ControlFlow::Continue
    });
    PLAYER.with(|p| p.borrow_mut().ticker = Some(id));
}

fn stop_ticker() {
    if let Some(id) = PLAYER.with(|p| p.borrow_mut().ticker.take()) {
        id.remove();
    }
}

/// The notification with 10 s back, play or pause, 10 s forward; and the lock-screen player.
fn publish() {
    let s = state();
    crate::rec::mpris::update(&s);
    if s.id.is_none() {
        crate::app::withdraw(NOTICE);
        return;
    }
    let title = PLAYER.with(|p| p.borrow().title.clone());
    // Locked: only the generic title, not the recording's name.
    let locked = crate::data::lock::enabled() && crate::data::lock::is_locked();
    let n = gio::Notification::new(if locked { t("Playing a recording") } else { &title });
    n.set_body(Some(if s.playing { t("Playing") } else { t("Paused") }));
    n.set_priority(gio::NotificationPriority::Low);
    n.set_default_action("app.show-recordings");
    n.add_button(t("10 seconds back"), "app.play-back");
    n.add_button(if s.playing { t("Pause") } else { t("Play") }, "app.play-toggle");
    n.add_button(t("10 seconds forward"), "app.play-forward");
    crate::app::notify(NOTICE, &n);
}

pub fn back10() {
    skip(-SKIP_MS);
}

pub fn forward10() {
    skip(SKIP_MS);
}

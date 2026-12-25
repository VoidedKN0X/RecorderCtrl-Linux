// SPDX-License-Identifier: GPL-3.0-only
//! Plays one recording at a time from RecorderCtrl's private storage (Player.kt,
//! PlaybackControls.kt): play, pause, seek, 0.75× to 2× speed without changing the pitch, and
//! the controls in a notification and on Phosh's lock screen (MPRIS). Those only say "Playing a
//! recording", not its name, and can pause but never start playback while the app is locked.
//!
//! GStreamer is only touched on a thread of its own: a sound service that doesn't answer (just restarted, or stuck)
//! holds a call for as long as it likes, and Stop, the window and the lock may not wait for that.

use std::cell::RefCell;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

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

/// How long the sound service may be silent before playing is given up.
const PATIENCE: Duration = Duration::from_secs(5);

/// What the player's thread is told. When the sender is gone, it stops for good.
enum Do {
    Play(bool),
    /// To this place (ms), at this speed. The number comes back with [`Say::At`].
    Seek(i64, f64, u32),
}

/// What it says back.
#[derive(Debug, PartialEq)]
enum Say {
    Length(i64),
    /// The place, after the seek with this number.
    At(i64, u32),
    Ended,
    Broken,
    /// The sound service didn't answer.
    Silent,
}

struct P {
    state: PlayState,
    tell: Option<Sender<Do>>,
    /// Which player the state belongs to; what an earlier one still says is left out.
    serial: u32,
    seeks: u32,
    /// When it was last heard, or asked for something.
    heard: Instant,
    guard: Option<glib::SourceId>,
    title: String,
}

thread_local! {
    static PLAYER: RefCell<P> = RefCell::new(P { state: PlayState::default(), tell: None, serial: 0, seeks: 0, heard: Instant::now(), guard: None, title: String::new() });
}

pub fn state() -> PlayState {
    PLAYER.with(|p| p.borrow().state.clone())
}

fn loaded() -> bool {
    PLAYER.with(|p| p.borrow().tell.is_some())
}

fn tell(d: Do) {
    PLAYER.with(|p| {
        let mut p = p.borrow_mut();
        p.heard = Instant::now();
        if let Some(tx) = &p.tell {
            let _ = tx.send(d);
        }
    });
}

fn set(f: impl FnOnce(&mut PlayState)) {
    PLAYER.with(|p| f(&mut p.borrow_mut().state));
    publish();
    events::emit(Event::Player);
}

/// Plays [r] from the start, or toggles it when it's already loaded.
pub fn toggle(r: &Recording) {
    let s = state();
    if s.id == Some(r.id) && loaded() {
        if s.playing { pause() } else { resume() }
        return;
    }
    load(r);
    resume();
}

fn load(r: &Recording) {
    stop();
    let (tx, rx) = channel();
    let (say, says) = async_channel::unbounded();
    let uri = crate::rec::media::uri(&r.path());
    std::thread::spawn(move || run(&uri, None, &rx, &say));
    let serial = PLAYER.with(|p| {
        let mut p = p.borrow_mut();
        let speed = p.state.speed;
        p.tell = Some(tx);
        p.serial += 1;
        p.heard = Instant::now();
        p.title = r.name.clone();
        p.state = PlayState { id: Some(r.id), playing: false, position_ms: 0, duration_ms: r.duration_ms, speed };
        p.serial
    });
    glib::spawn_future_local(async move {
        while let Ok(m) = says.recv().await {
            if PLAYER.with(|p| p.borrow().serial != serial || p.borrow().tell.is_none()) {
                return;
            }
            said(m);
        }
    });
    crate::rec::mpris::start();
    publish();
    events::emit(Event::Player);
}

fn said(m: Say) {
    PLAYER.with(|p| p.borrow_mut().heard = Instant::now());
    match m {
        Say::Length(d) => {
            if d > 0 && state().duration_ms != d {
                set(|s| s.duration_ms = d);
            }
        }
        Say::At(ms, n) => {
            let new = PLAYER.with(|p| {
                let mut p = p.borrow_mut();
                let new = p.seeks == n && p.state.position_ms != ms;
                if new {
                    p.state.position_ms = ms;
                }
                new
            });
            if new {
                events::emit(Event::Player);
            }
        }
        Say::Ended => {
            crate::app::hold("play", false);
            stop_guard();
            set(|s| {
                s.playing = false;
                s.position_ms = 0;
            });
        }
        Say::Broken => stop(),
        Say::Silent => give_up(),
    }
}

/// The player's thread: does what it's told until nobody tells it anything any more. [sink]: for the tests.
fn run(uri: &str, sink: Option<gst::Element>, rx: &Receiver<Do>, say: &async_channel::Sender<Say>) {
    let Ok(pb) = gst::ElementFactory::make("playbin").build() else {
        let _ = say.try_send(Say::Broken);
        return;
    };
    pb.set_property("uri", uri);
    pb.set_property_from_str("flags", "audio+soft-volume");
    if let Ok(st) = gst::ElementFactory::make("scaletempo").build() {
        pb.set_property("audio-filter", &st);
    }
    if let Some(s) = sink {
        pb.set_property("audio-sink", &s);
    }
    follow(&pb, rx, say);
    let _ = pb.set_state(gst::State::Null);
}

fn follow(pb: &gst::Element, rx: &Receiver<Do>, say: &async_channel::Sender<Say>) {
    let Some(bus) = pb.bus() else { return };
    // A seek needs a player that is ready.
    let ready = pb.set_state(gst::State::Paused).and_then(|_| pb.state(gst::ClockTime::from_seconds(PATIENCE.as_secs())).0);
    if !matches!(ready, Ok(gst::StateChangeSuccess::Success | gst::StateChangeSuccess::NoPreroll)) {
        let _ = say.try_send(if ready.is_err() { Say::Broken } else { Say::Silent });
        return;
    }
    if let Some(d) = pb.query_duration::<gst::ClockTime>() {
        let _ = say.try_send(Say::Length(d.mseconds() as i64));
    }
    let (mut playing, mut rate, mut seeks) = (false, 1.0, 0);
    let to = |ms: i64, rate: f64| {
        let pos = gst::ClockTime::from_mseconds(ms.max(0) as u64);
        let _ = pb.seek(rate, gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE, gst::SeekType::Set, pos, gst::SeekType::None, gst::ClockTime::NONE);
    };
    let place = || pb.query_position::<gst::ClockTime>().map(|t| t.mseconds() as i64);
    loop {
        // Everything that was asked meanwhile: of the seeks only the last one counts.
        let first = if playing {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(d) => Some(d),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match rx.recv() {
                Ok(d) => Some(d),
                Err(_) => return,
            }
        };
        let (mut seek, mut play) = (None, None);
        let mut next = first;
        while let Some(d) = next {
            match d {
                Do::Play(on) => play = Some(on),
                Do::Seek(ms, r, n) => seek = Some((ms, r, n)),
            }
            next = match rx.try_recv() {
                Ok(d) => Some(d),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return,
            };
        }
        if let Some((ms, r, n)) = seek {
            to(ms, r);
            (rate, seeks) = (r, n);
        }
        if let Some(on) = play {
            if pb.set_state(if on { gst::State::Playing } else { gst::State::Paused }).is_err() {
                let _ = say.try_send(Say::Broken);
                return;
            }
            playing = on;
        }
        while let Some(m) = bus.pop_filtered(&[gst::MessageType::Eos, gst::MessageType::Error]) {
            if matches!(m.view(), gst::MessageView::Error(_)) {
                let _ = say.try_send(Say::Broken);
                return;
            }
            // The end: ready at the start again.
            let _ = pb.set_state(gst::State::Paused);
            to(0, rate);
            playing = false;
            let _ = say.try_send(Say::Ended);
        }
        if (playing || play.is_some())
            && let Some(ms) = place() {
                let _ = say.try_send(Say::At(ms, seeks));
            }
    }
}

/// Plays [r] from [ms] (a bookmark or a transcript line); loads it first when needed.
pub fn play_from(r: &Recording, ms: i64) {
    if state().id != Some(r.id) || !loaded() {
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

/// To [ms] at [speed]; the place shows at once.
fn move_to(ms: i64, speed: f64) {
    let n = PLAYER.with(|p| {
        let mut p = p.borrow_mut();
        p.seeks += 1;
        p.seeks
    });
    tell(Do::Seek(ms, speed, n));
}

pub fn resume() {
    if !loaded() || crate::rec::recorder::state().active() {
        return;
    }
    let s = state();
    // (The speed is part of a seek.)
    if (s.speed - 1.0).abs() > 0.01 {
        move_to(s.position_ms, s.speed);
    }
    tell(Do::Play(true));
    crate::app::hold("play", true);
    start_guard();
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
    if !loaded() {
        return;
    }
    tell(Do::Play(false));
    stop_guard();
    crate::app::hold("play", false);
    set(|s| s.playing = false);
}

pub fn toggle_loaded() {
    if state().playing { pause() } else { resume_from_outside() }
}

pub fn seek(ms: i64) {
    if !loaded() {
        return;
    }
    let s = state();
    let ms = ms.clamp(0, s.duration_ms.max(0));
    move_to(ms, s.speed);
    crate::rec::mpris::seeked(ms);
    set(|s| s.position_ms = ms);
}

/// Moves [delta] ms forward (or back) in the loaded recording.
pub fn skip(delta: i64) {
    if loaded() {
        seek(state().position_ms + delta);
    }
}

pub fn set_speed(speed: f64) {
    let s = state();
    if s.playing {
        move_to(s.position_ms, speed);
    }
    set(|s| s.speed = speed);
}

/// Doesn't wait: the player's thread ends by itself.
pub fn stop() {
    stop_guard();
    PLAYER.with(|p| p.borrow_mut().tell = None);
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

/// While it plays, the thread says where it is ten times a second. When it's silent, the sound service is too.
fn start_guard() {
    stop_guard();
    let id = glib::timeout_add_local(Duration::from_secs(2), || {
        let (playing, silent) = PLAYER.with(|p| (p.borrow().state.playing, p.borrow().heard.elapsed()));
        if !playing || silent < PATIENCE {
            return glib::ControlFlow::Continue;
        }
        PLAYER.with(|p| p.borrow_mut().guard = None);
        give_up();
        glib::ControlFlow::Break
    });
    PLAYER.with(|p| p.borrow_mut().guard = Some(id));
}

fn give_up() {
    stop();
    if let Some(w) = crate::ui::window::Window::current() {
        w.toast(t("This phone's sound service doesn't answer, so this can't be played now."));
    }
}

fn stop_guard() {
    if let Some(id) = PLAYER.with(|p| p.borrow_mut().guard.take()) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn next(rx: &async_channel::Receiver<Say>, want: impl Fn(&Say) -> bool) -> Option<Say> {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(5) {
            match rx.try_recv() {
                Ok(m) if want(&m) => return Some(m),
                Ok(_) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        None
    }

    /// Plays two seconds of a tone without a sound card: seeks, speed, pause, the end, and a sound output that hangs.
    #[test]
    fn plays_and_lets_go() {
        gst::init().unwrap();
        let f = std::env::temp_dir().join(format!("rc-play-{}.wav", std::process::id()));
        let p = gst::parse::launch(&format!("audiotestsrc num-buffers=86 samplesperbuffer=1024 ! audio/x-raw,rate=44100,channels=1 ! wavenc ! filesink location={}", f.display())).unwrap();
        p.set_state(gst::State::Playing).unwrap();
        p.bus().unwrap().timed_pop_filtered(gst::ClockTime::from_seconds(5), &[gst::MessageType::Eos]).unwrap();
        p.set_state(gst::State::Null).unwrap();
        let uri = crate::rec::media::uri(&f);
        let play = |sink: gst::Element| {
            let ((tx, rx), (say, says), uri) = (channel(), async_channel::unbounded(), uri.clone());
            (tx, says, std::thread::spawn(move || run(&uri, Some(sink), &rx, &say)))
        };
        let sink = || gst::ElementFactory::make("fakesink").property("sync", true).build().unwrap();
        let (tx, says, thread) = play(sink());
        assert!(matches!(next(&says, |m| matches!(m, Say::Length(_))), Some(Say::Length(1900..=2100))));
        tx.send(Do::Seek(500, 1.0, 1)).unwrap();
        tx.send(Do::Seek(1000, 1.0, 2)).unwrap();
        tx.send(Do::Play(true)).unwrap();
        let at = next(&says, |m| matches!(m, Say::At(_, 2)));
        assert!(matches!(at, Some(Say::At(900..=1400, 2))), "{at:?}");
        tx.send(Do::Play(false)).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        while says.try_recv().is_ok() {}
        std::thread::sleep(Duration::from_millis(300));
        assert!(says.try_recv().is_err(), "nothing to say while paused");
        tx.send(Do::Seek(1200, 2.0, 3)).unwrap();
        tx.send(Do::Play(true)).unwrap();
        assert_eq!(next(&says, |m| *m == Say::Ended), Some(Say::Ended));
        drop(tx);
        thread.join().unwrap();
        // The output hangs: nobody waits for the thread, and it never plays after it was let go.
        let hang = Arc::new(AtomicBool::new(true));
        let (h, s) = (hang.clone(), sink());
        s.static_pad("sink").unwrap().add_probe(gst::PadProbeType::BUFFER, move |_, _| {
            while h.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(10));
            }
            gst::PadProbeReturn::Ok
        });
        let (tx, says, thread) = play(s);
        tx.send(Do::Play(true)).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        let t = Instant::now();
        drop(tx);
        assert!(t.elapsed() < Duration::from_millis(100) && says.try_recv().is_err());
        hang.store(false, Ordering::SeqCst);
        thread.join().unwrap();
        assert!(next(&says, |m| matches!(m, Say::At(..))).is_none());
        let _ = std::fs::remove_file(&f);
    }
}

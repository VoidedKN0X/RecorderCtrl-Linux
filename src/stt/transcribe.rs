// SPDX-License-Identifier: GPL-3.0-only
//! Speech to text for one recording at a time, on the phone (TranscribeService.kt), with a
//! progress notification and Cancel. It keeps going with the window closed or the screen off
//! (see app.rs). The audio and the transcript never leave the phone.

use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};

use gtk::prelude::*;
use gtk::{gio, glib};

use crate::data::recordings::{self, Recording};
use crate::data::transcripts::{self, Transcript};
use crate::events::{self, Event};
use crate::i18n::t;
use crate::stt::{decode, models, whisper};

/// A transcription that's running. [progress] is 0..1, or None while the model loads.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub recording_id: i64,
    pub recording_file: String,
    pub name: String,
    pub progress: Option<f32>,
    pub auto: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Error {
    Unsupported,
    ModelFailed,
    AudioFailed,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Done(i64),
    Failed(i64, Error),
    Cancelled(i64),
}

impl Outcome {
    pub fn id(&self) -> i64 {
        match self {
            Outcome::Done(i) | Outcome::Failed(i, _) | Outcome::Cancelled(i) => *i,
        }
    }
}

pub fn error_text(e: Error) -> &'static str {
    match e {
        Error::Unsupported => t("This phone's processor can't run speech to text."),
        Error::ModelFailed => t("Couldn't load the model. It may be damaged, or too big for this phone's memory."),
        Error::AudioFailed => t("Couldn't read this recording's audio."),
        Error::Failed => t("Transcription failed."),
    }
}

/// Five minutes of 16 kHz audio (about 19 MB) per pass.
const CHUNK_SAMPLES: usize = 5 * 60 * decode::SAMPLE_RATE;
const NOTICE: &str = "transcribing";
const RESULT: &str = "transcript";

enum Msg {
    Progress(f32),
    End(Outcome),
}

struct State {
    job: Option<Job>,
    outcome: Option<Outcome>,
    cancel: Arc<AtomicBool>,
    canceller: Arc<Mutex<Option<whisper::Canceller>>>,
    ticker: Option<glib::SourceId>,
    /// Cancelled because the phone was unplugged (an automatic one is tried again later).
    unplugged: bool,
    last_shown: i32,
}

thread_local! {
    static S: RefCell<State> = RefCell::new(State { job: None, outcome: None, cancel: Arc::new(AtomicBool::new(false)), canceller: Arc::new(Mutex::new(None)), ticker: None, unplugged: false, last_shown: -1 });
}

pub fn job() -> Option<Job> {
    S.with(|s| s.borrow().job.clone())
}

pub fn running_for(id: i64) -> Option<Job> {
    job().filter(|j| j.recording_id == id)
}

/// How the last transcription ended, once.
pub fn take_outcome() -> Option<Outcome> {
    S.with(|s| s.borrow_mut().outcome.take())
}

/// Starts transcribing [r] in [language] ("auto" detects it). False when it couldn't start.
pub fn start(r: &Recording, language: &str, auto: bool) -> bool {
    if job().is_some() {
        return false;
    }
    let Some(model) = models::model() else { return false };
    let j = Job { recording_id: r.id, recording_file: r.file.clone(), name: r.name.clone(), progress: None, auto };
    let cancel = Arc::new(AtomicBool::new(false));
    let canceller: Arc<Mutex<Option<whisper::Canceller>>> = Arc::new(Mutex::new(None));
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.job = Some(j.clone());
        s.cancel = cancel.clone();
        s.canceller = canceller.clone();
        s.unplugged = false;
        s.last_shown = -1;
    });
    crate::app::hold("transcribe", true);
    progress_notification(&j);
    events::emit(Event::Transcribe);
    let (tx, rx) = async_channel::unbounded::<Msg>();
    let r = r.clone();
    let language = language.to_string();
    std::thread::spawn(move || {
        let out = run(&r, &model, &language, &cancel, &canceller, &tx);
        let _ = tx.send_blocking(Msg::End(out));
    });
    glib::spawn_future_local(async move {
        while let Ok(m) = rx.recv().await {
            match m {
                Msg::Progress(p) => update(p),
                Msg::End(o) => {
                    finish(o);
                    break;
                }
            }
        }
    });
    // Progress while whisper works on a block.
    let id = glib::timeout_add_local(std::time::Duration::from_secs(1), || {
        tick();
        glib::ControlFlow::Continue
    });
    S.with(|s| s.borrow_mut().ticker = Some(id));
    true
}

thread_local! {
    static CHUNK: std::cell::Cell<(f32, f32)> = const { std::cell::Cell::new((0.0, 0.0)) };
}

fn tick() {
    let c = S.with(|s| *s.borrow().canceller.lock().unwrap());
    let Some(c) = c else { return };
    let (start, span) = CHUNK.with(|x| x.get());
    let p = start + span * (c.progress() as f32 / 100.0);
    if span > 0.0 {
        update(p.clamp(0.0, 0.99));
    }
}

fn update(p: f32) {
    let Some(mut j) = job() else { return };
    if j.progress.is_some_and(|old| old > p) {
        return;
    }
    j.progress = Some(p);
    S.with(|s| s.borrow_mut().job = Some(j.clone()));
    let pct = (p * 100.0) as i32;
    if S.with(|s| s.borrow().last_shown) != pct {
        S.with(|s| s.borrow_mut().last_shown = pct);
        progress_notification(&j);
    }
    events::emit(Event::Transcribe);
}

/// The worker thread.
fn run(r: &Recording, model: &models::ModelInfo, language: &str, cancel: &AtomicBool, canceller: &Mutex<Option<whisper::Canceller>>, tx: &async_channel::Sender<Msg>) -> Outcome {
    if !whisper::supported() {
        return Outcome::Failed(r.id, Error::Unsupported);
    }
    let Some(mut session) = whisper::Session::open(&model.path) else { return Outcome::Failed(r.id, Error::ModelFailed) };
    *canceller.lock().unwrap() = Some(session.canceller());
    if cancel.load(Ordering::SeqCst) {
        session.canceller().cancel();
    }
    let out = (|| {
        // English-only models can't do anything else.
        let mut lang = if session.multilingual() { language.to_string() } else { "en".to_string() };
        let Some(mut dec) = decode::Decoder::open(&r.path()) else { return Outcome::Failed(r.id, Error::AudioFailed) };
        let total = ((r.duration_ms.max(1) as usize) * decode::SAMPLE_RATE / 1000).max(1);
        let mut done = 0usize;
        let mut segments = vec![];
        let threads = (std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) as i32 - 2).clamp(1, 4);
        let _ = tx.send_blocking(Msg::Progress(0.0));
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Outcome::Cancelled(r.id);
            }
            let Ok(chunk) = dec.read(CHUNK_SAMPLES) else { return Outcome::Failed(r.id, Error::AudioFailed) };
            if chunk.is_empty() {
                break;
            }
            let offset_ms = (done * 1000 / decode::SAMPLE_RATE) as i64;
            let (a, b) = (done as f32 / total as f32, chunk.len() as f32 / total as f32);
            glib::MainContext::default().invoke(move || CHUNK.with(|c| c.set((a, b))));
            let result = session.run(&chunk, &lang, threads);
            if cancel.load(Ordering::SeqCst) {
                return Outcome::Cancelled(r.id);
            }
            let Some((segs, detected)) = result else { return Outcome::Failed(r.id, Error::Failed) };
            // Detect the language once, then keep it for the rest of the recording.
            if lang == "auto" && !detected.is_empty() && detected != "auto" {
                lang = detected;
            }
            segments.extend(segs.into_iter().map(|mut s| {
                s.start_ms += offset_ms;
                s.end_ms += offset_ms;
                s
            }));
            done += chunk.len();
            let _ = tx.send_blocking(Msg::Progress((done as f32 / total as f32).clamp(0.0, 0.99)));
        }
        // The recording may have been deleted meanwhile.
        if recordings::get(r.id).is_none() {
            return Outcome::Cancelled(r.id);
        }
        let t = Transcript { version: 1, recording: r.file.clone(), language: if lang == "auto" { String::new() } else { lang }, model: model.name.clone(), created_at: crate::data::paths::now_ms(), segments, edited: false };
        if transcripts::save(&t) { Outcome::Done(r.id) } else { Outcome::Failed(r.id, Error::Failed) }
    })();
    *canceller.lock().unwrap() = None;
    out
}

/// Cancel (the button, the notification, or deleting the recording).
pub fn cancel() {
    S.with(|s| {
        let s = s.borrow();
        if s.job.is_none() {
            return;
        }
        s.cancel.store(true, Ordering::SeqCst);
        if let Some(c) = *s.canceller.lock().unwrap() {
            c.cancel();
        }
    });
}

/// The phone was unplugged during an automatic transcription.
pub fn cancel_unplugged() {
    S.with(|s| s.borrow_mut().unplugged = true);
    cancel();
}

fn finish(o: Outcome) {
    let (j, unplugged) = S.with(|s| {
        let mut s = s.borrow_mut();
        if let Some(id) = s.ticker.take() {
            id.remove();
        }
        (s.job.take(), s.unplugged)
    });
    crate::app::hold("transcribe", false);
    crate::app::withdraw(NOTICE);
    let name = j.as_ref().map(|j| j.name.clone()).unwrap_or_default();
    if j.as_ref().is_some_and(|j| j.auto) {
        // Failed, or cancelled by you: not tried again in this run. Then on to the next one.
        if matches!(o, Outcome::Failed(..)) || (matches!(o, Outcome::Cancelled(_)) && !unplugged) {
            crate::stt::auto::skip(o.id());
        }
    }
    if !matches!(o, Outcome::Cancelled(_)) {
        result_notification(&o, &name);
    }
    S.with(|s| s.borrow_mut().outcome = Some(o));
    events::emit(Event::Transcribe);
    crate::stt::auto::kick();
}

fn progress_notification(j: &Job) {
    let n = gio::Notification::new(t("Transcribing a recording"));
    n.set_body(Some(&match j.progress {
        None => t("Loading the model").to_string(),
        Some(p) => format!("{}%", (p * 100.0) as i32),
    }));
    n.set_priority(gio::NotificationPriority::Low);
    n.set_default_action_and_target_value("app.open-recording", Some(&j.recording_id.to_variant()));
    n.add_button(t("Cancel"), "app.transcribe-cancel");
    crate::app::notify(NOTICE, &n);
}

fn result_notification(o: &Outcome, name: &str) {
    let n = gio::Notification::new(if matches!(o, Outcome::Done(_)) { t("Transcript ready") } else { t("Couldn't transcribe") });
    // The recording's name stays off the lock screen while locked.
    let locked = crate::data::lock::enabled() && crate::data::lock::is_locked();
    let body = match o {
        Outcome::Failed(_, e) => error_text(*e).to_string(),
        _ if locked => String::new(),
        _ => name.to_string(),
    };
    if !body.is_empty() {
        n.set_body(Some(&body));
    }
    n.set_default_action_and_target_value("app.open-recording", Some(&o.id().to_variant()));
    crate::app::notify(RESULT, &n);
}

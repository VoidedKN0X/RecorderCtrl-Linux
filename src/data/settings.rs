// SPDX-License-Identifier: GPL-3.0-only
//! RecorderCtrl's settings (AppSettings.kt), in ~/.config/recorderctrl/settings.json. The
//! enum values are the Android app's names, so settings files move between the two.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::intact::{self, State};
use crate::data::paths;

/// How recordings are saved.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Quality {
    #[default]
    Standard,
    High,
    Opus,
    /// 16-bit PCM in a WAV file: nothing is thrown away.
    Lossless,
}

impl Quality {
    pub const ALL: [Quality; 4] = [Quality::Standard, Quality::High, Quality::Opus, Quality::Lossless];
    pub fn ext(self) -> &'static str {
        match self {
            Quality::Opus => "ogg",
            Quality::Lossless => "wav",
            _ => "m4a",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Quality::Standard => "STANDARD",
            Quality::High => "HIGH",
            Quality::Opus => "OPUS",
            Quality::Lossless => "LOSSLESS",
        }
    }
}

/// Which microphone to record with. A chosen one that isn't connected falls back to the phone's choice.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Mic {
    #[default]
    Auto,
    BuiltIn,
    Wired,
    Bluetooth,
}

impl Mic {
    pub const ALL: [Mic; 4] = [Mic::Auto, Mic::BuiltIn, Mic::Wired, Mic::Bluetooth];
    pub fn name(self) -> &'static str {
        match self {
            Mic::Auto => "AUTO",
            Mic::BuiltIn => "BUILT_IN",
            Mic::Wired => "WIRED",
            Mic::Bluetooth => "BLUETOOTH",
        }
    }
}

/// The microphone processing.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Source {
    #[default]
    Standard,
    Voice,
    Unprocessed,
}

impl Source {
    pub const ALL: [Source; 3] = [Source::Standard, Source::Voice, Source::Unprocessed];
    pub fn name(self) -> &'static str {
        match self {
            Source::Standard => "STANDARD",
            Source::Voice => "VOICE",
            Source::Unprocessed => "UNPROCESSED",
        }
    }
}

/// Seconds away before the app lock asks again; -1 = only when the app restarts.
pub const LOCK_TIMEOUTS: [i64; 6] = [0, 60, 300, 900, 3600, -1];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub quality: Quality,
    pub stereo: bool,
    pub source: Source,
    /// Keep the screen on while the Record screen is open and recording.
    pub keep_screen_on: bool,
    pub lock_timeout: i64,
    /// Whisper's language code, or "auto" to detect it.
    pub transcribe_language: String,
    pub mic: Mic,
    /// Pause a recording while a call is going on (and carry on after it).
    pub pause_on_call: bool,
    /// Transcribe recordings without a transcript by themselves while the phone charges.
    pub auto_transcribe: bool,
    /// "Run in the background": RecorderCtrl stays running after its window closes and starts at
    /// login (without a window) for "Transcribe while charging". Off: it only transcribes while open.
    pub run_in_background: bool,
    /// System, Light, Dark or Black.
    pub theme: String,
    /// "Colour from wallpaper" (on by default since Ctrl Island): the tones come from the phone's
    /// accent colour instead of RecorderCtrl's mint. A new key, so the old switch (off by default
    /// before) doesn't carry over, as on Android.
    pub wallpaper_colour: bool,
    pub reduce_transparency: bool,
    /// The phone's media controls (lock screen, quick settings) show the recording's name instead of
    /// "Playing a recording". Off by default; never while the app lock is on.
    pub name_in_controls: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            quality: Quality::Standard,
            stereo: false,
            source: Source::Standard,
            keep_screen_on: false,
            lock_timeout: 0,
            transcribe_language: "auto".into(),
            mic: Mic::Auto,
            pause_on_call: true,
            auto_transcribe: false,
            run_in_background: true,
            theme: "system".into(),
            wallpaper_colour: true,
            reduce_transparency: false,
            name_in_controls: false,
        }
    }
}

static CACHE: Mutex<Option<Settings>> = Mutex::new(None);

pub fn path() -> std::path::PathBuf {
    paths::config_dir().join("settings.json")
}

/// What can't be read is as it was at first, and what might have been turned off for your privacy stays off. A copy of the file as it
/// was is kept (intact.rs).
fn read_file() -> Settings {
    let (mut s, state) = intact::load_checked::<Settings>(&path());
    if state.suspect() {
        s.auto_transcribe = false;
        s.run_in_background = false;
        s.name_in_controls = false;
    }
    if state == State::Damaged {
        let _ = intact::write(&path(), &serde_json::to_vec_pretty(&s).unwrap_or_default());
    }
    s
}

pub fn load() -> Settings {
    let mut c = CACHE.lock().unwrap();
    if let Some(s) = c.as_ref() {
        return s.clone();
    }
    let mut s: Settings = read_file();
    if s.transcribe_language.is_empty() || s.transcribe_language.len() > 8 {
        s.transcribe_language = "auto".into();
    }
    if !LOCK_TIMEOUTS.contains(&s.lock_timeout) {
        s.lock_timeout = 0;
    }
    *c = Some(s.clone());
    s
}

/// Saves a change; returns the settings after it.
pub fn update(f: impl FnOnce(&mut Settings)) -> Settings {
    let mut s = load();
    f(&mut s);
    *CACHE.lock().unwrap() = Some(s.clone());
    if intact::write(&path(), &serde_json::to_vec_pretty(&s).unwrap_or_default()).is_err() {
        crate::events::send(crate::events::Event::NotSaved);
    }
    s
}

/// Back to the defaults ("Forgot PIN?"): without a file they are. False: the file, or a copy of what couldn't be read, is
/// still there.
pub fn reset() -> bool {
    if !crate::data::recordings::remove(&path()) {
        return false;
    }
    let all = intact::forget(&paths::config_dir());
    *CACHE.lock().unwrap() = Some(Settings::default());
    all
}

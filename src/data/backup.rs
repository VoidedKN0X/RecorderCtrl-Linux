// SPDX-License-Identifier: GPL-3.0-only
//! A settings file (SettingsBackup.kt): RecorderCtrl's recording and speech-to-text settings as
//! JSON, the same format as the Android app's. No recordings, transcripts, speech model, PIN, or
//! app-lock and privacy settings are in it, and an import never changes those. Every field is
//! optional: a missing one leaves the current setting as it is.

use serde::{Deserialize, Serialize};

use crate::data::settings::{Mic, Quality, Settings, Source};

pub const FORMAT: &str = "recorderctrl-settings";
pub const VERSION: i32 = 1;
pub const MAX_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Backup {
    pub format: String,
    pub version: i32,
    pub app_version: Option<String>,
    pub created_at: Option<String>,
    pub quality: Option<String>,
    pub stereo: Option<bool>,
    pub source: Option<String>,
    pub mic: Option<String>,
    pub pause_on_call: Option<bool>,
    pub keep_screen_on: Option<bool>,
    pub transcribe_language: Option<String>,
    pub auto_transcribe: Option<bool>,
}

impl Default for Backup {
    fn default() -> Self {
        Backup {
            format: FORMAT.into(),
            version: VERSION,
            app_version: None,
            created_at: None,
            quality: None,
            stereo: None,
            source: None,
            mic: None,
            pause_on_call: None,
            keep_screen_on: None,
            transcribe_language: None,
            auto_transcribe: None,
        }
    }
}

/// Not a RecorderCtrl settings file, or one from a newer RecorderCtrl.
#[derive(Debug, PartialEq)]
pub enum BackupError {
    NotValid,
    TooNew,
}

pub fn export(s: &Settings, now: &str) -> String {
    let b = Backup {
        app_version: Some(env!("CARGO_PKG_VERSION").into()),
        created_at: Some(now.into()),
        quality: Some(s.quality.name().into()),
        stereo: Some(s.stereo),
        source: Some(s.source.name().into()),
        mic: Some(s.mic.name().into()),
        pause_on_call: Some(s.pause_on_call),
        keep_screen_on: Some(s.keep_screen_on),
        transcribe_language: Some(s.transcribe_language.clone()),
        auto_transcribe: Some(s.auto_transcribe),
        ..Backup::default()
    };
    serde_json::to_string_pretty(&b).unwrap_or_default()
}

pub fn parse(text: &str) -> Result<Backup, BackupError> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|_| BackupError::NotValid)?;
    if v.get("format").and_then(|f| f.as_str()) != Some(FORMAT) {
        return Err(BackupError::NotValid);
    }
    let b: Backup = serde_json::from_value(v).map_err(|_| BackupError::NotValid)?;
    if b.format != FORMAT {
        return Err(BackupError::NotValid);
    }
    if b.version > VERSION {
        return Err(BackupError::TooNew);
    }
    Ok(b)
}

fn valid_language(l: &str) -> bool {
    l == "auto" || ((2..=3).contains(&l.len()) && l.chars().all(|c| c.is_ascii_lowercase()))
}

/// The settings after importing [b]. The app lock and the privacy settings always stay.
pub fn apply(b: &Backup, cur: &Settings) -> Settings {
    let mut s = cur.clone();
    if let Some(q) = b.quality.as_deref().and_then(|n| Quality::ALL.into_iter().find(|x| x.name() == n)) {
        s.quality = q;
    }
    if let Some(v) = b.stereo {
        s.stereo = v;
    }
    if let Some(v) = b.source.as_deref().and_then(|n| Source::ALL.into_iter().find(|x| x.name() == n)) {
        s.source = v;
    }
    if let Some(v) = b.mic.as_deref().and_then(|n| Mic::ALL.into_iter().find(|x| x.name() == n)) {
        s.mic = v;
    }
    if let Some(v) = b.pause_on_call {
        s.pause_on_call = v;
    }
    if let Some(v) = b.keep_screen_on {
        s.keep_screen_on = v;
    }
    if let Some(l) = b.transcribe_language.as_deref().filter(|l| valid_language(l)) {
        s.transcribe_language = l.into();
    }
    if let Some(v) = b.auto_transcribe {
        s.auto_transcribe = v;
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut s = Settings::default();
        s.quality = Quality::Lossless;
        s.stereo = true;
        s.mic = Mic::Bluetooth;
        s.transcribe_language = "nl".into();
        let text = export(&s, "2026-01-02T10:00:00+01:00");
        let b = parse(&text).unwrap();
        let back = apply(&b, &Settings::default());
        assert_eq!(back.quality, Quality::Lossless);
        assert!(back.stereo);
        assert_eq!(back.mic, Mic::Bluetooth);
        assert_eq!(back.transcribe_language, "nl");
    }

    #[test]
    fn android_file() {
        let text = r#"{"format":"recorderctrl-settings","version":1,"appVersion":"0.13.0","createdAt":"2026-01-02","quality":"OPUS","source":"VOICE","transcribeLanguage":"xx-bad"}"#;
        let b = parse(text).unwrap();
        let s = apply(&b, &Settings::default());
        assert_eq!(s.quality, Quality::Opus);
        assert_eq!(s.source, Source::Voice);
        assert_eq!(s.transcribe_language, "auto");
        assert!(s.pause_on_call);
    }

    #[test]
    fn rejects() {
        assert_eq!(parse("{}"), Err(BackupError::NotValid));
        assert_eq!(parse(r#"{"format":"recorderctrl-settings","version":9}"#), Err(BackupError::TooNew));
        assert_eq!(parse("nonsense"), Err(BackupError::NotValid));
    }
}

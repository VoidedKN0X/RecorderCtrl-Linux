// SPDX-License-Identifier: GPL-3.0-only
//! Transcripts (Transcripts.kt, Transcript.kt), stored next to their recordings as
//! `<recording file>.transcript.json`, encrypted at rest with the data key. An encrypted
//! transcript that can't be opened is never overwritten: it shows as unreadable, and making the
//! transcript again first moves it aside as `….transcript.json.unreadable`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::data::{keys, paths};
use crate::events::{self, Event};
use crate::stt::whisper::Segment;

pub const SUFFIX: &str = ".transcript.json";
const ASIDE: &str = ".unreadable";

/// Held while a transcript file is read, written or deleted.
pub static FILE_LOCK: Mutex<()> = Mutex::new(());

static SEARCH: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
static UNREADABLE: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// A recording's transcript.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transcript {
    #[serde(default = "one")]
    pub version: i32,
    /// The recording's file name in RecorderCtrl's storage.
    pub recording: String,
    /// Whisper's language code ("en", "nl", …), detected or chosen.
    #[serde(default)]
    pub language: String,
    /// The model file it was made with, e.g. ggml-base.bin.
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub segments: Vec<Segment>,
    /// A line was corrected by hand: making the transcript again would lose that.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub edited: bool,
}

fn one() -> i32 {
    1
}

impl Transcript {
    /// All text on one line, for search.
    pub fn full_text(&self) -> String {
        self.segments.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" ")
    }

    /// Corrects line [index]: its times stay, an empty text takes the line out. False when that line no
    /// longer reads [old] (the transcript was made again meanwhile); then nothing changes.
    pub fn correct(&mut self, index: usize, old: &Segment, text: &str) -> bool {
        if self.segments.get(index) != Some(old) {
            return false;
        }
        let text = clean(text);
        if text.is_empty() {
            self.segments.remove(index);
        } else {
            self.segments[index].text = text;
        }
        self.edited = true;
        true
    }
}

pub fn is_transcript_file(name: &str) -> bool {
    name.contains(SUFFIX)
}

fn file_for(recording_file: &str) -> PathBuf {
    paths::recordings_dir().join(format!("{recording_file}{SUFFIX}"))
}

/// Recording file name → its transcript's text, for searching the list.
pub fn search() -> HashMap<String, String> {
    SEARCH.lock().unwrap().clone().unwrap_or_default()
}

/// Recordings whose transcript is encrypted and can't be opened right now.
pub fn unreadable() -> HashSet<String> {
    UNREADABLE.lock().unwrap().clone().unwrap_or_default()
}

fn decode(plain: &[u8]) -> Option<Transcript> {
    serde_json::from_slice(plain).ok()
}

enum Read {
    Ok(Transcript),
    Unreadable,
    Nothing,
}

fn read(f: &PathBuf, migrate: bool) -> Read {
    let _g = FILE_LOCK.lock().unwrap();
    // (There, but it can't be read: never taken for "no transcript".)
    let bytes = match crate::intact::bytes(f) {
        Ok(Some(b)) => b,
        Ok(None) => return Read::Nothing,
        Err(_) => return Read::Unreadable,
    };
    let sealed = keys::is_sealed(&bytes);
    let plain = if sealed { keys::get(false).and_then(|k| keys::open(&k, &bytes)) } else { Some(bytes.clone()) };
    let Some(plain) = plain else { return Read::Unreadable };
    let Some(t) = decode(&plain) else {
        // (A copy stays until the recording goes: "Transcribe" makes a new one in its place.)
        return if crate::intact::damaged(f) == crate::intact::State::Damaged { Read::Nothing } else { Read::Unreadable };
    };
    if migrate && !sealed {
        // A plain transcript from before encryption: replaced by its encrypted copy.
        if let Some(b) = keys::get(true).and_then(|k| keys::seal(&k, &plain)) {
            let _ = paths::write_atomic(f, &b);
        }
    }
    Read::Ok(t)
}

/// Puts back a transcript that was moved aside when it opens now and nothing replaced it.
fn restore_aside() {
    let dir = paths::recordings_dir();
    let Ok(rd) = std::fs::read_dir(&dir) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !name.ends_with(&format!("{SUFFIX}{ASIDE}")) {
            continue;
        }
        let _g = FILE_LOCK.lock().unwrap();
        let base = dir.join(name.trim_end_matches(ASIDE));
        let recording = dir.join(base.file_name().unwrap().to_string_lossy().trim_end_matches(SUFFIX));
        if !base.exists() && recording.is_file()
            && let Ok(bytes) = std::fs::read(e.path())
                && keys::is_sealed(&bytes) && keys::get(false).and_then(|k| keys::open(&k, &bytes)).and_then(|p| decode(&p)).is_some() {
                    let _ = std::fs::rename(e.path(), &base);
                }
    }
}

/// Reads every transcript's text for search, and encrypts plain ones. Worker thread.
pub fn load() {
    keys::get(true);
    restore_aside();
    let mut map = HashMap::new();
    let mut bad = HashSet::new();
    if let Ok(rd) = std::fs::read_dir(paths::recordings_dir()) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.strip_suffix(".new").is_some_and(|n| n.ends_with(SUFFIX)) {
                // What a cut-off write left.
                let _g = FILE_LOCK.lock().unwrap();
                let _ = std::fs::remove_file(e.path());
                continue;
            }
            if !name.ends_with(SUFFIX) {
                continue;
            }
            let rec = name.trim_end_matches(SUFFIX).to_string();
            match read(&e.path(), true) {
                Read::Ok(t) => {
                    map.insert(rec, t.full_text());
                }
                Read::Unreadable => {
                    bad.insert(rec);
                }
                Read::Nothing => {}
            }
        }
    }
    *SEARCH.lock().unwrap() = Some(map);
    *UNREADABLE.lock().unwrap() = Some(bad);
    events::send(Event::Transcripts);
}

/// Tries the transcripts that couldn't be opened again.
pub fn retry() {
    keys::again();
    load();
}

/// The transcript of [recording_file], or None. Worker thread.
pub fn get(recording_file: &str) -> Option<Transcript> {
    let f = file_for(recording_file);
    let r = if f.is_file() { read(&f, false) } else { Read::Nothing };
    let mut u = UNREADABLE.lock().unwrap();
    let set = u.get_or_insert_with(HashSet::new);
    match r {
        Read::Ok(t) => {
            set.remove(recording_file);
            Some(t)
        }
        Read::Unreadable => {
            set.insert(recording_file.to_string());
            None
        }
        Read::Nothing => {
            set.remove(recording_file);
            None
        }
    }
}

/// Corrects one line of a recording's transcript ([Transcript::correct]); true when it is saved.
/// Worker thread.
pub fn correct(recording_file: &str, index: usize, old: &Segment, text: &str) -> bool {
    get(recording_file).is_some_and(|mut t| t.correct(index, old, text) && save(&t))
}

fn move_aside(base: &PathBuf) -> bool {
    let mut aside = PathBuf::from(format!("{}{ASIDE}", base.display()));
    if aside.exists() {
        aside = PathBuf::from(format!("{}{ASIDE}.{}", base.display(), paths::now_ms()));
    }
    std::fs::rename(base, aside).is_ok()
}

/// Whether a new transcript may take the place of what is [there]. What can't be read or opened now is set aside
/// first instead.
fn replaceable(there: std::io::Result<Vec<u8>>, key: impl FnOnce() -> Option<[u8; 32]>) -> bool {
    match there {
        Ok(old) => !keys::is_sealed(&old) || key().is_some_and(|k| keys::open(&k, &old).is_some()),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Saves [t]; true when it worked. Worker thread.
pub fn save(t: &Transcript) -> bool {
    let ok = (|| {
        let _g = FILE_LOCK.lock().unwrap();
        let base = file_for(&t.recording);
        if !replaceable(std::fs::read(&base), || keys::get(false)) && !move_aside(&base) {
            return false;
        }
        let Ok(plain) = serde_json::to_vec(t) else { return false };
        let bytes = keys::get(true).and_then(|k| keys::seal(&k, &plain)).unwrap_or_else(|| {
            keys::when_there(super::recordings::seal_plain);
            plain
        });
        paths::write_atomic(&base, &bytes).is_ok()
    })();
    if ok {
        SEARCH.lock().unwrap().get_or_insert_with(HashMap::new).insert(t.recording.clone(), t.full_text());
        UNREADABLE.lock().unwrap().get_or_insert_with(HashSet::new).remove(&t.recording);
        events::send(Event::Transcripts);
    }
    ok
}

/// A transcript that couldn't be read (of which a copy is kept), for the message that says so.
pub fn unread_file() -> PathBuf {
    let dir = paths::recordings_dir();
    let kept = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned());
    let name = kept.filter_map(|n| n.find(&format!("{SUFFIX}.unreadable-")).map(|i| n[..i + SUFFIX.len()].to_string())).next();
    dir.join(name.unwrap_or_else(|| SUFFIX.into()))
}

/// Deletes a recording's transcript with every temporary or set-aside copy of it.
/// False: one of them is still there.
pub fn delete_files(recording_file: &str) -> bool {
    delete_files_in(&paths::recordings_dir(), recording_file)
}

pub fn delete_files_in(dir: &std::path::Path, recording_file: &str) -> bool {
    let _g = FILE_LOCK.lock().unwrap();
    let prefix = format!("{recording_file}{SUFFIX}");
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) => return e.kind() == std::io::ErrorKind::NotFound,
    };
    let mut ok = true;
    for e in rd.flatten() {
        if e.file_name().to_string_lossy().starts_with(&prefix) {
            ok &= super::recordings::remove(&e.path());
        }
    }
    ok
}

/// False: it (or a copy that was kept of it) is still there.
pub fn delete(recording_file: &str) -> bool {
    if !delete_files(recording_file) {
        return false;
    }
    if let Some(m) = SEARCH.lock().unwrap().as_mut() {
        m.remove(recording_file);
    }
    if let Some(u) = UNREADABLE.lock().unwrap().as_mut() {
        u.remove(recording_file);
    }
    events::send(Event::Transcripts);
    true
}

/// Whether a recording has a transcript (or one kept aside). Reads the folder.
pub fn has_any(recording_file: &str) -> bool {
    let prefix = format!("{recording_file}{SUFFIX}");
    std::fs::read_dir(paths::recordings_dir()).map(|rd| rd.flatten().any(|e| {
        let n = e.file_name().to_string_lossy().to_string();
        n.starts_with(&prefix) && !n.ends_with(".new")
    })).unwrap_or(false)
}

pub fn clear() {
    *SEARCH.lock().unwrap() = Some(HashMap::new());
    *UNREADABLE.lock().unwrap() = Some(HashSet::new());
    events::send(Event::Transcripts);
}

// ---------- Plain text and SubRip (TranscriptWriter) ----------

/// Trims, and turns line breaks and runs of spaces into single spaces.
pub fn clean(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// One line per segment, no timestamps.
pub fn to_txt(segments: &[Segment]) -> String {
    let mut out = String::new();
    for s in segments {
        let t = clean(&s.text);
        if !t.is_empty() {
            out.push_str(&t);
            out.push('\n');
        }
    }
    out
}

/// `01:02:03,045`.
pub fn srt_time(ms: i64) -> String {
    let v = ms.max(0);
    format!("{:02}:{:02}:{:02},{:03}", v / 3_600_000, (v / 60_000) % 60, (v / 1000) % 60, v % 1000)
}

/// SubRip: numbered cues, times, the text and a blank line; a cue never ends before it starts.
pub fn to_srt(segments: &[Segment]) -> String {
    let mut out = String::new();
    let mut n = 0;
    for s in segments {
        let t = clean(&s.text);
        if t.is_empty() {
            continue;
        }
        n += 1;
        let start = s.start_ms.max(0);
        let end = s.end_ms.max(start);
        out.push_str(&format!("{n}\n{} --> {}\n{t}\n\n", srt_time(start), srt_time(end)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(a: i64, b: i64, t: &str) -> Segment {
        Segment { start_ms: a, end_ms: b, text: t.into() }
    }

    #[test]
    fn only_a_transcript_that_opens_is_replaced() {
        use std::io::ErrorKind;
        let k = [7; 32];
        let sealed = keys::seal(&k, b"{}").unwrap();
        assert!(replaceable(Err(ErrorKind::NotFound.into()), || None));
        assert!(replaceable(Ok(b"{}".to_vec()), || None));
        assert!(replaceable(Ok(sealed.clone()), || Some(k)));
        assert!(!replaceable(Ok(sealed.clone()), || None));
        assert!(!replaceable(Ok(sealed), || Some([8; 32])));
        assert!(!replaceable(Err(ErrorKind::PermissionDenied.into()), || Some(k)));
    }

    #[test]
    fn srt() {
        let s = vec![seg(0, 1500, " Hello  there\n"), seg(1500, 1000, "  "), seg(3_723_045, 3_724_000, "Bye")];
        assert_eq!(to_srt(&s), "1\n00:00:00,000 --> 00:00:01,500\nHello there\n\n2\n01:02:03,045 --> 01:02:04,000\nBye\n\n");
        assert_eq!(to_txt(&s), "Hello there\nBye\n");
    }

    #[test]
    fn android_json() {
        let j = r#"{"version":1,"recording":"rec_1.m4a","language":"nl","model":"ggml-base.bin","createdAt":5,"segments":[{"startMs":0,"endMs":2000,"text":"Hallo"}]}"#;
        let t: Transcript = serde_json::from_str(j).unwrap();
        assert_eq!(t.segments[0].text, "Hallo");
        assert_eq!(t.full_text(), "Hallo");
        // A transcript nobody corrected is written as Android writes it.
        assert!(!t.edited && !serde_json::to_string(&t).unwrap().contains("edited"));
    }

    #[test]
    fn corrections() {
        let segments = vec![seg(0, 1500, " Helo there"), seg(1500, 2000, "Thanks for watching!"), seg(2000, 3000, "Bye")];
        let mut t = Transcript { version: 1, recording: "rec_1.m4a".into(), language: "en".into(), model: String::new(), created_at: 5, segments: segments.clone(), edited: false };
        assert!(t.correct(0, &segments[0], "  Hello\nthere "));
        assert_eq!(t.segments[0], seg(0, 1500, "Hello there"));
        // Emptied: the line goes, the others keep their times.
        assert!(t.correct(1, &segments[1], " \n"));
        assert_eq!(to_srt(&t.segments), "1\n00:00:00,000 --> 00:00:01,500\nHello there\n\n2\n00:00:02,000 --> 00:00:03,000\nBye\n\n");
        // Another line stands there now, or none: nothing changes.
        let before = t.clone();
        assert!(!t.correct(0, &segments[0], "x") && !t.correct(7, &segments[2], "x"));
        assert_eq!(t, before);
        let again: Transcript = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert!(again.edited && again == t);
    }
}

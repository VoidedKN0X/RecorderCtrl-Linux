// SPDX-License-Identifier: GPL-3.0-only
//! The recordings (Recordings.kt): audio files in RecorderCtrl's private folder, which other apps
//! don't read, and a small index with their names and lengths. Other apps only get a recording
//! when you share it or save a copy.
//!
//! The index (`recordings.json`) is encrypted at rest with the data key (see keys.rs); the audio
//! files are not (they rely on the phone's storage encryption). An index that can't be opened is
//! kept aside, never overwritten, and gives its names back once it opens again. Recordings cut
//! off by a crash or power loss (`.part` files) are kept when they can still be read.
//!
//! Everything here that touches files runs on worker threads; [`list`] is a cheap snapshot.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::intact::{self, State};
use crate::data::{keys, paths, transcripts};
use crate::events::{self, Event};

/// One saved recording.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recording {
    pub id: i64,
    pub file: String,
    pub name: String,
    pub created_at: i64,
    pub duration_ms: i64,
    pub size_bytes: i64,
    pub mime: String,
    /// Moments marked while recording (ms from the start), in order.
    #[serde(default)]
    pub bookmarks: Vec<i64>,
}

impl Recording {
    pub fn path(&self) -> PathBuf {
        paths::recordings_dir().join(&self.file)
    }
    pub fn ext(&self) -> &str {
        self.file.rsplit_once('.').map(|x| x.1).unwrap_or("m4a")
    }
}

const INDEX: &str = "recordings.json";
const INDEX_ASIDE: &str = "recordings.json.unreadable";

static LIST: Mutex<Vec<Recording>> = Mutex::new(Vec::new());
static LOCK: Mutex<()> = Mutex::new(());
static LOADED: AtomicBool = AtomicBool::new(false);
/// An index that can't be opened couldn't be moved aside: nothing is written over it in this run.
static BLOCKED: AtomicBool = AtomicBool::new(false);

pub fn list() -> Vec<Recording> {
    LIST.lock().unwrap().clone()
}

pub fn get(id: i64) -> Option<Recording> {
    LIST.lock().unwrap().iter().find(|r| r.id == id).cloned()
}

pub fn loaded() -> bool {
    LOADED.load(Ordering::SeqCst)
}

pub fn index_path() -> PathBuf {
    paths::files_dir().join(INDEX)
}

pub fn mime_of(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|x| x.1.to_lowercase()).as_deref() {
        Some("ogg") | Some("opus") => "audio/ogg",
        Some("m4a") | Some("mp4") | Some("aac") => "audio/mp4",
        Some("wav") => "audio/wav",
        _ => "audio/*",
    }
}

/// The length of an audio file in ms (0 when it can't be read). Worker thread.
pub fn duration_of(f: &Path) -> i64 {
    crate::rec::media::duration_ms(f)
}

fn decode(plain: &[u8]) -> Option<Vec<Recording>> {
    serde_json::from_slice(plain).ok()
}

fn open_sealed(bytes: &[u8]) -> Option<Vec<u8>> {
    let key = keys::get(false)?;
    keys::open(&key, bytes)
}

/// The lists of recordings that are kept because they couldn't be read. Err: the folder can't be listed.
fn aside_indexes() -> std::io::Result<Vec<PathBuf>> {
    kept_copies(&paths::files_dir())
}

fn kept_copies(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let list = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        l => l?,
    };
    let mut v = vec![];
    for e in list {
        let e = e?;
        if e.file_name().to_string_lossy().starts_with(INDEX_ASIDE) {
            v.push(e.path());
        }
    }
    v.sort();
    Ok(v)
}

/// Nothing is at [p] any more. (Not to be seen is not gone.)
pub fn remove(p: &Path) -> bool {
    std::fs::remove_file(p).is_ok() || gone(p)
}

fn gone(p: &Path) -> bool {
    p.symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

/// [list] without the recordings whose file is gone from [dir], and whether that is certain. A folder that can't be
/// looked into says nothing: then all stay, and nothing may be saved or deleted because of it.
fn still_there(dir: &Path, list: Vec<Recording>) -> (Vec<Recording>, bool) {
    if std::fs::read_dir(dir).is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound) {
        return (list, false);
    }
    (list.into_iter().filter(|r| !gone(&dir.join(&r.file))).collect(), true)
}

fn move_index_aside() -> bool {
    let mut aside = paths::files_dir().join(INDEX_ASIDE);
    if aside.exists() {
        aside = paths::files_dir().join(format!("{INDEX_ASIDE}.{}", paths::now_ms()));
    }
    std::fs::rename(index_path(), aside).is_ok()
}

fn recover_aside() -> Vec<(PathBuf, Vec<Recording>)> {
    aside_indexes()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|f| {
            let bytes = std::fs::read(&f).ok()?;
            if !keys::is_sealed(&bytes) {
                return None;
            }
            let list = open_sealed(&bytes).and_then(|p| decode(&p))?;
            Some((f, list))
        })
        .collect()
}

/// Writes the index in one step. Without a data key a new one is an ordinary file for now ([seal_plain]), but
/// never in place of an encrypted one.
fn write(list: &[Recording]) -> bool {
    if BLOCKED.load(Ordering::SeqCst) {
        return false;
    }
    let Ok(plain) = serde_json::to_vec(list) else { return false };
    let bytes = match keys::get(true).and_then(|k| keys::seal(&k, &plain)) {
        Some(b) => b,
        None if !may_be_plain(&intact::bytes(&index_path())) => return false,
        None => {
            keys::when_there(seal_plain);
            plain
        }
    };
    intact::write(&index_path(), &bytes).is_ok()
}

/// Only over nothing, or over another ordinary file.
fn may_be_plain(there: &std::io::Result<Option<Vec<u8>>>) -> bool {
    matches!(there, Ok(b) if !b.as_deref().is_some_and(keys::is_sealed))
}

/// The keyring answered after all: what was saved as ordinary files is encrypted, and what couldn't be opened is read.
/// What fails here is tried again at the next start. Worker thread.
pub fn seal_plain() {
    recover();
    {
        let _g = LOCK.lock().unwrap();
        seal_file(&index_path());
    }
    transcripts::load();
}

/// Encrypts [p] if it's an ordinary file, and removes what a cut-off write of it left. True when it is encrypted
/// (read back) or not there.
fn seal_file(p: &Path) -> bool {
    if let (Some(dir), Some(name)) = (p.parent(), p.file_name().and_then(|n| n.to_str())) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with(&format!("{name}.")) && n.ends_with(".tmp") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let now = || intact::bytes(p);
    match now() {
        Ok(None) => return true,
        Ok(Some(b)) if keys::is_sealed(&b) => return true,
        Ok(Some(b)) => {
            let Some(s) = keys::get(true).and_then(|k| keys::seal(&k, &b)) else { return false };
            if intact::write(p, &s).is_err() {
                return false;
            }
        }
        Err(_) => return false,
    }
    now().is_ok_and(|b| b.as_deref().is_some_and(keys::is_sealed))
}

fn file_stem(name: &str) -> &str {
    name.rsplit_once('.').map(|x| x.0).unwrap_or(name)
}

/// [saved] with what the indexes that were set aside know of it.
fn merged(mut saved: Vec<Recording>, recovered: &[(PathBuf, Vec<Recording>)]) -> Vec<Recording> {
    for (_, old) in recovered {
        let have: std::collections::HashSet<String> = saved.iter().map(|r| r.file.clone()).collect();
        saved = saved
            .into_iter()
            .map(|cur| match old.iter().find(|o| o.file == cur.file) {
                // Only over an entry rebuilt from its file (named after it), never over a name chosen since.
                Some(was) if cur.name == file_stem(&cur.file) => was.clone(),
                // Named since: that name stays, and it gets its bookmarks and date back.
                Some(was) if cur.bookmarks.is_empty() => Recording { created_at: was.created_at, bookmarks: was.bookmarks.clone(), ..cur },
                _ => cur,
            })
            .collect();
        saved.extend(old.iter().filter(|o| !have.contains(&o.file)).cloned());
    }
    saved
}

/// Names and bookmarks from an index that was set aside because the keyring didn't answer at the start (it
/// has by now). Worker thread.
pub fn recover() {
    if !loaded() || aside_indexes().is_ok_and(|v| v.is_empty()) {
        return;
    }
    let _g = LOCK.lock().unwrap();
    let recovered = recover_aside();
    if recovered.is_empty() {
        return;
    }
    let dir = paths::recordings_dir();
    let cur = LIST.lock().unwrap().clone();
    let (mut next, sure) = still_there(&dir, merged(cur, &recovered));
    next.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    *LIST.lock().unwrap() = next.clone();
    if sure && write(&next) {
        for (f, _) in recovered {
            let _ = std::fs::remove_file(f);
        }
    }
    events::send(Event::Recordings);
}

/// Reads the index, keeps recordings whose file is there, and recovers ones that were cut off.
/// [active] is the file being recorded right now, which is left alone. Worker thread.
pub fn load(active: Option<&Path>) {
    let _g = LOCK.lock().unwrap();
    let dir = paths::recordings_dir();
    let key = keys::get(true);
    if key.is_none() {
        keys::when_there(seal_plain);
    }
    let bytes = intact::bytes(&index_path()).unwrap_or_else(|_| {
        BLOCKED.store(true, Ordering::SeqCst);
        None
    });
    let was_sealed = bytes.as_deref().is_some_and(keys::is_sealed);
    let plain = match &bytes {
        Some(b) if was_sealed => open_sealed(b),
        Some(b) => Some(b.clone()),
        None => None,
    };
    if was_sealed && plain.is_none() && !move_index_aside() {
        BLOCKED.store(true, Ordering::SeqCst);
    }
    // What can't be read costs only itself, and a copy of the whole index is kept.
    let (on_disk, state) = plain.as_deref().map_or_else(|| (vec![], State::Missing), |p| intact::parse::<Vec<Recording>>(&index_path(), p));
    if state == State::Untouchable {
        BLOCKED.store(true, Ordering::SeqCst);
    }
    let recovered = recover_aside();
    let saved = merged(on_disk.clone(), &recovered);
    // A recording interrupted by a crash or power loss: kept when it can still be read.
    let mut rescued_names = std::collections::HashSet::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            if !name.ends_with(".part") || active.is_some_and(|a| a == p) {
                continue;
            }
            if name.ends_with(".wav.part") {
                crate::rec::wav::repair(&p);
            }
            let target = dir.join(name.trim_end_matches(".part"));
            rescued_names.insert(name.trim_end_matches(".part").to_string());
            // One that can't be read now stays as it is and is tried again at the next start; only what
            // holds no sound at all (just a file header) goes.
            if crate::rec::media::scan(&p) > 0 {
                let _ = std::fs::rename(&p, &target);
            } else if e.metadata().is_ok_and(|m| (m.len() as i64) < HEADER_ONLY) {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    let rescued: std::collections::HashSet<String> = rescued_names;
    let (known, sure) = still_there(&dir, saved);
    let names: std::collections::HashSet<String> = known.iter().map(|r| r.file.clone()).collect();
    let mut found = vec![];
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            if !p.is_file() || name.ends_with(".part") || name.ends_with(".new") || transcripts::is_transcript_file(&name) || names.contains(&name) {
                continue;
            }
            let d = if rescued.contains(&name) { crate::rec::media::scan(&p) } else { duration_of(&p) };
            if d > 0 {
                let modified = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|t| t.as_millis() as i64).unwrap_or(0);
                let size = e.metadata().map(|m| m.len() as i64).unwrap_or(0);
                found.push(Recording { id: modified, file: name.clone(), name: file_stem(&name).to_string(), created_at: modified, duration_ms: d, size_bytes: size, mime: mime_of(&name).into(), bookmarks: vec![] });
            }
        }
    }
    let mut all: Vec<Recording> = known;
    for mut f in found {
        if !all.iter().any(|r| r.file == f.file) {
            // (Two files copied in within the same millisecond: each needs an id of its own.)
            while all.iter().any(|r| r.id == f.id) {
                f.id += 1;
            }
            all.push(f);
        }
    }
    all.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    *LIST.lock().unwrap() = all.clone();
    LOADED.store(true, Ordering::SeqCst);
    if !sure {
        // The list on disk, and what was set aside, stay as they are.
    } else if all != on_disk || state == State::Damaged {
        if write(&all) {
            for (f, _) in recovered {
                let _ = std::fs::remove_file(f);
            }
        }
    } else if bytes.is_some() && !was_sealed && key.is_some() {
        // A plain index from before encryption: replaced by its encrypted copy.
        write(&all);
    }
    events::send(Event::Recordings);
}

fn change(f: impl FnOnce(Vec<Recording>) -> Vec<Recording>) {
    let _g = LOCK.lock().unwrap();
    let cur = LIST.lock().unwrap().clone();
    let mut next = f(cur);
    next.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    *LIST.lock().unwrap() = next.clone();
    if !write(&next) && !BLOCKED.load(Ordering::SeqCst) {
        events::send(Event::NotSaved);
    }
    events::send(Event::Recordings);
}

/// A new file to record into; it gets its real name when the recording is saved.
pub fn new_part_file(ext: &str, created_at: i64) -> PathBuf {
    paths::recordings_dir().join(format!("rec_{created_at}.{ext}.part"))
}

/// A file smaller than this holds no sound, just a header.
const HEADER_ONLY: i64 = 4096;

/// Why a recording isn't in the list.
#[derive(Debug, PartialEq)]
pub enum NotAdded {
    /// There was no sound in it.
    Empty,
    /// It can't be read now: the file stays, and the next start tries again.
    Kept,
}

/// Adds a finished recording; returns it, or None when the file is empty or unreadable. Worker thread.
pub fn add(part: &Path, name: &str, created_at: i64, bookmarks: &[i64]) -> Result<Recording, NotAdded> {
    let Some(fname) = part.file_name().and_then(|n| n.to_str()).map(|n| n.trim_end_matches(".part").to_string()) else { return Err(NotAdded::Kept) };
    let d = duration_of(part);
    let size = std::fs::metadata(part).map_or(0, |m| m.len() as i64);
    if d <= 0 {
        // (As at the start: only what holds no sound at all, just a file header, goes.)
        if size >= HEADER_ONLY {
            return Err(NotAdded::Kept);
        }
        let _ = std::fs::remove_file(part);
        return Err(NotAdded::Empty);
    }
    if std::fs::rename(part, paths::recordings_dir().join(&fname)).is_err() {
        return Err(NotAdded::Kept);
    }
    let mut marks: Vec<i64> = bookmarks.iter().copied().filter(|b| (0..=d).contains(b)).collect();
    marks.sort();
    marks.dedup();
    let r = Recording { id: created_at, file: fname.clone(), name: name.chars().take(80).collect(), created_at, duration_ms: d, size_bytes: size, mime: mime_of(&fname).into(), bookmarks: marks };
    let r2 = r.clone();
    change(move |l| {
        let mut l: Vec<Recording> = l.into_iter().filter(|x| x.file != r2.file).collect();
        l.push(r2);
        l
    });
    Ok(r)
}

/// Trims or cuts [r] into a new recording named [name] (the original stays). Bookmarks move along.
pub fn edit(r: &Recording, mode: crate::rec::editor::Mode, start_ms: i64, end_ms: i64, name: &str) -> Option<Recording> {
    let now = paths::now_ms().max(r.created_at + 1);
    let part = new_part_file(r.ext(), now);
    if crate::rec::editor::edit(&r.path(), &part, mode, start_ms, end_ms).is_err() {
        let _ = std::fs::remove_file(&part);
        return None;
    }
    let marks = crate::rec::editor::map_bookmarks(mode, &r.bookmarks, start_ms, end_ms);
    let r = add(&part, name, now, &marks);
    if r.is_err() {
        // (The original is still there.)
        let _ = std::fs::remove_file(&part);
    }
    r.ok()
}

pub fn rename(id: i64, name: &str) {
    let name: String = name.trim().chars().take(80).collect();
    if name.is_empty() {
        return;
    }
    change(move |l| l.into_iter().map(|mut r| {
        if r.id == id {
            r.name = name.clone();
        }
        r
    }).collect());
}

/// Deletes the recording and its transcript.
/// False: its file or a transcript is still there (then it stays in the list too, or it would be back at the
/// next start as if it had never been deleted).
pub fn delete(r: &Recording) -> bool {
    if !delete_from(&paths::recordings_dir(), &r.file) {
        return false;
    }
    let id = r.id;
    change(move |l| l.into_iter().filter(|x| x.id != id).collect());
    true
}

/// The files of a recording; what is gone already counts as deleted.
fn delete_from(dir: &Path, file: &str) -> bool {
    transcripts::delete_files_in(dir, file) & remove(&dir.join(file))
}

/// Saves a copy to ~/Recordings/RecorderCtrl, where other apps can see it. Returns its path.
pub fn export_copy(r: &Recording) -> Option<PathBuf> {
    let target = paths::unique(&paths::public_dir(), &paths::safe_name(&r.name), r.ext());
    match std::fs::copy(r.path(), &target) {
        Ok(_) => Some(target),
        Err(_) => {
            let _ = std::fs::remove_file(&target);
            None
        }
    }
}

/// A copy named after the recording, for another app (Share). Returns its path.
pub fn share_copy(r: &Recording) -> Option<PathBuf> {
    let dir = paths::share_dir();
    let target = dir.join(format!("{}.{}", paths::safe_name(&r.name), r.ext()));
    let _ = std::fs::remove_file(&target);
    std::fs::copy(r.path(), &target).ok()?;
    Some(target)
}

/// Removes everything, transcripts included ("Forgot PIN?"). True when no file is left.
pub fn delete_all() -> bool {
    {
        let _g = transcripts::FILE_LOCK.lock().unwrap();
        if let Ok(rd) = std::fs::read_dir(paths::recordings_dir()) {
            for e in rd.flatten() {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let copies = {
        let _g = LOCK.lock().unwrap();
        let kept = aside_indexes().is_ok_and(|v| v.iter().fold(true, |ok, f| remove(f) & ok));
        BLOCKED.store(false, Ordering::SeqCst);
        // (An empty one is written after this.)
        remove(&index_path()) & kept & intact::forget(&paths::files_dir()) & intact::forget(&paths::recordings_dir())
    };
    change(|_| vec![]);
    copies && std::fs::read_dir(paths::recordings_dir()).is_ok_and(|mut d| d.next().is_none())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_that_cant_be_read_is_kept() {
        gst::init().unwrap();
        let part = std::env::temp_dir().join(format!("rc-kept-{}.wav.part", std::process::id()));
        std::fs::write(&part, vec![7u8; 5000]).unwrap();
        assert_eq!(add(&part, "One", 1, &[]).unwrap_err(), NotAdded::Kept);
        assert_eq!(std::fs::metadata(&part).unwrap().len(), 5000);
        // Just a header: nothing was lost.
        std::fs::write(&part, [7u8; 44]).unwrap();
        assert_eq!(add(&part, "One", 1, &[]).unwrap_err(), NotAdded::Empty);
        assert!(!part.exists());
    }

    #[test]
    fn a_name_chosen_without_the_index_keeps_the_bookmarks() {
        let rec = |file: &str, name: &str, at: i64, marks: &[i64]| Recording { id: at, file: file.into(), name: name.into(), created_at: at, duration_ms: 9000, size_bytes: 5, mime: "audio/mp4".into(), bookmarks: marks.to_vec() };
        let old = vec![(PathBuf::new(), vec![rec("rec_1.m4a", "Monday", 1, &[1500]), rec("rec_2.m4a", "Tuesday", 2, &[2500]), rec("rec_3.m4a", "Gone", 3, &[])])];
        // Rebuilt from the files; the first one was given a name since, the third isn't in the list any more.
        let all = merged(vec![rec("rec_1.m4a", "My name", 11, &[]), rec("rec_2.m4a", "rec_2", 12, &[]), rec("rec_4.m4a", "New", 14, &[700])], &old);
        assert_eq!(all[0], Recording { id: 11, ..rec("rec_1.m4a", "My name", 1, &[1500]) });
        assert_eq!(all[1], rec("rec_2.m4a", "Tuesday", 2, &[2500]));
        assert_eq!(all[2], rec("rec_4.m4a", "New", 14, &[700]));
        assert_eq!(all[3].file, "rec_3.m4a");
    }

    #[test]
    fn a_half_delete_is_finished_the_next_time() {
        let d = std::env::temp_dir().join(format!("recorderctrl-half-{}", std::process::id()));
        // A folder with something in it can't be deleted as a file, by nobody.
        let words = d.join("rec_1.m4a.transcript.json");
        std::fs::create_dir_all(words.join("x")).unwrap();
        for f in ["rec_1.m4a", "rec_2.m4a"] {
            std::fs::write(d.join(f), b"x").unwrap();
        }
        assert!(!delete_from(&d, "rec_1.m4a") && !d.join("rec_1.m4a").exists());
        std::fs::remove_dir_all(&words).unwrap();
        std::fs::write(&words, b"{}").unwrap();
        assert!(delete_from(&d, "rec_1.m4a") && delete_from(&d, "rec_1.m4a"));
        assert!(!words.exists() && d.join("rec_2.m4a").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn an_ordinary_index_is_encrypted_once_there_is_a_key() {
        let d = std::env::temp_dir().join(format!("recorderctrl-seal-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("recordings.json");
        assert!(may_be_plain(&intact::bytes(&p)));
        std::fs::write(&p, b"[1]").unwrap();
        std::fs::write(d.join("recordings.json.1-0.tmp"), b"[").unwrap();
        assert!(may_be_plain(&intact::bytes(&p)));
        keys::set_for_test([7; 32]);
        assert!(seal_file(&p));
        assert!(!may_be_plain(&intact::bytes(&p)) && !may_be_plain(&Err(std::io::ErrorKind::PermissionDenied.into())));
        let sealed = std::fs::read(&p).unwrap();
        assert_eq!(keys::open(&[7; 32], &sealed).unwrap(), b"[1]");
        // Nothing of the ordinary file is left, and a second time changes nothing.
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        assert!(seal_file(&p) && std::fs::read(&p).unwrap() == sealed);
        std::fs::remove_dir_all(&d).unwrap();
        assert!(seal_file(&p), "nothing there");
    }

    #[test]
    fn a_folder_that_cant_be_read_says_nothing() {
        use std::os::unix::fs::PermissionsExt;
        unsafe extern "C" {
            fn setfsuid(uid: u32) -> i32;
        }
        unsafe { setfsuid(65534) };
        let d = std::env::temp_dir().join(format!("recorderctrl-there-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a.m4a"), b"x").unwrap();
        let rec = |f: &str| Recording { id: 1, file: f.into(), name: format!("Name of {f}"), created_at: 1, duration_ms: 1, size_bytes: 1, mime: "audio/mp4".into(), bookmarks: vec![5] };
        let list = vec![rec("a.m4a"), rec("b.m4a")];
        assert!(still_there(&d, list.clone()) == (vec![rec("a.m4a")], true));
        // Neither to be listed nor to be entered; only not to be listed.
        for m in [0o000, 0o300] {
            std::fs::set_permissions(&d, std::fs::Permissions::from_mode(m)).unwrap();
            assert!(still_there(&d, list.clone()) == (list.clone(), false));
        }
        // To be listed but not to be entered.
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o400)).unwrap();
        assert!(still_there(&d, list.clone()).0 == list);
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::remove_dir_all(&d).unwrap();
        assert!(still_there(&d, list) == (vec![], true));
    }

    #[test]
    fn kept_copies_count_until_they_are_gone() {
        use std::os::unix::fs::PermissionsExt;
        unsafe extern "C" {
            fn setfsuid(uid: u32) -> i32;
        }
        // (Also refused when the tests run as root.)
        unsafe { setfsuid(65534) };
        let mode = |d: &std::path::Path, m| std::fs::set_permissions(d, std::fs::Permissions::from_mode(m)).unwrap();
        let kept = kept_copies;
        let d = std::env::temp_dir().join(format!("recorderctrl-kept-{}", std::process::id()));
        assert!(kept(&d).unwrap().is_empty(), "a folder that isn't there holds none");
        std::fs::create_dir_all(&d).unwrap();
        for n in ["recordings.json", "recordings.json.unreadable", "recordings.json.unreadable.17", "recordings.json.unreadable-20261225-1"] {
            std::fs::write(d.join(n), b"x").unwrap();
        }
        assert_eq!(kept(&d).unwrap().len(), 3);
        // Can't be listed: not the same as none.
        mode(&d, 0o300);
        assert!(kept(&d).is_err());
        mode(&d, 0o500);
        assert!(!remove(&d.join("recordings.json")) && remove(&d.join("other")));
        mode(&d, 0o700);
        assert!(remove(&d.join("recordings.json")) && !d.join("recordings.json").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }
}

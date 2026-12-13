// SPDX-License-Identifier: GPL-3.0-only
//! Where RecorderCtrl keeps things. Everything private lives in ~/.local/share/recorderctrl
//! (Android's filesDir, readable only by you): the recordings with their transcripts, the
//! speech model and the app lock's state. Settings live in ~/.config/recorderctrl.

use std::path::{Path, PathBuf};

fn ensure(p: PathBuf) -> PathBuf {
    let _ = std::fs::create_dir_all(&p);
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o700));
    p
}

/// Private app storage. RECORDERCTRL_DATA points it elsewhere (tests and checks on a device).
pub fn files_dir() -> PathBuf {
    if let Ok(d) = std::env::var("RECORDERCTRL_DATA") {
        return ensure(PathBuf::from(d));
    }
    ensure(gtk::glib::user_data_dir().join("recorderctrl"))
}

/// The recordings, `rec_<millis>.<ext>`, and their transcripts, `<file>.transcript.json`.
pub fn recordings_dir() -> PathBuf {
    ensure(files_dir().join("recordings"))
}

/// The one speech-to-text model.
pub fn models_dir() -> PathBuf {
    ensure(files_dir().join("models"))
}

pub fn config_dir() -> PathBuf {
    if let Ok(d) = std::env::var("RECORDERCTRL_DATA") {
        return ensure(PathBuf::from(d).join("config"));
    }
    ensure(gtk::glib::user_config_dir().join("recorderctrl"))
}

/// Copies handed to other apps with Share (named after the recording); emptied at every start.
pub fn share_dir() -> PathBuf {
    ensure(gtk::glib::user_cache_dir().join("recorderctrl").join("share"))
}

pub fn clean_share_dir() {
    let _ = std::fs::remove_dir_all(gtk::glib::user_cache_dir().join("recorderctrl").join("share"));
}

/// ~/Recordings/RecorderCtrl, where "Save a copy" puts recordings (Android's Recordings folder).
pub fn public_dir() -> PathBuf {
    let d = gtk::glib::home_dir().join("Recordings").join("RecorderCtrl");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Free space where the recordings are, in bytes (None when it can't be read).
pub fn free_space(dir: &Path) -> Option<u64> {
    use gtk::gio::prelude::FileExt;
    let f = gtk::gio::File::for_path(dir);
    let info = f.query_filesystem_info("filesystem::free", gtk::gio::Cancellable::NONE).ok()?;
    Some(info.attribute_uint64("filesystem::free"))
}

/// Writes through a temporary file and a rename, so a crash never leaves half a file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_file_name(format!("{}.new", path.file_name().and_then(|n| n.to_str()).unwrap_or("file")));
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

/// A file name without characters other apps or file systems choke on (Recordings.safeName).
pub fn safe_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect();
    let s: String = s.trim().chars().take(80).collect();
    if s.trim().is_empty() { "Recording".into() } else { s.trim().to_string() }
}

/// A path in [dir] for [name], with " (2)", " (3)" … when it's taken.
pub fn unique(dir: &Path, base: &str, ext: &str) -> PathBuf {
    let mut p = dir.join(format!("{base}.{ext}"));
    let mut n = 2;
    while p.exists() {
        p = dir.join(format!("{base} ({n}).{ext}"));
        n += 1;
    }
    p
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

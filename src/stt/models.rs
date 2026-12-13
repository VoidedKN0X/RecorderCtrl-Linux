// SPDX-License-Identifier: GPL-3.0-only
//! The speech-to-text model (ModelStore.kt, ModelHeader.kt): one whisper.cpp model, imported by
//! you from a file you downloaded yourself and copied into RecorderCtrl's private storage.
//! RecorderCtrl never downloads a model (it doesn't go online).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::data::paths;
use crate::events::{self, Event};

/// Where to find whisper.cpp models; opened in the browser, never downloaded by the app.
pub const MODELS_PAGE: &str = "https://github.com/ggml-org/whisper.cpp/blob/master/models/README.md";

pub const HEADER_BYTES: usize = 48;
const GGML_MAGIC: u32 = 0x6767_6d6c;
/// The smallest real model (tiny, quantised) is about 31 MB; large-v3 in f32 is about 6 GB.
pub const MIN_BYTES: u64 = 20 * 1024 * 1024;
pub const MAX_BYTES: u64 = 7 * 1024 * 1024 * 1024;
/// Room left on the phone after a model is copied in.
const SPARE_BYTES: u64 = 100 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModelSize {
    Tiny,
    Base,
    Small,
    Medium,
    Large,
    Turbo,
    Other,
}

/// What a whisper.cpp ggml model file says about itself in its first 48 bytes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Header {
    pub vocab: i32,
    pub audio_ctx: i32,
    pub audio_state: i32,
    pub audio_heads: i32,
    pub audio_layers: i32,
    pub text_ctx: i32,
    pub text_state: i32,
    pub text_heads: i32,
    pub text_layers: i32,
    pub mels: i32,
    pub ftype: i32,
}

impl Header {
    /// English-only models (".en") have one token fewer.
    pub fn multilingual(&self) -> bool {
        self.vocab >= 51865
    }
    pub fn size(&self) -> ModelSize {
        match self.audio_layers {
            4 => ModelSize::Tiny,
            6 => ModelSize::Base,
            12 => ModelSize::Small,
            24 => ModelSize::Medium,
            32 if self.text_layers < self.audio_layers => ModelSize::Turbo,
            32 => ModelSize::Large,
            _ => ModelSize::Other,
        }
    }
    /// The weight format: f32, f16, or a quantisation such as q5_1.
    pub fn format(&self) -> String {
        match self.ftype % 1000 {
            0 => "f32".into(),
            1 => "f16".into(),
            2 => "q4_0".into(),
            3 => "q4_1".into(),
            7 => "q8_0".into(),
            8 => "q5_0".into(),
            9 => "q5_1".into(),
            10 => "q2_k".into(),
            11 => "q3_k".into(),
            12 => "q4_k".into(),
            13 => "q5_k".into(),
            14 => "q6_k".into(),
            x => format!("type {x}"),
        }
    }
}

/// Why a file isn't a model RecorderCtrl can use.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Problem {
    TooSmall,
    TooBig,
    NotGgml,
    NotWhisper,
}

/// Checks a file before it's copied in: the ggml magic number, sane whisper hyper-parameters and a
/// plausible size ([size] < 0: unknown). whisper.cpp checks the rest when it loads the model.
pub fn check(head: &[u8], size: i64) -> Result<Header, Problem> {
    if size >= 0 && (size as u64) < MIN_BYTES {
        return Err(Problem::TooSmall);
    }
    if size > MAX_BYTES as i64 {
        return Err(Problem::TooBig);
    }
    if head.len() < HEADER_BYTES {
        return Err(if size >= 0 { Problem::NotGgml } else { Problem::TooSmall });
    }
    let i = |n: usize| i32::from_le_bytes([head[n * 4], head[n * 4 + 1], head[n * 4 + 2], head[n * 4 + 3]]);
    if i(0) as u32 != GGML_MAGIC {
        return Err(Problem::NotGgml);
    }
    let h = Header { vocab: i(1), audio_ctx: i(2), audio_state: i(3), audio_heads: i(4), audio_layers: i(5), text_ctx: i(6), text_state: i(7), text_heads: i(8), text_layers: i(9), mels: i(10), ftype: i(11) };
    let ok = (51864..=52000).contains(&h.vocab)
        && h.audio_ctx == 1500
        && h.text_ctx == 448
        && [384, 512, 768, 1024, 1280].contains(&h.audio_state)
        && h.text_state == h.audio_state
        && (1..=64).contains(&h.audio_heads)
        && (1..=64).contains(&h.text_heads)
        && (1..=64).contains(&h.audio_layers)
        && (1..=64).contains(&h.text_layers)
        && (h.mels == 80 || h.mels == 128)
        && h.ftype >= 0
        && (0..=40).contains(&(h.ftype % 1000));
    if ok { Ok(h) } else { Err(Problem::NotWhisper) }
}

/// The model in RecorderCtrl's storage.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelInfo {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub header: Header,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ImportResult {
    Ok(ModelInfo),
    Bad(Problem),
    NoSpace,
    Failed,
}

static MODEL: Mutex<Option<ModelInfo>> = Mutex::new(None);
/// 0..1 while a model is being copied in.
static IMPORTING: Mutex<Option<f32>> = Mutex::new(None);

pub fn model() -> Option<ModelInfo> {
    MODEL.lock().unwrap().clone()
}

pub fn importing() -> Option<f32> {
    *IMPORTING.lock().unwrap()
}

fn read_head(p: &Path) -> Option<Vec<u8>> {
    let mut f = std::fs::File::open(p).ok()?;
    let mut head = vec![0u8; HEADER_BYTES];
    let mut got = 0;
    while got < HEADER_BYTES {
        let n = f.read(&mut head[got..]).ok()?;
        if n == 0 {
            break;
        }
        got += n;
    }
    head.truncate(got);
    Some(head)
}

fn read(p: &Path) -> Option<ModelInfo> {
    let size = std::fs::metadata(p).ok()?.len();
    let head = read_head(p)?;
    let header = check(&head, size as i64).ok()?;
    Some(ModelInfo { path: p.to_path_buf(), name: p.file_name()?.to_string_lossy().to_string(), size, header })
}

/// Worker thread.
pub fn load() {
    let dir = paths::models_dir();
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = vec![];
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            // A copy that was cut off (the app was stopped) is useless.
            if p.extension().is_some_and(|x| x == "part") {
                let _ = std::fs::remove_file(&p);
                continue;
            }
            if p.is_file() {
                files.push((e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), p));
            }
        }
    }
    files.sort();
    *MODEL.lock().unwrap() = files.last().and_then(|(_, p)| read(p));
    events::send(Event::Model);
}

/// A plain file name: no folders, no odd characters.
pub fn safe_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let s: String = base.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
    let s = s.trim_end_matches(".part").trim_matches(|c| c == '.' || c == '_');
    let s: String = s.chars().take(80).collect();
    if s.is_empty() { "model.bin".into() } else { s }
}

fn set_importing(v: Option<f32>) {
    *IMPORTING.lock().unwrap() = v;
    events::send(Event::Model);
}

/// Checks and copies [src]; replaces the current model when it's good. Worker thread.
pub fn import(src: &Path) -> ImportResult {
    let size = std::fs::metadata(src).map(|m| m.len() as i64).unwrap_or(-1);
    let Some(head) = read_head(src) else { return ImportResult::Failed };
    if let Err(p) = check(&head, size) {
        return ImportResult::Bad(p);
    }
    let dir = paths::models_dir();
    let current = model();
    let free = paths::free_space(&dir).unwrap_or(u64::MAX).saturating_add(current.as_ref().map(|m| m.size).unwrap_or(0));
    if size > 0 && free < size as u64 + SPARE_BYTES {
        return ImportResult::NoSpace;
    }
    let name = safe_file_name(&src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
    let part = dir.join(format!("{name}.part"));
    set_importing(Some(0.0));
    let r = (|| {
        let mut input = std::fs::File::open(src).map_err(|_| ImportResult::Failed)?;
        let mut out = std::fs::File::create(&part).map_err(|_| ImportResult::Failed)?;
        let mut buf = vec![0u8; 1 << 20];
        let (mut copied, mut shown) = (0u64, 0u64);
        loop {
            let n = input.read(&mut buf).map_err(|_| ImportResult::Failed)?;
            if n == 0 {
                break;
            }
            copied += n as u64;
            if copied > MAX_BYTES {
                return Err(ImportResult::Bad(Problem::TooBig));
            }
            out.write_all(&buf[..n]).map_err(|_| if paths::free_space(&dir).unwrap_or(u64::MAX) < SPARE_BYTES { ImportResult::NoSpace } else { ImportResult::Failed })?;
            if size > 0 && copied - shown > 4 << 20 {
                shown = copied;
                set_importing(Some((copied as f32 / size as f32).clamp(0.0, 1.0)));
            }
        }
        out.sync_all().map_err(|_| ImportResult::Failed)?;
        if let Err(p) = check(&head, copied as i64) {
            return Err(ImportResult::Bad(p));
        }
        if size > 0 && copied != size as u64 {
            return Err(ImportResult::Failed);
        }
        // Only one model is kept: the new one replaces the old.
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                if e.path() != part {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        let target = dir.join(&name);
        std::fs::rename(&part, &target).map_err(|_| ImportResult::Failed)?;
        let info = read(&target).ok_or(ImportResult::Failed)?;
        *MODEL.lock().unwrap() = Some(info.clone());
        Ok(ImportResult::Ok(info))
    })();
    set_importing(None);
    match r {
        Ok(ok) => ok,
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            e
        }
    }
}

pub fn delete() {
    if let Ok(rd) = std::fs::read_dir(paths::models_dir()) {
        for e in rd.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
    *MODEL.lock().unwrap() = None;
    events::send(Event::Model);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(vals: [i32; 11]) -> Vec<u8> {
        let mut v = GGML_MAGIC.to_le_bytes().to_vec();
        for x in vals {
            v.extend(x.to_le_bytes());
        }
        v
    }

    #[test]
    fn base_model() {
        let h = check(&head([51865, 1500, 512, 8, 6, 448, 512, 8, 6, 80, 1]), 147_951_465).unwrap();
        assert_eq!(h.size(), ModelSize::Base);
        assert!(h.multilingual());
        assert_eq!(h.format(), "f16");
    }

    #[test]
    fn turbo_and_english() {
        let h = check(&head([51866, 1500, 1280, 20, 32, 448, 1280, 20, 4, 128, 1009]), 600_000_000).unwrap();
        assert_eq!(h.size(), ModelSize::Turbo);
        assert_eq!(h.format(), "q5_1");
        let en = check(&head([51864, 1500, 384, 6, 4, 448, 384, 6, 4, 80, 1]), 77_000_000).unwrap();
        assert!(!en.multilingual());
    }

    #[test]
    fn problems() {
        assert_eq!(check(&head([51865, 1500, 512, 8, 6, 448, 512, 8, 6, 80, 1]), 1000), Err(Problem::TooSmall));
        assert_eq!(check(b"GGUF0000000000000000000000000000000000000000000000", 100_000_000), Err(Problem::NotGgml));
        assert_eq!(check(&head([32000, 4096, 512, 8, 6, 448, 512, 8, 6, 80, 1]), 100_000_000), Err(Problem::NotWhisper));
        assert_eq!(check(&head([51865, 1500, 512, 8, 6, 448, 512, 8, 6, 80, 1]), 8 << 30), Err(Problem::TooBig));
    }

    #[test]
    fn names() {
        assert_eq!(safe_file_name("/x/ggml-base (1).bin"), "ggml-base__1_.bin");
        assert_eq!(safe_file_name(""), "model.bin");
    }
}

#[cfg(test)]
mod import_tests {
    use super::*;

    #[test]
    fn import_replaces_and_checks() {
        let dir = std::env::temp_dir().join(format!("rc-models-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        unsafe { std::env::set_var("RECORDERCTRL_DATA", dir.join("data")) };
        let mut head = GGML_MAGIC.to_le_bytes().to_vec();
        for x in [51865, 1500, 512, 8, 6, 448, 512, 8, 6, 80, 1] {
            head.extend((x as i32).to_le_bytes());
        }
        let src = dir.join("ggml base.bin");
        std::fs::write(&src, &head).unwrap();
        std::fs::OpenOptions::new().write(true).open(&src).unwrap().set_len(25 << 20).unwrap();
        let r = import(&src);
        assert!(matches!(&r, ImportResult::Ok(m) if m.name == "ggml_base.bin" && m.size == 25 << 20), "{r:?}");
        load();
        assert_eq!(model().unwrap().header.size(), ModelSize::Base);
        let bad = dir.join("x.gguf");
        std::fs::write(&bad, b"GGUF").unwrap();
        std::fs::OpenOptions::new().write(true).open(&bad).unwrap().set_len(25 << 20).unwrap();
        assert_eq!(import(&bad), ImportResult::Bad(Problem::NotGgml));
        assert!(model().is_some());
        delete();
        assert!(model().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

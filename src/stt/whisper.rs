// SPDX-License-Identifier: GPL-3.0-only
//! whisper.cpp, built into RecorderCtrl (WhisperLib.kt): one loaded model at a time, on the
//! phone's processor only. It reads nothing but the model file and the samples it's given.

#[cfg(whisper)]
mod ffi {
    use std::os::raw::{c_char, c_int, c_void};
    unsafe extern "C" {
        pub fn rcw_open(path: *const c_char) -> *mut c_void;
        pub fn rcw_close(h: *mut c_void);
        pub fn rcw_cancel(h: *mut c_void);
        pub fn rcw_progress(h: *mut c_void) -> c_int;
        pub fn rcw_is_multilingual(h: *mut c_void) -> c_int;
        pub fn rcw_run(h: *mut c_void, samples: *const f32, n: c_int, language: *const c_char, threads: c_int) -> c_int;
        pub fn rcw_segment_count(h: *mut c_void) -> c_int;
        pub fn rcw_segment_t0(h: *mut c_void, i: c_int) -> i64;
        pub fn rcw_segment_t1(h: *mut c_void, i: c_int) -> i64;
        pub fn rcw_segment_text(h: *mut c_void, i: c_int) -> *const c_char;
        pub fn rcw_detected_language(h: *mut c_void) -> *const c_char;
        pub fn rcw_lang_max_id() -> c_int;
        pub fn rcw_lang_str(i: c_int) -> *const c_char;
    }
}

/// The library is built for ARMv8.2-A with half-precision maths and dot product. Older
/// processors would crash on those instructions, so they're checked first (every core).
pub fn supported() -> bool {
    static S: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *S.get_or_init(|| {
        if !cfg!(whisper) {
            return false;
        }
        let Ok(info) = std::fs::read_to_string("/proc/cpuinfo") else { return false };
        let feats: Vec<Vec<&str>> = info.lines().filter(|l| l.starts_with("Features")).map(|l| l.split_once(':').map(|x| x.1).unwrap_or("").split_whitespace().collect()).collect();
        !feats.is_empty() && feats.iter().all(|f| f.contains(&"asimddp") && (f.contains(&"asimdhp") || f.contains(&"fphp")))
    })
}

/// Whisper's language codes ("en", "de", …), in its own order; empty when it can't run here.
pub fn languages() -> Vec<String> {
    #[cfg(whisper)]
    {
        if !supported() {
            return vec![];
        }
        let n = unsafe { ffi::rcw_lang_max_id() };
        (0..=n).map(|i| unsafe { std::ffi::CStr::from_ptr(ffi::rcw_lang_str(i)) }.to_string_lossy().to_string()).filter(|s| !s.is_empty()).collect()
    }
    #[cfg(not(whisper))]
    {
        vec![]
    }
}

/// One line: what was said between `start_ms` and `end_ms`.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

/// One loaded model. One transcription at a time; [Session::canceller] may be used from any thread.
pub struct Session {
    #[allow(dead_code)]
    h: usize,
}

/// Cancels a running [Session::run] from another thread.
#[derive(Clone, Copy)]
pub struct Canceller(#[allow(dead_code)] usize);

impl Canceller {
    pub fn cancel(&self) {
        #[cfg(whisper)]
        unsafe {
            ffi::rcw_cancel(self.0 as *mut _)
        }
    }
    /// 0..100 for the current run.
    pub fn progress(&self) -> i32 {
        #[cfg(whisper)]
        unsafe {
            ffi::rcw_progress(self.0 as *mut _)
        }
        #[cfg(not(whisper))]
        0
    }
}

impl Session {
    pub fn open(model: &std::path::Path) -> Option<Session> {
        #[cfg(whisper)]
        {
            if !supported() {
                return None;
            }
            let p = std::ffi::CString::new(model.as_os_str().as_encoded_bytes()).ok()?;
            let h = unsafe { ffi::rcw_open(p.as_ptr()) };
            if h.is_null() { None } else { Some(Session { h: h as usize }) }
        }
        #[cfg(not(whisper))]
        {
            let _ = model;
            None
        }
    }

    pub fn canceller(&self) -> Canceller {
        Canceller(self.h)
    }

    pub fn multilingual(&self) -> bool {
        #[cfg(whisper)]
        unsafe {
            ffi::rcw_is_multilingual(self.h as *mut _) != 0
        }
        #[cfg(not(whisper))]
        false
    }

    /// Transcribes 16 kHz mono samples: the lines (times relative to the samples) and the
    /// language used, or None when it failed or was cancelled.
    pub fn run(&mut self, samples: &[f32], language: &str, threads: i32) -> Option<(Vec<Segment>, String)> {
        #[cfg(whisper)]
        unsafe {
            let h = self.h as *mut std::os::raw::c_void;
            let lang = std::ffi::CString::new(language).ok()?;
            if ffi::rcw_run(h, samples.as_ptr(), samples.len() as i32, lang.as_ptr(), threads) != 0 {
                return None;
            }
            let n = ffi::rcw_segment_count(h);
            let mut out = vec![];
            for i in 0..n {
                let t = ffi::rcw_segment_text(h, i);
                let text = if t.is_null() { String::new() } else { String::from_utf8_lossy(std::ffi::CStr::from_ptr(t).to_bytes()).trim().to_string() };
                if text.is_empty() {
                    continue;
                }
                // whisper's times are in centiseconds.
                out.push(Segment { start_ms: ffi::rcw_segment_t0(h, i) * 10, end_ms: ffi::rcw_segment_t1(h, i) * 10, text });
            }
            let det = std::ffi::CStr::from_ptr(ffi::rcw_detected_language(h)).to_string_lossy().to_string();
            Some((out, if det.is_empty() { language.to_string() } else { det }))
        }
        #[cfg(not(whisper))]
        {
            let _ = (samples, language, threads);
            None
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        #[cfg(whisper)]
        unsafe {
            ffi::rcw_close(self.h as *mut _)
        }
    }
}

unsafe impl Send for Session {}

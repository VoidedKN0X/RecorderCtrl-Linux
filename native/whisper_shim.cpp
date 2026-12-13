// SPDX-License-Identifier: GPL-3.0-only
// The bridge between RecorderCtrl (src/stt/whisper.rs) and whisper.cpp, like the Android app's
// whisper_jni.cpp. One session = one loaded model. Cancel and progress are plain atomics, so
// whisper's callbacks (which may run on ggml worker threads) never call back into Rust.
#include <atomic>
#include <cstring>
#include <string>

#include "whisper.h"

namespace {

struct Session {
    whisper_context * ctx = nullptr;
    std::atomic<bool> cancel{false};
    std::atomic<int> progress{0};
};

// Nothing from whisper or ggml goes to the terminal or the journal.
void quiet_log(enum ggml_log_level, const char *, void *) {}

bool abort_cb(void * user) { return static_cast<Session *>(user)->cancel.load(); }

bool encoder_begin_cb(whisper_context *, whisper_state *, void * user) {
    return !static_cast<Session *>(user)->cancel.load();
}

void progress_cb(whisper_context *, whisper_state *, int progress, void * user) {
    static_cast<Session *>(user)->progress.store(progress);
}

}  // namespace

extern "C" {

void * rcw_open(const char * path) {
    whisper_log_set(quiet_log, nullptr);
    if (path == nullptr) return nullptr;
    whisper_context_params cparams = whisper_context_default_params();
    cparams.use_gpu = false;
    whisper_context * ctx = whisper_init_from_file_with_params(path, cparams);
    if (ctx == nullptr) return nullptr;
    auto * s = new Session();
    s->ctx = ctx;
    return s;
}

void rcw_close(void * handle) {
    auto * s = static_cast<Session *>(handle);
    if (s == nullptr) return;
    if (s->ctx != nullptr) whisper_free(s->ctx);
    delete s;
}

void rcw_cancel(void * handle) {
    auto * s = static_cast<Session *>(handle);
    if (s != nullptr) s->cancel.store(true);
}

int rcw_progress(void * handle) {
    auto * s = static_cast<Session *>(handle);
    return s == nullptr ? 0 : s->progress.load();
}

int rcw_is_multilingual(void * handle) {
    auto * s = static_cast<Session *>(handle);
    return (s != nullptr && whisper_is_multilingual(s->ctx)) ? 1 : 0;
}

// Transcribes 16 kHz mono float samples. language: a whisper code ("en", "de", ...) or "auto".
// Returns 0 when done, anything else on failure or cancel.
int rcw_run(void * handle, const float * samples, int n, const char * language, int threads) {
    auto * s = static_cast<Session *>(handle);
    if (s == nullptr || samples == nullptr) return -1;
    if (s->cancel.load()) return -2;
    s->progress.store(0);
    std::string lang = language == nullptr ? "auto" : language;

    whisper_full_params params = whisper_full_default_params(WHISPER_SAMPLING_GREEDY);
    params.n_threads = threads > 0 ? threads : 1;
    params.translate = false;
    params.no_context = true;
    params.print_special = false;
    params.print_progress = false;
    params.print_realtime = false;
    params.print_timestamps = false;
    params.language = lang.c_str();
    params.detect_language = false;
    params.progress_callback = progress_cb;
    params.progress_callback_user_data = s;
    params.encoder_begin_callback = encoder_begin_cb;
    params.encoder_begin_callback_user_data = s;
    params.abort_callback = abort_cb;
    params.abort_callback_user_data = s;

    const int rc = whisper_full(s->ctx, params, samples, n);
    if (s->cancel.load()) return -2;
    return rc;
}

int rcw_segment_count(void * handle) {
    auto * s = static_cast<Session *>(handle);
    return s == nullptr ? 0 : whisper_full_n_segments(s->ctx);
}

// Start and end of a segment, in centiseconds from the start of the samples given to rcw_run.
long long rcw_segment_t0(void * handle, int i) { return whisper_full_get_segment_t0(static_cast<Session *>(handle)->ctx, i); }
long long rcw_segment_t1(void * handle, int i) { return whisper_full_get_segment_t1(static_cast<Session *>(handle)->ctx, i); }

// The text as raw UTF-8 (a segment can end in the middle of a character).
const char * rcw_segment_text(void * handle, int i) {
    return whisper_full_get_segment_text(static_cast<Session *>(handle)->ctx, i);
}

const char * rcw_detected_language(void * handle) {
    const int id = whisper_full_lang_id(static_cast<Session *>(handle)->ctx);
    const char * code = id >= 0 ? whisper_lang_str(id) : nullptr;
    return code == nullptr ? "" : code;
}

int rcw_lang_max_id() { return whisper_lang_max_id(); }
const char * rcw_lang_str(int i) { const char * c = whisper_lang_str(i); return c == nullptr ? "" : c; }

}  // extern "C"

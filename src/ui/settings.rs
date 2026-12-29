// SPDX-License-Identifier: GPL-3.0-only
//! Settings (SettingsScreen.kt, BackupGroup.kt, Transcription.kt): recording, speech to text,
//! export and import, appearance, and privacy and security with the app lock.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::data::backup::{self, BackupError};
use crate::data::settings::{self, Mic, Quality, Source, LOCK_TIMEOUTS};
use crate::data::{fprint, lock};
use crate::events::{self, Event};
use crate::i18n::{f, t};
use crate::rt;
use crate::stt::{models, transcribe, whisper};
use crate::ui::record::{mic_detail, mic_label, quality_detail, quality_label, source_detail, source_label};
use crate::ui::widgets::*;
use crate::ui::window::Window;
use crate::util::{language_name, language_options, size_text};

pub fn sub_page(title: &str, tag: &str, child: &impl IsA<gtk::Widget>) -> adw::NavigationPage {
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&BackBar::new(title, None).hb);
    tv.set_content(Some(child));
    adw::NavigationPage::builder().title(title).name(tag).child(&tv).build()
}

pub fn page(win: &Window) -> adw::NavigationPage {
    let col = column();
    build(win, &col);
    let page = sub_page(t("Settings"), "settings", &scrolled(&col));
    // Rebuilt when coming back from a PIN screen, and when the model or settings change.
    let (w, c) = (win.clone(), col.clone());
    page.connect_showing(move |_| {
        clear(&c);
        build(&w, &c);
    });
    let (w, c) = (win.clone(), col.clone());
    let again = crate::ui::widgets::gently(Rc::new(move || {
        let sc = || c.ancestor(gtk::ScrolledWindow::static_type()).and_downcast::<gtk::ScrolledWindow>();
        let scroll = sc().map(|s| s.vadjustment().value());
        clear(&c);
        build(&w, &c);
        if let (Some(s), Some(v)) = (sc(), scroll) {
            glib::idle_add_local_once(move || s.vadjustment().set_value(v));
        }
    }));
    let last = Rc::new(std::cell::Cell::new((models::importing().is_some(), transcribe::job().is_some())));
    for e in [Event::Model, Event::Settings, Event::Transcribe] {
        let (again, last) = (again.clone(), last.clone());
        events::on(e, &col, move || {
            // A transcription's progress doesn't change anything here; its start and end do.
            let now = (models::importing().is_some(), transcribe::job().is_some());
            if last.replace(now) != now || e != Event::Transcribe {
                again();
            }
        });
    }
    page
}

/// A widget as a row of a group's list (so it stays above the group's footer).
fn in_row(w: &impl IsA<gtk::Widget>) -> adw::PreferencesRow {
    
    adw::PreferencesRow::builder().activatable(false).focusable(false).child(w).build()
}

/// A row that shows its current choice and picks another in a bottom sheet (GroupChoice).
fn choice<T: Clone + PartialEq + 'static>(win: &Window, title: &str, icon_name: &str, options: Vec<(T, String)>, selected: T, on: impl Fn(T) + 'static) -> adw::ActionRow {
    let current = options.iter().find(|(v, _)| *v == selected).map(|(_, n)| n.clone()).unwrap_or_default();
    let (w, title2) = (win.clone(), title.to_string());
    let on = Rc::new(on);
    nav_row(title, Some(&current), Some(icon_name), move || {
        let on = on.clone();
        choice_sheet(w.widget(), &title2, options.clone(), Some(selected.clone()), move |v| on(v));
    })
}

fn set(f: impl FnOnce(&mut settings::Settings)) {
    settings::update(f);
    events::emit(Event::Settings);
}

pub fn theme_name(k: &str) -> &'static str {
    match k {
        "light" => t("Light"),
        "dark" => t("Dark"),
        "black" => t("Pure black"),
        _ => t("Follow system"),
    }
}

pub fn lock_timeout_label(s: i64) -> &'static str {
    match s {
        0 => t("As soon as you leave the app"),
        60 => t("After 1 minute away"),
        300 => t("After 5 minutes away"),
        900 => t("After 15 minutes away"),
        3600 => t("After 1 hour away"),
        _ => t("Only when the app restarts"),
    }
}

fn build(win: &Window, col: &gtk::Box) {
    let s = settings::load();

    let g = group(Some(t("Recording")), Some(t("Changes apply to the next recording. Recordings are kept in RecorderCtrl's private storage; Share or Save a copy hands one to other apps.")));
    g.add(&choice(win, t("Quality"), "recorderctrl-graphic-eq-symbolic", Quality::ALL.iter().map(|q| (*q, format!("{} · {}", quality_label(*q), quality_detail(*q)))).collect(), s.quality, |q| set(|s| s.quality = q)));
    g.add(&switch_row(t("Stereo"), Some(t("Uses two microphones where the phone has them; files are about twice as big")), Some("audio-headphones-symbolic"), s.stereo, |on| set(|s| s.stereo = on)));
    g.add(&choice(win, t("Microphone mode"), "audio-input-microphone-symbolic", Source::ALL.iter().map(|x| (*x, format!("{} · {}", source_label(*x), source_detail(*x)))).collect(), s.source, |x| set(|s| s.source = x)));
    g.add(&choice(win, t("Microphone"), "audio-headset-symbolic", Mic::ALL.iter().map(|x| (*x, format!("{} · {}", mic_label(*x), mic_detail(*x)))).collect(), s.mic, |x| set(|s| s.mic = x)));
    g.add(&switch_row(t("Pause during calls"), Some(t("While the phone rings or a phone or internet call is going on, the recording pauses, and carries on after it")), Some("call-start-symbolic"), s.pause_on_call, |on| set(|s| s.pause_on_call = on)));
    g.add(&switch_row(t("Keep screen on"), Some(t("While recording on the Record screen")), Some("display-brightness-symbolic"), s.keep_screen_on, |on| set(|s| s.keep_screen_on = on)));
    col.append(&g);

    transcription_group(win, col, &s);
    backup_group(win, col);

    let g = group(Some(t("Appearance")), None);
    g.add(&choice(win, t("Theme"), "weather-clear-night-symbolic", crate::theme::CHOICES.iter().map(|(k, _)| (k.to_string(), theme_name(k).to_string())).collect(), s.theme.clone(), |c| {
        set(|s| s.theme = c.clone());
        crate::theme::apply(&c);
    }));
    g.add(&switch_row(t("Colour from wallpaper"), Some(t("Use your wallpaper's colour as the accent instead of this app's own")), Some("preferences-color-symbolic"), s.wallpaper_colour, |on| {
        let s = settings::update(|s| s.wallpaper_colour = on);
        crate::theme::set_options(s.wallpaper_colour, s.reduce_transparency);
    }));
    g.add(&switch_row(t("Reduce transparency"), Some(t("Solid panels instead of glass, nothing blurred")), Some("view-restore-symbolic"), s.reduce_transparency, |on| {
        let s = settings::update(|s| s.reduce_transparency = on);
        crate::theme::set_options(s.wallpaper_colour, s.reduce_transparency);
    }));
    col.append(&g);

    privacy_group(win, col, &s);
}

fn import_error(r: &models::ImportResult) -> Option<&'static str> {
    match r {
        models::ImportResult::Ok(_) => None,
        models::ImportResult::NoSpace => Some(t("Not enough free storage to copy the model.")),
        models::ImportResult::Failed => Some(t("Couldn't copy the model.")),
        models::ImportResult::Bad(p) => Some(match p {
            models::Problem::TooSmall => t("That file is too small to be a whisper model."),
            models::Problem::TooBig => t("That file is too big for a whisper model."),
            models::Problem::NotGgml => t("That isn't a whisper.cpp model. Pick a ggml .bin file; GGUF, ONNX and other formats don't work."),
            models::Problem::NotWhisper => t("That's a ggml file, but not a whisper speech model."),
        }),
    }
}

thread_local! {
    static CHECKING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn import_model(win: &Window, path: std::path::PathBuf) {
    CHECKING.with(|c| c.set(true));
    events::emit(Event::Model);
    let w = win.clone();
    rt::spawn(move || models::import(&path), move |r| {
        CHECKING.with(|c| c.set(false));
        events::emit(Event::Model);
        let msg = match import_error(&r) {
            Some(e) => e.to_string(),
            None => match &r {
                models::ImportResult::Ok(m) => f("Model ready: {name}", &[("name", &m.name)]),
                _ => String::new(),
            },
        };
        w.toast(&msg);
        crate::stt::auto::kick();
    });
}

fn transcription_group(win: &Window, col: &gtk::Box, s: &settings::Settings) {
    let supported = whisper::supported();
    let g = group(Some(t("Speech to text")), Some(if supported { t("Transcripts are made on this phone with whisper.cpp and a model file you import. Nothing is uploaded: RecorderCtrl has no internet access. Bigger models are more accurate, but slower and need more memory.") } else { t("This phone's processor is too old for speech to text on the phone: it needs ARMv8.2 with dot product (most phones from 2018 on).") }));
    let m = models::model();
    let importing = models::importing();
    let checking = CHECKING.with(|c| c.get());
    let job = transcribe::job();
    let status = if let Some(p) = importing {
        f("Copying the model… {percent}%", &[("percent", &((p * 100.0) as i32))])
    } else if checking {
        t("Checking the file…").to_string()
    } else if let Some(m) = &m {
        let mut l = crate::ui::transcript::model_label(m);
        if matches!(m.header.size(), models::ModelSize::Large | models::ModelSize::Medium) {
            l.push('\n');
            l.push_str(t("Large models need several GB of memory and can be very slow on a phone."));
        }
        l
    } else {
        t("No model yet").to_string()
    };
    let status = match &m {
        Some(m) if importing.is_none() && !checking => format!("{status}\n{}", m.name),
        _ => status,
    };
    let mr = row(t("Model"), Some(&status), Some("recorderctrl-memory-symbolic"));
    if let Some(m) = &m {
        mr.add_suffix(&gtk::Label::builder().label(size_text(m.size as i64)).css_classes(["mono", "dim-label"]).build());
    }
    g.add(&mr);
    if let Some(p) = importing {
        let pb = progress_bar(p as f64);
        pb.set_margin_top(12);
        pb.set_margin_bottom(12);
        pb.set_margin_start(52);
        pb.set_margin_end(16);
        g.add(&in_row(&pb));
    }
    {
        let w = win.clone();
        let busy = importing.is_some() || checking || job.is_some();
        g.add(&nav_row(if m.is_none() { t("Import a model") } else { t("Replace the model") }, Some(if m.is_none() { t("Pick a whisper.cpp model file (ggml-….bin) you downloaded") } else { t("Pick another whisper.cpp model file; it replaces this one") }), Some("document-open-symbolic"), move || {
            if busy {
                return;
            }
            lock::expect_return();
            let d = gtk::FileDialog::builder().title(t("Import a model")).modal(true).build();
            let w2 = w.clone();
            d.open(Some(w.widget()), gio::Cancellable::NONE, move |res| {
                if let Ok(file) = res
                    && let Some(p) = file.path() {
                        import_model(&w2, p);
                    }
            });
        }));
    }
    {
        let w = win.clone();
        g.add(&nav_row(t("Where do I get a model?"), Some(t("Opens the whisper.cpp models page in your browser. ggml-base.bin is a good start; ggml-small.bin is more accurate.")), Some("help-about-symbolic"), move || open_uri(w.widget(), models::MODELS_PAGE)));
    }
    if supported {
        let w = win.clone();
        let cur = s.transcribe_language.clone();
        g.add(&nav_row(t("Language"), Some(&language_name(&cur)), Some("preferences-desktop-locale-symbolic"), move || {
            choice_sheet(w.widget(), t("Language"), language_options(), Some(cur.clone()), |code: String| set(|s| s.transcribe_language = code));
        }));
        g.add(&switch_row(t("Transcribe while charging"), Some(t("Recordings without a transcript are transcribed by themselves, one at a time, while the phone charges. Unplugging stops it; it carries on next time.")), Some("battery-full-charging-symbolic"), s.auto_transcribe, |on| {
            set(|s| s.auto_transcribe = on);
            crate::stt::auto::apply();
        }));
        g.add(&switch_row(t("Run in the background"), Some(t("For Transcribe while charging: RecorderCtrl keeps running after you close it and starts when you log in. When off, it only transcribes while RecorderCtrl is open.")), Some("system-run-symbolic"), s.run_in_background, |on| {
            set(|s| s.run_in_background = on);
            crate::stt::auto::apply();
        }));
        if s.auto_transcribe && m.is_none() {
            let l = label(t("Import a model above first; until then nothing is transcribed."), &["dim-label", "caption"]);
            l.set_margin_start(52);
            l.set_margin_end(16);
            l.set_margin_top(8);
            l.set_margin_bottom(10);
            g.add(&in_row(&l));
        }
    }
    if let Some(m) = m {
        let w = win.clone();
        g.add(&danger_row(t("Delete the model"), None, "user-trash-symbolic", move || {
            if transcribe::job().is_some() {
                w.toast(t("Another recording is being transcribed. Wait for it to finish or cancel it."));
                return;
            }
            confirm(w.widget(), t("Delete the model?"), &f("{name} ({size}) is removed from RecorderCtrl. Transcripts you made are kept. Import a model again to transcribe.", &[("name", &m.name), ("size", &size_text(m.size as i64))]), t("Delete"), true, || {
                std::thread::spawn(models::delete);
            });
        }));
    }
    col.append(&g);
}

fn backup_group(win: &Window, col: &gtk::Box) {
    let g = group(Some(t("Export and import")), Some(t("A file with your recording and speech-to-text settings, to move them to another phone or keep a copy. Recordings, transcripts, the speech model, the app lock and the privacy settings aren't in it, and an import never changes them.")));
    {
        let w = win.clone();
        g.add(&action_row(t("Export settings"), Some(t("Save them to a file you choose")), Some("document-save-symbolic"), move || {
            lock::expect_return();
            let today = glib::DateTime::now_local().map(|d| d.format("%Y-%m-%d").map(|s| s.to_string()).unwrap_or_default()).unwrap_or_default();
            let d = gtk::FileDialog::builder().initial_name(format!("recorderctrl-settings-{today}.json")).modal(true).build();
            let w2 = w.clone();
            d.save(Some(w.widget()), gio::Cancellable::NONE, move |res| {
                let Ok(file) = res else { return };
                let now = glib::DateTime::now_local().ok().and_then(|d| d.format_iso8601().ok()).map(|s| s.to_string()).unwrap_or_default();
                let text = backup::export(&settings::load(), &now);
                let ok = file.path().is_some_and(|p| crate::data::save_as::write(&p, text.as_bytes()).is_ok());
                w2.toast(if ok { t("Settings exported") } else { t("Couldn't write the file. Nothing was exported.") });
            });
        }));
    }
    {
        let w = win.clone();
        g.add(&action_row(t("Import settings"), Some(t("Replace them with the ones in a RecorderCtrl settings file")), Some("document-open-symbolic"), move || {
            lock::expect_return();
            let d = gtk::FileDialog::builder().modal(true).build();
            let w2 = w.clone();
            d.open(Some(w.widget()), gio::Cancellable::NONE, move |res| {
                let Ok(file) = res else { return };
                let Some(p) = file.path() else { return };
                let bytes = match std::fs::metadata(&p) {
                    Ok(m) if m.len() as usize > backup::MAX_BYTES => {
                        w2.toast(t("That isn't a RecorderCtrl settings file. Nothing was changed."));
                        return;
                    }
                    Ok(_) => std::fs::read(&p).ok(),
                    Err(_) => None,
                };
                let Some(bytes) = bytes else {
                    w2.toast(t("Couldn't read the file. Nothing was changed."));
                    return;
                };
                match backup::parse(&String::from_utf8_lossy(&bytes)) {
                    Err(BackupError::TooNew) => w2.toast(t("That file comes from a newer RecorderCtrl. Update RecorderCtrl first. Nothing was changed.")),
                    Err(BackupError::NotValid) => w2.toast(t("That isn't a RecorderCtrl settings file. Nothing was changed.")),
                    Ok(b) => import_question(&w2, b),
                }
            });
        }));
    }
    col.append(&g);
}

fn import_question(win: &Window, b: backup::Backup) {
    let r = backup::apply(&b, &settings::load());
    let summary = [
        format!("{}: {}{}", t("Quality"), quality_label(r.quality), if r.stereo { format!(" · {}", t("Stereo")) } else { String::new() }),
        format!("{}: {}", t("Microphone mode"), source_label(r.source)),
        format!("{}: {}", t("Microphone"), mic_label(r.mic)),
    ]
    .join("\n");
    let when: String = b.created_at.clone().unwrap_or_else(|| "?".into()).chars().take(10).collect();
    let w = win.clone();
    confirm(win.widget(), t("Replace your settings?"), &f("Your recording and speech-to-text settings will be replaced by the ones in this file (exported {date}). After the import:\n\n{summary}\n\nThe app lock and the privacy settings stay as they are.", &[("date", &when), ("summary", &summary)]), t("Replace"), false, move || {
        // Applied to the settings as they are now, so a change made meanwhile isn't lost.
        settings::update(|s| *s = backup::apply(&b, s));
        events::emit(Event::Settings);
        crate::stt::auto::apply();
        w.toast(t("Settings imported"));
    });
}

fn privacy_group(win: &Window, col: &gtk::Box, s: &settings::Settings) {
    let g = group(Some(t("Privacy and security")), Some(t("RecorderCtrl works fully offline: it never connects to the internet, and has no analytics or tracking. Recordings stay in its private storage until you share them or save a copy.")));
    let w = win.clone();
    g.add(&switch_row(t("App lock"), Some(t("Ask for an app PIN (and optionally your fingerprint) when opening RecorderCtrl. A recording that's running keeps going.")), Some("system-lock-screen-symbolic"), lock::enabled(), move |on| {
        if on {
            crate::ui::lock::enable(&w);
        } else {
            crate::ui::lock::disable(&w);
        }
    }));
    // Not offered while the app lock is on: the media controls show on the phone's lock screen.
    if !lock::enabled() {
        g.add(&switch_row(t("Name in the media controls"), Some(t("Show the recording's name in the phone's media controls instead of \"Playing a recording\". They also show on the lock screen.")), Some("audio-x-generic-symbolic"), s.name_in_controls, |on| {
            set(|s| s.name_in_controls = on);
            crate::rec::player::refresh_controls();
        }));
    }
    if lock::enabled() {
        let w = win.clone();
        g.add(&nav_row(t("Change app PIN"), Some(&f("At least {n} digits, separate from your phone's PIN", &[("n", &lock::PIN_MIN)])), Some("dialog-password-symbolic"), move || crate::ui::lock::change(&w)));
        let fp_on = lock::fingerprint_enabled();
        let fp = switch_row(t("Unlock with fingerprint"), Some(t("Only strong biometrics such as your fingerprint, checked by the phone's secure hardware. The PIN is still needed after a restart and every 72 hours.")), Some("auth-fingerprint-symbolic"), fp_on, {
            let w = win.clone();
            move |on| {
                if !on {
                    rt::spawn_local(async { rt::run(lock::disable_fingerprint()).await });
                    return;
                }
                // (Left without the PIN: this page is built again, with the row off.)
                let w2 = w.clone();
                crate::ui::lock::before_fingerprint(&w, Rc::new(move |at| {
                    if lock::locks() != at {
                        return;
                    }
                    // Confirm your fingerprint once before it can unlock.
                    let w = w2.clone();
                    w.toast(t("Touch the fingerprint sensor"));
                    rt::spawn_local(async move {
                        let front = w.widget().clone();
                        let stays = crate::ui::lock::page_stays(&w);
                        let matched = fprint::ask(None, || lock::locks() == at && front.is_active() && stays()).await == fprint::Answer::Match;
                        let fingers = if matched { fprint::fingers().await } else { None };
                        let ok = lock::locks() == at && rt::run(lock::enable_fingerprint(fingers)).await;
                        if lock::locks() != at {
                            return;
                        }
                        if !ok {
                            w.toast(t("Couldn't set up fingerprint unlock"));
                        }
                        if let Some(p) = w.nav().visible_page() { p.emit_by_name::<()>("showing", &[]) }
                    });
                }));
            }
        });
        if !fp_on {
            let fp2 = fp.clone();
            fp.set_sensitive(false);
            rt::spawn_local(async move {
                let have = fprint::available().await;
                fp2.set_sensitive(have);
                if !have {
                    fp2.set_subtitle(t("Set up a fingerprint on this phone first"));
                }
            });
        }
        g.add(&fp);
        g.add(&choice(win, t("Lock again"), "alarm-symbolic", LOCK_TIMEOUTS.iter().map(|s| (*s, lock_timeout_label(*s).to_string())).collect(), s.lock_timeout, |v| set(|s| s.lock_timeout = v)));
    }
    col.append(&g);
}

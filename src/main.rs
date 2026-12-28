// SPDX-License-Identifier: GPL-3.0-only
//! RecorderCtrl for Linux phones: a private, offline voice recorder with speech to text on the
//! phone, on GTK4/libadwaita and GStreamer. It never goes online.

/// A test or debug hook from the environment (`RECORDERCTRL_TAB`, …): only in builds with the
/// `testhooks` feature (and unit tests); release builds don't read (or contain) them.
#[macro_export]
macro_rules! hook {
    ($name:literal) => {{
        #[cfg(any(test, feature = "testhooks"))]
        let v = std::env::var($name);
        #[cfg(not(any(test, feature = "testhooks")))]
        let v: Result<String, std::env::VarError> = Err(std::env::VarError::NotPresent);
        v
    }};
}

mod app;
mod data;
mod events;
mod haptic;
mod i18n;
// (Shared: each app uses the part it needs.)
#[allow(dead_code)]
mod intact;
mod rec;
mod rt;
mod stt;
mod theme;
mod ui;
mod util;

use adw::prelude::*;
use gtk::{gio, glib};

pub const APP_ID: &str = "com.vknxworks.RecorderCtrl";

/// RECORDERCTRL_TEST=1: a separate instance for checks on a device, with its own application id,
/// keyring item and media player name, so it never talks to a running RecorderCtrl or its data.
pub fn test_mode() -> bool {
    if !cfg!(any(test, feature = "testhooks")) {
        return false;
    }
    crate::hook!("RECORDERCTRL_TEST").as_deref() == Ok("1")
}

pub fn app_id() -> &'static str {
    if test_mode() { "com.vknxworks.RecorderCtrl.Test" } else { APP_ID }
}


/// This program's path for desktop entries (autostart, "Open with"): the installed
/// ~/.local/bin/recorderctrl when it is there, otherwise the running file, never with the " (deleted)"
/// that /proc/self/exe shows while an update replaces it.
pub fn exe_path() -> String {
    let installed = gtk::glib::home_dir().join(".local/bin/recorderctrl");
    let cur = std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let cur = cur.strip_suffix(" (deleted)").unwrap_or(&cur).to_string();
    if installed.is_file() && (cur.is_empty() || !std::path::Path::new(&cur).is_file() || cur.ends_with("/.local/bin/recorderctrl")) {
        return installed.to_string_lossy().to_string();
    }
    if cur.is_empty() { "recorderctrl".to_string() } else { cur }
}

fn main() -> glib::ExitCode {
    // The main thread owns the main context from here on: a thread that is ready before run() starts would take it otherwise, and the app
    // wouldn't open.
    let context = gtk::glib::MainContext::default();
    let _main = context.acquire();
    data::guard::harden_process();
    let _ = rt::rt();
    // How the lock's file is, before anything is written.
    data::lock::init();
    // "Forgot PIN?" that was cut off is finished before anything shows.
    if data::reset::pending() {
        rt::rt().block_on(data::reset::run());
    }
    // The app lock's state in the keyring and in the app's files are brought in line, off the start
    // path (it asks the keyring). A lock that was taken off by deleting a file comes back on.
    std::thread::spawn(|| {
        let turned_on = data::lock::reconcile();
        gtk::glib::MainContext::default().invoke(move || ui::lock::settled(turned_on));
    });
    let _ = gst::init();
    gio::resources_register_include!("recorderctrl.gresource").expect("bundled resources");
    let app = adw::Application::builder().application_id(app_id()).flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE).build();
    app.connect_startup(|app| {
        // The phone locks its screen or goes to sleep: RecorderCtrl locks with it.
        data::guard::on_screen_lock(|| {
            if data::lock::enabled() {
                match ui::window::Window::current() {
                    Some(w) => w.show_lock(),
                    None => data::lock::lock(),
                }
            }
        });
        app::set(app);
        #[cfg(feature = "testhooks")]
        ui::soak::font("RECORDERCTRL_TEST_FONT");
        events::init();
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::IconTheme::for_display(&display).add_resource_path("/com/vknxworks/RecorderCtrl/icons");
        }
        let s = data::settings::load();
        theme::init("/com/vknxworks/RecorderCtrl", &s.theme, s.wallpaper_colour, s.reduce_transparency);
        install_actions(app);
        data::paths::clean_share_dir();
        // The recordings, transcripts and model are read on a worker thread.
        std::thread::spawn(|| {
            stt::models::load();
            data::recordings::load(None);
            data::transcripts::load();
            events::send(events::Event::Recordings);
        });
        events::always(events::Event::Recordings, stt::auto::kick);
        events::always(events::Event::Recordings, || {
            if let Some(w) = ui::window::Window::current() {
                ui::window::tell_unreadable(w.widget());
            }
        });
        events::always(events::Event::Transcribe, || {
            // How a transcription ended, once (TranscribeOutcomeToast).
            let Some(w) = ui::window::Window::current() else { return };
            if stt::transcribe::job().is_some() {
                return;
            }
            if let Some(o) = stt::transcribe::take_outcome() {
                w.toast(&match o {
                    stt::transcribe::Outcome::Done(_) => i18n::t("Transcript ready").to_string(),
                    stt::transcribe::Outcome::Cancelled(_) => i18n::t("Transcription cancelled").to_string(),
                    stt::transcribe::Outcome::Failed(_, e) => stt::transcribe::error_text(e).to_string(),
                });
            }
        });
        stt::auto::apply();
        test_steps(app);
    });
    app.connect_command_line(|app, cl| {
        let args: Vec<String> = cl.arguments().iter().skip(1).map(|a| a.to_string_lossy().to_string()).collect();
        let background = args.iter().any(|a| a == "--background");
        let mut pending = vec![];
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--record" => pending.push(ui::window::Pending::RecordTab),
                "--recordings" => pending.push(ui::window::Pending::RecordingsTab),
                "--record-for" => {
                    let Some(target) = args.get(i + 1) else {
                        cl.printerr_literal("--record-for needs a file or folder\n");
                        return glib::ExitCode::FAILURE;
                    };
                    let path = cl.create_file_for_arg(target).path().unwrap_or_else(|| target.into());
                    let path = if target.ends_with('/') { std::path::PathBuf::from(format!("{}/", path.display())) } else { path };
                    pending.push(ui::window::Pending::RecordFor(ui::record_for::Request { target: path, cl: Some(cl.clone()) }));
                    i += 1;
                }
                "--help" | "-h" => {
                    cl.print_literal("Usage: recorderctrl [--record | --recordings | --record-for FILE | --background]\n\n  --record            open the Record tab\n  --recordings        open the Recordings tab\n  --record-for FILE   record for another program: the recording is written to FILE (or into\n                      FILE when it's a folder) and its path printed when it's saved\n  --background        start without a window (Transcribe while charging)\n");
                    return glib::ExitCode::SUCCESS;
                }
                _ => {}
            }
            i += 1;
        }
        activate(app, !background || !pending.is_empty(), pending);
        glib::ExitCode::SUCCESS
    });
    app.connect_shutdown(|_| {
        // Quitting while recording: what was recorded is kept (recovered at the next start).
        rec::player::stop();
        data::keys::before_the_end(data::recordings::seal_plain);
    });
    let args: Vec<String> = std::env::args().collect();
    app.run_with_args(&args)
}

fn activate(app: &adw::Application, show: bool, pending: Vec<ui::window::Pending>) {
    let w = match ui::window::Window::current() {
        Some(w) => w,
        None if !show => return,
        None => {
            let w = ui::window::Window::new(app);
            w.start();
            w
        }
    };
    if show {
        // Locked before it's on the screen again, not once it is.
        if data::lock::needs_unlock() {
            w.show_lock();
        }
        w.present();
    }
    for p in pending {
        w.open(p);
    }
}

fn install_actions(app: &adw::Application) {
    let simple = |name: &str, f: fn()| {
        let a = gio::SimpleAction::new(name, None);
        a.connect_activate(move |_, _| f());
        app.add_action(&a);
    };
    simple("quit", || {
        if let Some(a) = app::get() {
            a.quit();
        }
    });
    app.set_accels_for_action("app.quit", &["<Ctrl>q"]);
    simple("show-record", || {
        if let Some(a) = app::get() {
            activate(&a, true, vec![ui::window::Pending::RecordTab]);
        }
    });
    simple("show-recordings", || {
        if let Some(a) = app::get() {
            activate(&a, true, vec![ui::window::Pending::RecordingsTab]);
        }
    });
    // Test builds only (RECORDERCTRL_STEPS): any program on the bus can call an action, and a recording is started
    // by hand in the app.
    #[cfg(feature = "testhooks")]
    simple("rec-start", rec::recorder::start);
    simple("rec-pause", rec::recorder::pause);
    simple("rec-resume", rec::recorder::resume);
    simple("rec-bookmark", rec::recorder::bookmark);
    simple("rec-stop", || rec::recorder::finish(true));
    simple("play-toggle", rec::player::toggle_loaded);
    simple("play-back", rec::player::back10);
    simple("play-forward", rec::player::forward10);
    simple("transcribe-cancel", stt::transcribe::cancel);
    let open = gio::SimpleAction::new("open-recording", Some(glib::VariantTy::INT64));
    open.connect_activate(|_, v| {
        let Some(id) = v.and_then(|v| v.get::<i64>()) else { return };
        if let Some(a) = app::get() {
            activate(&a, true, vec![ui::window::Pending::Recording(id)]);
        }
    });
    app.add_action(&open);
}

/// For checking flows on a device: RECORDERCTRL_STEPS="rec-start@1,rec-pause@3,…" runs the app's
/// actions (the notification buttons) at those seconds after start; "tab:<name>" and
/// "page:<name>" open a tab or a page.
fn test_steps(app: &adw::Application) {
    let Ok(steps) = crate::hook!("RECORDERCTRL_STEPS") else { return };
    for step in steps.split(',') {
        let Some((what, at)) = step.rsplit_once('@') else { continue };
        let Ok(secs) = at.parse::<f64>() else { continue };
        let (what, app) = (what.to_string(), app.clone());
        glib::timeout_add_local_once(std::time::Duration::from_millis((secs * 1000.0) as u64), move || {
            if let Some(tab) = what.strip_prefix("tab:") {
                if let Some(w) = ui::window::Window::current() {
                    w.select_tab(tab);
                }
            } else if let Some(p) = what.strip_prefix("page:") {
                if let Some(w) = ui::window::Window::current() {
                    ui::you::open_named(&w, p);
                }
            } else if what == "back" {
                if let Some(w) = ui::window::Window::current() {
                    w.pop();
                }
            } else {
                app.activate_action(&what, None);
            }
        });
    }
}

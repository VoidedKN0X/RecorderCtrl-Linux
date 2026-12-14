// SPDX-License-Identifier: GPL-3.0-only
//! "Transcribe while charging" (AutoTranscribe.kt): while the phone charges, recordings without a
//! transcript are transcribed by themselves, the oldest first, one at a time. Unplugging stops it;
//! it carries on next time. RecorderCtrl keeps running in the background for it (and starts at
//! login with --background) while the setting is on. Charging is read from UPower.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;

use gtk::prelude::*;
use gtk::{gio, glib};

use crate::data::{recordings, settings, transcripts};
use crate::stt::{models, transcribe, whisper};

thread_local! {
    /// Recordings that failed in this run, so they aren't tried again and again.
    static SKIPPED: RefCell<HashSet<i64>> = RefCell::new(HashSet::new());
    static CHARGING: Cell<bool> = const { Cell::new(false) };
    static WATCHING: Cell<bool> = const { Cell::new(false) };
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

pub fn skip(id: i64) {
    SKIPPED.with(|s| s.borrow_mut().insert(id));
}

/// Whether the test instance is running (RECORDERCTRL_DATA): it never starts at login.
fn test_mode() -> bool {
    crate::hook!("RECORDERCTRL_DATA").ok().is_some()
}

/// The login entry that starts RecorderCtrl in the background (no window).
fn set_autostart(on: bool) {
    if test_mode() {
        return;
    }
    let dir = glib::user_config_dir().join("autostart");
    let file = dir.join("com.vknxworks.RecorderCtrl.Background.desktop");
    if !on {
        let _ = std::fs::remove_file(file);
        return;
    }
    let exe = crate::exe_path();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(
        file,
        format!("[Desktop Entry]\nType=Application\nName=RecorderCtrl (background)\nComment=Transcribes recordings while the phone charges\nExec={exe} --background\nIcon=com.vknxworks.RecorderCtrl\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n"),
    );
}

/// The setting changed (or the app started): keep running for it, or not.
pub fn apply() {
    let s = settings::load();
    let on = s.auto_transcribe && whisper::supported();
    // "Run in the background" off: no login entry and nothing kept running once the window closes;
    // it then only transcribes while RecorderCtrl is open.
    let bg = on && s.run_in_background;
    set_autostart(bg);
    crate::app::hold("auto", bg);
    if on && !WATCHING.with(|w| w.replace(true)) {
        watch();
    }
    kick();
}

async fn on_battery() -> Option<bool> {
    let conn = gio::bus_get_future(gio::BusType::System).await.ok()?;
    let v = conn
        .call_future(Some("org.freedesktop.UPower"), "/org/freedesktop/UPower", "org.freedesktop.DBus.Properties", "Get", Some(&("org.freedesktop.UPower", "OnBattery").to_variant()), None, gio::DBusCallFlags::NONE, 3000)
        .await
        .ok()?;
    v.child_value(0).as_variant()?.get::<bool>()
}

fn watch() {
    glib::spawn_future_local(async {
        if let Ok(conn) = gio::bus_get_future(gio::BusType::System).await {
            #[allow(deprecated)]
            conn.signal_subscribe(Some("org.freedesktop.UPower"), Some("org.freedesktop.DBus.Properties"), Some("PropertiesChanged"), Some("/org/freedesktop/UPower"), None, gio::DBusSignalFlags::NONE, |_, _, _, _, _, _| kick());
        }
    });
    // And now and then, in case a change was missed.
    glib::timeout_add_seconds_local(120, || {
        kick();
        glib::ControlFlow::Continue
    });
}

/// Looks whether the next recording should be transcribed now (or a running one stopped).
pub fn kick() {
    if !WATCHING.with(|w| w.get()) || BUSY.with(|b| b.replace(true)) {
        return;
    }
    glib::spawn_future_local(async {
        let charging = on_battery().await.map(|b| !b).unwrap_or(false);
        CHARGING.with(|c| c.set(charging));
        BUSY.with(|b| b.set(false));
        if let Some(j) = transcribe::job() {
            if j.auto && !charging {
                transcribe::cancel_unplugged();
            }
            return;
        }
        let s = settings::load();
        if !charging || !s.auto_transcribe || !whisper::supported() || crate::rec::recorder::state().active() || !recordings::loaded() || models::model().is_none() {
            return;
        }
        let skipped = SKIPPED.with(|s| s.borrow().clone());
        let mut list = recordings::list();
        list.sort_by_key(|r| r.created_at);
        let lang = s.transcribe_language.clone();
        crate::rt::spawn(
            move || list.into_iter().find(|r| !skipped.contains(&r.id) && !transcripts::has_any(&r.file)),
            move |next| {
                if let Some(r) = next
                    && transcribe::job().is_none() && CHARGING.with(|c| c.get()) {
                        transcribe::start(&r, &lang, true);
                    }
            },
        );
    });
}

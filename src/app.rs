// SPDX-License-Identifier: GPL-3.0-only
//! The application object and what keeps RecorderCtrl going without its window (Android's
//! foreground services): while a recording runs, a transcription works or a recording is loaded
//! in the player, the app stays running when the window is closed and the phone doesn't
//! suspend (a session inhibitor and a logind sleep lock). Notifications go through here too.

use std::cell::RefCell;

use gtk::prelude::*;
use gtk::{gio, glib};

thread_local! {
    static APP: RefCell<Option<adw::Application>> = const { RefCell::new(None) };
    static HOLDS: RefCell<std::collections::HashMap<&'static str, gio::ApplicationHoldGuard>> = RefCell::new(Default::default());
    static INHIBITS: RefCell<std::collections::HashMap<&'static str, u32>> = RefCell::new(Default::default());
    static SLEEP_FD: RefCell<Option<std::os::fd::OwnedFd>> = const { RefCell::new(None) };
    static SLEEP_WANTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FEEDBACK: RefCell<Option<gio::DBusProxy>> = const { RefCell::new(None) };
}

/// A short vibration through feedbackd (Android's haptic feedback): [event] is a feedback theme event
/// such as "button-pressed".
pub fn haptic(event: &'static str) {
    let have = FEEDBACK.with(|f| f.borrow().clone());
    let send = move |p: &gio::DBusProxy| {
        let hints = glib::VariantDict::new(None).end();
        p.call("TriggerFeedback", Some(&(crate::app_id(), event, hints, -1i32).to_variant()), gio::DBusCallFlags::NONE, 1000, gio::Cancellable::NONE, |_| {});
    };
    match have {
        Some(p) => send(&p),
        None => {
            gio::DBusProxy::for_bus(gio::BusType::Session, gio::DBusProxyFlags::DO_NOT_LOAD_PROPERTIES | gio::DBusProxyFlags::DO_NOT_CONNECT_SIGNALS, None, "org.sigxcpu.Feedback", "/org/sigxcpu/Feedback", "org.sigxcpu.Feedback", gio::Cancellable::NONE, move |r| {
                if let Ok(p) = r {
                    send(&p);
                    FEEDBACK.with(|f| f.replace(Some(p)));
                }
            });
        }
    }
}

pub fn set(app: &adw::Application) {
    APP.with(|a| a.replace(Some(app.clone())));
}

pub fn get() -> Option<adw::Application> {
    APP.with(|a| a.borrow().clone())
}

/// Keeps the app running with the window closed while [why] holds.
pub fn hold(why: &'static str, on: bool) {
    let Some(app) = get() else { return };
    HOLDS.with(|h| {
        let mut h = h.borrow_mut();
        if on && !h.contains_key(why) {
            h.insert(why, app.hold());
        } else if !on {
            h.remove(why);
        }
    });
    update_sleep();
}

fn busy() -> bool {
    HOLDS.with(|h| h.borrow().keys().any(|k| *k == "record" || *k == "transcribe"))
}

/// Recording or transcribing: the phone must not suspend.
fn update_sleep() {
    let want = busy();
    if SLEEP_WANTED.with(|w| w.replace(want)) == want {
        return;
    }
    inhibit("suspend", gtk::ApplicationInhibitFlags::SUSPEND, want, None);
    if !want {
        SLEEP_FD.with(|f| f.replace(None));
        return;
    }
    glib::spawn_future_local(async move {
        let Ok(conn) = gio::bus_get_future(gio::BusType::System).await else { return };
        let args = ("sleep", "RecorderCtrl", "Recording or transcribing", "block").to_variant();
        let r = conn
            .call_with_unix_fd_list_future(Some("org.freedesktop.login1"), "/org/freedesktop/login1", "org.freedesktop.login1.Manager", "Inhibit", Some(&args), None, gio::DBusCallFlags::NONE, 5000, gio::UnixFDList::NONE)
            .await;
        if let Ok((_, Some(list))) = r {
            if let Ok(fd) = list.get(0) {
                if SLEEP_WANTED.with(|w| w.get()) {
                    SLEEP_FD.with(|f| f.replace(Some(fd)));
                }
            }
        }
    });
}

/// A session inhibitor (suspend, or the screen going off) for [why].
pub fn inhibit(why: &'static str, flags: gtk::ApplicationInhibitFlags, on: bool, window: Option<&gtk::Window>) {
    let Some(app) = get() else { return };
    INHIBITS.with(|i| {
        let mut i = i.borrow_mut();
        if on && !i.contains_key(why) {
            let cookie = app.inhibit(window, flags, Some("RecorderCtrl"));
            if cookie != 0 {
                i.insert(why, cookie);
            }
        } else if !on {
            if let Some(c) = i.remove(why) {
                app.uninhibit(c);
            }
        }
    });
}

pub fn notify(id: &str, n: &gio::Notification) {
    if let Some(app) = get() {
        n.set_icon(&gio::ThemedIcon::new(crate::APP_ID));
        app.send_notification(Some(id), n);
    }
}

pub fn withdraw(id: &str) {
    if let Some(app) = get() {
        app.withdraw_notification(id);
    }
}

/// Opens (or shows) the window.
pub fn show() {
    if let Some(app) = get() {
        app.activate();
    }
}

// SPDX-License-Identifier: GPL-3.0-only
//! The window (MainActivity.kt, AppRoot.kt): navigation, toasts, the app lock, the tabs, and what
//! notifications and other apps ask for (the Record tab, a recording, "Record for an app").

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::i18n::t;
use crate::data::lock;

/// Something to open once RecorderCtrl is unlocked.
#[derive(Clone, Debug)]
pub enum Pending {
    RecordTab,
    RecordingsTab,
    Recording(i64),
    /// "Record for an app": the recording is handed to [target] when it's saved.
    RecordFor(crate::ui::record_for::Request),
}

#[derive(Clone)]
pub struct Window(Rc<Inner>);

struct Inner {
    win: adw::ApplicationWindow,
    nav: adw::NavigationView,
    toasts: adw::ToastOverlay,
    pending: RefCell<Vec<Pending>>,
    select_tab: RefCell<Option<Rc<dyn Fn(&str)>>>,
    tab: RefCell<String>,
}

thread_local! {
    static CURRENT: RefCell<Option<Window>> = const { RefCell::new(None) };
}

impl Window {
    pub fn new(app: &adw::Application) -> Self {
        let nav = adw::NavigationView::new();
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&nav));
        let win = adw::ApplicationWindow::builder().application(app).title("RecorderCtrl").default_width(400).default_height(800).width_request(360).height_request(120).build();
        crate::ui::calm::dialogs(&win);
        crate::ui::inview::pages(&win);
        crate::ui::cover::install(&win, &toasts);
        crate::ui::widgets::watch_press(&win);
        // Closed screens and dialogs are freed (release.rs).
        crate::ui::release::watch(&win, &nav);
        win.connect_close_request(|_| {
            // A recording, a transcription or playback keeps going without the window (app.rs).
            lock::left_app();
            crate::app::inhibit("idle", gtk::ApplicationInhibitFlags::IDLE, false, None);
            CURRENT.with(|c| c.replace(None));
            glib::Propagation::Proceed
        });
        win.connect_is_active_notify(|w| {
            let Some(me) = Window::current() else { return };
            if !w.is_active() {
                lock::left_app();
            } else {
                if lock::needs_unlock() {
                    me.show_lock();
                }
                lock::here();
            }
            me.update_screen_on();
        });
        let this = Self(Rc::new(Inner { win, nav, toasts, pending: RefCell::new(vec![]), select_tab: RefCell::new(None), tab: RefCell::new("record".into()) }));
        CURRENT.with(|c| c.replace(Some(this.clone())));
        crate::events::on(crate::events::Event::Recorder, &this.0.win, || {
            if let Some(w) = Window::current() {
                w.update_screen_on();
            }
        });
        crate::events::on(crate::events::Event::Settings, &this.0.win, || {
            if let Some(w) = Window::current() {
                w.update_screen_on();
            }
        });
        this
    }

    pub fn current() -> Option<Window> {
        CURRENT.with(|c| c.borrow().clone())
    }
    pub fn present(&self) {
        self.0.win.present();
    }
    pub fn widget(&self) -> &adw::ApplicationWindow {
        &self.0.win
    }
    pub fn nav(&self) -> &adw::NavigationView {
        &self.0.nav
    }
    pub fn push(&self, p: &adw::NavigationPage) {
        self.0.nav.push(p);
    }
    pub fn pop(&self) {
        self.0.nav.pop();
    }
    /// Messages sit above the floating tab bar while the tabs show, not on it.
    fn lift_toasts(&self) {
        if self.0.nav.visible_page().and_then(|p| p.tag()).is_some_and(|t| t == "home") {
            self.0.toasts.add_css_class("above-bar");
        } else {
            self.0.toasts.remove_css_class("above-bar");
        }
    }
    pub fn toast(&self, t: &str) {
        // A long text wraps instead of being cut off at the edge of the message.
        let toast = adw::Toast::new("");
        // Fewer characters a line when the text is large, or the message is measured wider than the
        // screen, too low for its lines, and the first and last line are cut off.
        let chars = (30.0 * 98304.0 / gtk::Settings::default().map_or(98304, |s| s.gtk_xft_dpi()).max(98304) as f64) as i32;
        // (But as many as its longest word has, up to 19: a word stays whole where there is room.)
        let chars = t.split_whitespace().map(|w| w.chars().count() as i32).max().unwrap_or(0).min(19).max(chars);
        let label = gtk::Label::builder().label(t).wrap(t.chars().count() as i32 > chars).wrap_mode(gtk::pango::WrapMode::WordChar).max_width_chars(chars).justify(gtk::Justification::Center).build();
        toast.set_custom_title(Some(&label));
        toast.set_timeout(4);
        self.lift_toasts();
        self.0.toasts.add_toast(toast);
    }
    pub fn set_select_tab(&self, f: Rc<dyn Fn(&str)>) {
        self.0.select_tab.replace(Some(f));
    }
    pub fn select_tab(&self, name: &str) {
        if let Some(h) = self.0.nav.find_page("home") {
            self.0.nav.pop_to_page(&h);
        }
        let f = self.0.select_tab.borrow().clone();
        if let Some(f) = f {
            f(name);
        }
    }
    /// The tab showing changed (for "Keep screen on").
    pub fn tab_changed(&self, name: &str) {
        self.0.tab.replace(name.to_string());
        self.update_screen_on();
    }

    /// "Keep screen on": while recording on the Record screen, with the window in front.
    pub fn update_screen_on(&self) {
        let on_record = self.0.nav.visible_page().and_then(|p| p.tag()).is_some_and(|t| t == "home" || t == "record-for") && (self.0.tab.borrow().as_str() == "record" || self.0.nav.visible_page().and_then(|p| p.tag()).is_some_and(|t| t == "record-for"));
        let on = crate::data::settings::load().keep_screen_on && crate::rec::recorder::state().active() && on_record && self.0.win.is_active() && !lock::is_locked();
        crate::app::inhibit("idle", gtk::ApplicationInhibitFlags::IDLE, on, Some(self.0.win.upcast_ref()));
    }

    pub fn start(&self) {
        if lock::needs_unlock() {
            lock::lock();
        }
        self.show_main();
        if lock::enabled() && lock::is_locked() {
            self.show_lock();
        }
        tell_unreadable(&self.0.win);
        let w = self.clone();
        self.0.nav.connect_visible_page_notify(move |_| w.update_screen_on());
        let w = self.clone();
        crate::events::on(crate::events::Event::NotSaved, &self.0.win, move || {
            // (Instead of a "Saved" that is on the screen already.)
            w.0.toasts.dismiss_all();
            w.toast(t("This couldn't be saved. Is this phone's storage full?"));
        });
    }

    pub fn show_main(&self) {
        self.0.select_tab.replace(None);
        self.0.nav.replace(&[crate::ui::home::page(self)]);
        self.run_pending();
    }

    pub fn show_lock(&self) {
        if crate::ui::cover::shown(&self.0.win) {
            return;
        }
        lock::lock();
        // Locked: playback pauses (Android's onLocked).
        crate::rec::player::pause();
        crate::ui::lock::lock_screen(self);
    }

    /// After unlocking.
    pub fn unlocked(&self) {
        self.run_pending();
        self.update_screen_on();
    }

    pub fn open(&self, p: Pending) {
        self.0.pending.borrow_mut().push(p);
        self.run_pending();
    }

    fn run_pending(&self) {
        if lock::enabled() && lock::is_locked() {
            return;
        }
        let list = std::mem::take(&mut *self.0.pending.borrow_mut());
        for p in list {
            match p {
                Pending::RecordTab => self.select_tab("record"),
                Pending::RecordingsTab => self.select_tab("recordings"),
                Pending::Recording(id) => {
                    crate::ui::recordings::open_recording(id);
                    self.select_tab("recordings");
                }
                Pending::RecordFor(req) => crate::ui::record_for::open(self, req),
            }
        }
    }
}

/// Says once what of the app's own files couldn't be read.
/// Not behind the app lock: the note stays until it is unlocked (lock.rs asks again then).
pub fn tell_unreadable(win: &adw::ApplicationWindow) {
    if crate::ui::cover::shown(win) {
        return;
    }
    crate::ui::unreadable::tell(win, &[
        (crate::data::settings::path(), t("Settings: some are back to what they were at the start, and transcribing while charging is off. Check them.")),
        (crate::data::recordings::index_path(), t("Recordings: all of them are still there, but some may have lost their name or bookmarks.")),
        (crate::data::transcripts::unread_file(), t("Transcripts: one or more couldn't be read. Transcribe those recordings again.")),
        (crate::data::lock::lost_file(), t("App lock: what it saved was damaged, so the lock is off now. Set a PIN again.")),
    ]);
}

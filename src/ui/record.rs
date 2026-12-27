// SPDX-License-Identifier: GPL-3.0-only
//! The Record tab (RecordScreen.kt): the time inside a ring that goes round once a minute, the
//! level meter, Record, Pause or Resume, Stop and save, Discard, and Add bookmark. The panel is
//! also what "Record for an app" shows.

use std::cell::{Cell, RefCell};
use std::f64::consts::PI;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::data::recordings::Recording;
use crate::data::settings::{self, Mic, Quality, Source};
use crate::events::{self, Event};
use crate::i18n::{f, plural, t};
use crate::rec::recorder::{self, SaveResult, Status};
use crate::ui::widgets::*;
use crate::ui::window::Window;
use crate::util::format_duration;

/// Below this much free storage the Record screen warns (it never stops a recording).
const LOW_SPACE_BYTES: u64 = 100 * 1024 * 1024;

pub fn view(win: &Window) -> gtk::Widget {
    let col = column();
    col.append(&crate::ui::home::tab_title(t("Record"), None));
    let w = win.clone();
    col.append(&panel(win, true, Rc::new(move |r: Recording| {
        // The new recording opens in the Recordings tab, ready to play.
        crate::ui::recordings::open_recording(r.id);
        w.select_tab("recordings");
    })));
    let s = scrolled(&col);
    s.add_css_class("tab-content");
    s.upcast()
}

pub fn quality_label(q: Quality) -> &'static str {
    match q {
        Quality::Standard => t("Standard"),
        Quality::High => t("High"),
        Quality::Opus => t("Small"),
        Quality::Lossless => t("Lossless"),
    }
}

pub fn quality_detail(q: Quality) -> &'static str {
    match q {
        Quality::Standard => t("AAC .m4a, about 45 MB an hour"),
        Quality::High => t("AAC .m4a, about 85 MB an hour"),
        Quality::Opus => t("Opus .ogg, about 30 MB an hour"),
        Quality::Lossless => t("WAV, 16-bit, about 330 MB an hour (660 MB in stereo)"),
    }
}

pub fn mic_label(m: Mic) -> &'static str {
    match m {
        Mic::Auto => t("Automatic"),
        Mic::BuiltIn => t("Phone"),
        Mic::Wired => t("Wired or USB"),
        Mic::Bluetooth => t("Bluetooth"),
    }
}

pub fn mic_detail(m: Mic) -> &'static str {
    match m {
        Mic::Auto => t("The phone picks, as before"),
        Mic::BuiltIn => t("The phone's own microphone, even with a headset connected"),
        Mic::Wired => t("A headset with a mic on the headphone jack, or a USB-C microphone"),
        Mic::Bluetooth => t("A Bluetooth headset's microphone; in mono, with voice processing"),
    }
}

pub fn source_label(s: Source) -> &'static str {
    match s {
        Source::Standard => t("Standard"),
        Source::Voice => t("Voice"),
        Source::Unprocessed => t("Unprocessed"),
    }
}

pub fn source_detail(s: Source) -> &'static str {
    match s {
        Source::Standard => t("The phone's normal recording sound"),
        Source::Voice => t("Less background noise and echo, for talks and notes"),
        Source::Unprocessed => t("No filtering, for music"),
    }
}

/// The glowing ring (CtrlHeroRing), lit for [fraction] of a turn.
fn ring(fraction: Rc<Cell<f64>>) -> gtk::DrawingArea {
    let da = gtk::DrawingArea::builder().content_width(236).content_height(236).halign(gtk::Align::Center).css_classes(["ring"]).build();
    da.set_draw_func(move |_, cr, width, height| {
        // PulseColors.Glow (the mint, or the wallpaper's colour) on CtrlHeroRing's track.
        let pal = crate::theme::palette();
        let accent = pal.accent;
        let stroke = 18.0;
        let (cx, cy) = (width as f64 / 2.0, height as f64 / 2.0);
        let r = (width.min(height) as f64) / 2.0 - stroke / 2.0 - 8.0;
        let track = pal.ring_track;
        cr.set_source_rgb(track.0 as f64, track.1 as f64, track.2 as f64);
        cr.set_line_width(stroke);
        cr.arc(cx, cy, r, 0.0, 2.0 * PI);
        let _ = cr.stroke();
        let fr = fraction.get().clamp(0.0, 1.0);
        if fr <= 0.0 {
            return;
        }
        let (a0, a1) = (-PI / 2.0, -PI / 2.0 + fr * 2.0 * PI);
        let (ar, ag, ab) = (accent.0 as f64, accent.1 as f64, accent.2 as f64);
        arc(cr, (ar, ag, ab), 1.0, stroke, (cx, cy, r), a0, a1, fr);
    });
    da
}

/// The lit part of the ring: lighter half-way round (a sweep from the accent to a paler accent and back).
#[allow(clippy::too_many_arguments)]
fn arc(cr: &gtk::cairo::Context, (ar, ag, ab): (f64, f64, f64), alpha: f64, stroke: f64, (cx, cy, r): (f64, f64, f64), a0: f64, a1: f64, fr: f64) {
    let steps = (fr * 120.0).ceil().max(1.0) as i32;
    cr.set_line_width(stroke);
    for i in 0..steps {
        let s = a0 + (a1 - a0) * i as f64 / steps as f64;
        let e = a0 + (a1 - a0) * (i + 1) as f64 / steps as f64;
        let pos = (i as f64 / 120.0).min(1.0);
        let mix = 0.45 * (1.0 - (2.0 * pos - 1.0).abs());
        cr.set_source_rgba(ar + (1.0 - ar) * mix, ag + (1.0 - ag) * mix, ab + (1.0 - ab) * mix, alpha);
        cr.set_line_cap(if i == 0 || i == steps - 1 { gtk::cairo::LineCap::Round } else { gtk::cairo::LineCap::Butt });
        cr.arc(cx, cy, r, s, e + 0.002);
        let _ = cr.stroke();
    }
}

/// The ring's glow: a copy of the lit part at 55% (35% in light) under it, blurred 14 like Compose's
/// Modifier.blur(14.dp) (glow.rs). Redrawn with the ring.
fn ring_glow(da: &gtk::DrawingArea, fraction: Rc<Cell<f64>>) -> crate::ui::glow::Glow {
    crate::ui::glow::Glow::new(da, 14.0, move |cr, width, height| {
        let fr = fraction.get().clamp(0.0, 1.0);
        if fr <= 0.0 {
            return;
        }
        let pal = crate::theme::palette();
        let stroke = 18.0;
        let (cx, cy) = (width as f64 / 2.0, height as f64 / 2.0);
        let r = (width.min(height) as f64) / 2.0 - stroke / 2.0 - 8.0;
        let (a0, a1) = (-PI / 2.0, -PI / 2.0 + fr * 2.0 * PI);
        let a = pal.accent;
        arc(cr, (a.0 as f64, a.1 as f64, a.2 as f64), if pal.dark { 0.55 } else { 0.35 }, stroke, (cx, cy, r), a0, a1, fr);
    })
}

/// Loudness bars, newest on the right.
fn levels_view() -> gtk::DrawingArea {
    let da = gtk::DrawingArea::builder().content_height(64).hexpand(true).build();
    da.set_draw_func(|w, cr, width, height| {
        let c = w.color();
        let levels = recorder::levels();
        let n = recorder::LEVELS;
        let bw = width as f64 / n as f64;
        let offset = n - levels.len().min(n);
        for (i, l) in levels.iter().rev().take(n).rev().enumerate() {
            let l = *l as f64;
            let h = (height as f64 * (0.06 + 0.94 * l)).min(height as f64);
            cr.set_source_rgba(c.red() as f64, c.green() as f64, c.blue() as f64, 0.35 + 0.65 * l);
            let x = (offset + i) as f64 * bw + bw * 0.2;
            let y = (height as f64 - h) / 2.0;
            let (rw, r) = (bw * 0.6, bw * 0.3);
            cr.new_sub_path();
            cr.arc(x + rw - r, y + r, r, -PI / 2.0, 0.0);
            cr.arc(x + rw - r, y + h - r, r, 0.0, PI / 2.0);
            cr.arc(x + r, y + h - r, r, PI / 2.0, PI);
            cr.arc(x + r, y + r, r, PI, 1.5 * PI);
            cr.close_path();
            let _ = cr.fill();
        }
    });
    da
}

fn big_button(icon_name: &str, text: &str, accent: bool) -> gtk::Button {
    // An icon and a label that wraps onto two lines on a narrow phone (long Dutch and German labels).
    let content = hbox(8);
    content.set_halign(gtk::Align::Center);
    let i = gtk::Image::from_icon_name(icon_name);
    content.append(&i);
    let l = gtk::Label::builder().label(text).wrap(true).justify(gtk::Justification::Center).build();
    content.append(&l);
    gtk::Button::builder().child(&content).hexpand(true).css_classes(["big-button", if accent { "accent-button" } else { "outline-button" }]).build()
}

/// Timer, ring, level meter and the buttons. [on_saved] gets a recording this panel saved.
pub fn panel(win: &Window, show_quality: bool, on_saved: Rc<dyn Fn(Recording)>) -> gtk::Box {
    let root = vbox(14);
    let warnings = vbox(10);
    root.append(&warnings);

    let hero = vbox(4);
    hero.add_css_class("hero");
    let fraction = Rc::new(Cell::new(0.0));
    let ring_da = ring(fraction.clone());
    let ring_glow = ring_glow(&ring_da, fraction.clone());
    let inside = vbox(2);
    inside.set_halign(gtk::Align::Center);
    inside.set_valign(gtk::Align::Center);
    let time = gtk::Label::builder().css_classes(["hero-number"]).build();
    let status = gtk::Label::builder().css_classes(["hero-status"]).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).justify(gtk::Justification::Center).max_width_chars(16).build();
    inside.append(&time);
    inside.append(&status);
    let ov = gtk::Overlay::new();
    ov.set_child(Some(&ring_glow));
    ov.add_overlay(&inside);
    ov.set_halign(gtk::Align::Center);
    hero.append(&ov);
    let line = gtk::Label::builder().css_classes(["hero-line"]).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).justify(gtk::Justification::Center).build();
    let sub = gtk::Label::builder().css_classes(["hero-sub"]).build();
    hero.append(&line);
    hero.append(&sub);
    let levels = levels_view();
    levels.set_margin_top(12);
    hero.append(&levels);
    root.append(&hero);

    // One row; with large text "Stop and save" goes under the others.
    let buttons = adw::WrapBox::builder().child_spacing(10).line_spacing(10).wrap_policy(adw::WrapPolicy::Minimum).justify(adw::JustifyMode::Fill).justify_last_line(true).build();
    root.append(&buttons);
    let record = big_button("audio-input-microphone-symbolic", t("Record"), true);
    let discard = gtk::Button::builder().icon_name("user-trash-symbolic").tooltip_text(t("Discard")).css_classes(["big-square", "outline-button", "danger-icon"]).build();
    let pause = big_button("media-playback-pause-symbolic", t("Pause"), false);
    let stop = big_button("media-playback-stop-symbolic", t("Stop and save"), true);
    let saving = big_button("media-playback-stop-symbolic", t("Saving"), false);
    saving.set_sensitive(false);
    let running = hbox(10);
    running.append(&discard);
    running.append(&pause);
    buttons.append(&record);
    buttons.append(&running);
    buttons.append(&stop);
    buttons.append(&saving);
    let bookmark = wide_button("bookmark-new-symbolic", t("Add bookmark"), false, recorder::bookmark);
    bookmark.set_margin_top(2);
    root.append(&bookmark);
    let hint = note(t("Recording keeps going with the screen off or in another app; the notification has Pause and Stop."));
    root.append(&hint);

    record.connect_clicked(|_| recorder::start());
    pause.connect_clicked(|_| {
        if recorder::state().status == Status::Recording {
            recorder::pause();
        } else {
            recorder::resume();
        }
    });
    stop.connect_clicked(|_| recorder::finish(true));
    {
        let w = win.clone();
        discard.connect_clicked(move |_| {
            confirm(w.widget(), t("Discard this recording?"), t("What you recorded so far is deleted."), t("Discard"), true, || recorder::finish(false));
        });
    }

    {
        // The ring is drawn in the palette's colours: draw it again when they change.
        let weak = ring_da.downgrade();
        crate::theme::on_change(move || {
            if let Some(r) = weak.upgrade() {
                r.queue_draw();
            }
        });
    }
    let low_space = Rc::new(Cell::new(false));
    let refresh: Rc<dyn Fn()> = {
        let (warnings, time, status, line, sub, ring_da, fraction, levels) = (warnings.clone(), time.clone(), status.clone(), line.clone(), sub.clone(), ring_da.clone(), fraction.clone(), levels.clone());
        let (record, running, pause, stop, saving, bookmark, hint, low_space) = (record.clone(), running.clone(), pause.clone(), stop.clone(), saving.clone(), bookmark.clone(), hint.clone(), low_space.clone());
        Rc::new(move || {
            let st = recorder::state();
            let s = settings::load();
            clear(&warnings);
            if low_space.get() {
                warnings.append(&warning_card("drive-harddisk-symbolic", t("The phone's storage is almost full (less than 100 MB free). A long recording may not fit.")));
            }
            if st.active() && st.mic_fallback {
                warnings.append(&warning_card("microphone-disabled-symbolic", &f("{mic} isn't connected, so this recording uses the phone's own choice of microphone.", &[("mic", &mic_label(s.mic))])));
            }
            if st.active() && st.no_sound {
                warnings.append(&warning_card("microphone-disabled-symbolic", t("This phone's sound service isn't sending any sound, so nothing is being recorded now. What was recorded before is kept when you stop.")));
            }
            warnings.set_visible(warnings.first_child().is_some());
            let elapsed = st.elapsed();
            set_time(&time, &format_duration(elapsed, true));
            status.set_label(match st.status {
                Status::Recording if st.no_sound => t("No sound is coming in"),
                Status::Recording => t("Recording now"),
                Status::Paused if st.paused_for_call => t("Paused for a call"),
                Status::Paused => t("Paused"),
                Status::Saving => t("Saving"),
                Status::Idle => t("Ready"),
            });
            fraction.set((elapsed % 60_000) as f64 / 60_000.0);
            ring_da.queue_draw();
            if show_quality {
                let mut l = quality_label(s.quality).to_string();
                if s.stereo {
                    l.push_str(", ");
                    l.push_str(t("Stereo"));
                }
                if s.mic != Mic::Auto {
                    l.push_str(", ");
                    l.push_str(mic_label(s.mic));
                }
                line.set_label(&l);
            }
            line.set_visible(show_quality);
            sub.set_label(&if st.bookmarks.is_empty() { String::new() } else { plural(st.bookmarks.len() as i64, "{n} bookmark", "{n} bookmarks", &[]) });
            sub.set_visible(!st.bookmarks.is_empty());
            levels.queue_draw();
            record.set_visible(st.status == Status::Idle);
            running.set_visible(st.active());
            if st.status == Status::Recording {
                set_big_button(&pause, "media-playback-pause-symbolic", t("Pause"));
            } else {
                set_big_button(&pause, "media-playback-start-symbolic", t("Resume"));
            }
            stop.set_visible(st.active());
            saving.set_visible(st.status == Status::Saving);
            bookmark.set_visible(st.active());
            hint.set_visible(st.status == Status::Idle);
        })
    };
    let check_space: Rc<dyn Fn()> = {
        let (low_space, refresh) = (low_space.clone(), refresh.clone());
        Rc::new(move || {
            let low = crate::data::paths::free_space(&crate::data::paths::recordings_dir()).is_some_and(|f| f < LOW_SPACE_BYTES);
            if low_space.replace(low) != low {
                refresh();
            }
        })
    };
    refresh();
    check_space();
    // The time runs while recording and the panel shows.
    let ticker: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));
    let update_ticker: Rc<dyn Fn()> = {
        let (ticker, refresh, root) = (ticker.clone(), refresh.clone(), root.clone());
        Rc::new(move || {
            let want = recorder::state().status == Status::Recording && root.is_mapped();
            let have = ticker.borrow().is_some();
            if want && !have {
                let r = refresh.clone();
                *ticker.borrow_mut() = Some(glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
                    r();
                    glib::ControlFlow::Continue
                }));
            } else if !want && have
                && let Some(id) = ticker.borrow_mut().take() {
                    id.remove();
                }
        })
    };
    let handle_result: Rc<dyn Fn()> = {
        let (root, w, on_saved) = (root.clone(), win.clone(), on_saved.clone());
        Rc::new(move || {
            if !root.is_mapped() || recorder::state().status != Status::Idle {
                return;
            }
            match recorder::take_result() {
                Some(SaveResult::Saved(r)) => on_saved(r),
                Some(SaveResult::Kept) => w.toast(t("This recording can't be read right now. It's kept, and RecorderCtrl tries again the next time it starts.")),
                Some(SaveResult::Failed) => w.toast(t("Couldn't record. Another app may be using the microphone.")),
                _ => {}
            }
        })
    };
    {
        let (refresh, update_ticker, check_space, handle_result) = (refresh.clone(), update_ticker.clone(), check_space.clone(), handle_result.clone());
        events::on(Event::Recorder, &root, move || {
            refresh();
            update_ticker();
            check_space();
            handle_result();
        });
    }
    {
        let levels = levels.clone();
        events::on(Event::Levels, &root, move || {
            if levels.is_mapped() {
                levels.queue_draw();
            }
        });
    }
    {
        let refresh = refresh.clone();
        events::on(Event::Settings, &root, move || refresh());
    }
    {
        let (update_ticker, refresh, handle_result) = (update_ticker.clone(), refresh.clone(), handle_result.clone());
        root.connect_map(move |_| {
            refresh();
            update_ticker();
            handle_result();
        });
    }
    {
        let update_ticker = update_ticker.clone();
        root.connect_unmap(move |_| update_ticker());
    }
    root
}

fn set_big_button(b: &gtk::Button, icon_name: &str, text: &str) {
    let Some(c) = b.child() else { return };
    if let Some(i) = c.first_child().and_then(|w| w.downcast::<gtk::Image>().ok()) {
        i.set_icon_name(Some(icon_name));
    }
    if let Some(l) = c.last_child().and_then(|w| w.downcast::<gtk::Label>().ok()) {
        l.set_label(text);
    }
}

/// Shows the time, smaller when it would touch the ring: from an hour on, or with large text.
fn set_time(label: &gtk::Label, text: &str) {
    const ROOM: f64 = 162.0;
    let longer = label.text().chars().count() != text.chars().count();
    label.set_label(text);
    if longer {
        label.set_attributes(None);
        let width = label.measure(gtk::Orientation::Horizontal, -1).1 as f64;
        if width > ROOM {
            let attrs = gtk::pango::AttrList::new();
            attrs.insert(gtk::pango::AttrFloat::new_scale(ROOM / width));
            label.set_attributes(Some(&attrs));
        }
    }
}

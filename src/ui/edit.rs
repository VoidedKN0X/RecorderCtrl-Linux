// SPDX-License-Identifier: GPL-3.0-only
//! Trim and cut (EditScreen.kt): pick a part of a recording, then keep only that part or remove
//! it. The result is saved as a new recording; the original stays as it is.

use std::cell::Cell;
use std::f64::consts::PI;
use std::rc::Rc;

use adw::prelude::*;

use crate::data::recordings::{self, Recording};
use crate::events::{self, Event};
use crate::i18n::{f, t};
use crate::rec::editor::{self, Mode};
use crate::rec::{player, recorder};
use crate::ui::widgets::*;
use crate::ui::window::Window;
use crate::util::format_duration;

/// A slider with two handles (RangeSlider): [start] and [end] in ms of [dur].
fn range_slider(dur: i64, start: Rc<Cell<i64>>, end: Rc<Cell<i64>>, changed: Rc<dyn Fn()>) -> gtk::DrawingArea {
    let da = gtk::DrawingArea::builder().content_height(44).hexpand(true).css_classes(["range"]).build();
    let pad = 14.0;
    {
        let (start, end) = (start.clone(), end.clone());
        da.set_draw_func(move |w, cr, width, height| {
            let a = w.color();
            let fg = w.parent().map(|p| p.color()).unwrap_or(a);
            let span = width as f64 - 2.0 * pad;
            let x = |ms: i64| pad + span * ms as f64 / dur.max(1) as f64;
            let cy = height as f64 / 2.0;
            cr.set_line_cap(gtk::cairo::LineCap::Round);
            cr.set_line_width(6.0);
            cr.set_source_rgba(fg.red() as f64, fg.green() as f64, fg.blue() as f64, 0.15);
            cr.move_to(pad, cy);
            cr.line_to(pad + span, cy);
            let _ = cr.stroke();
            cr.set_source_rgb(a.red() as f64, a.green() as f64, a.blue() as f64);
            cr.move_to(x(start.get()), cy);
            cr.line_to(x(end.get()), cy);
            let _ = cr.stroke();
            for ms in [start.get(), end.get()] {
                cr.arc(x(ms), cy, 11.0, 0.0, 2.0 * PI);
                let _ = cr.fill();
            }
        });
    }
    let drag = gtk::GestureDrag::new();
    let which = Rc::new(Cell::new(0u8));
    let origin = Rc::new(Cell::new(0.0f64));
    let to_ms = move |w: &gtk::DrawingArea, x: f64| -> i64 {
        let span = w.width() as f64 - 2.0 * pad;
        (((x - pad) / span.max(1.0)).clamp(0.0, 1.0) * dur as f64) as i64
    };
    {
        let (start, end, which, origin, da2, changed) = (start.clone(), end.clone(), which.clone(), origin.clone(), da.clone(), changed.clone());
        drag.connect_drag_begin(move |_, x, _| {
            if !da2.is_sensitive() {
                return;
            }
            origin.set(x);
            let ms = to_ms(&da2, x);
            let pick = if (ms - start.get()).abs() <= (ms - end.get()).abs() && !(ms > end.get()) { 1 } else { 2 };
            which.set(pick);
            set(&start, &end, pick, ms, dur);
            changed();
            da2.queue_draw();
        });
    }
    {
        let (start, end, which, origin, da2, changed) = (start.clone(), end.clone(), which.clone(), origin.clone(), da.clone(), changed.clone());
        drag.connect_drag_update(move |g, dx, dy| {
            if which.get() == 0 {
                return;
            }
            // By finger the page took a drag to the right (back), and the start stayed where it was.
            // (Also at the left edge: the start stands there.)
            if dx.abs() > 8.0 && dx.abs() > dy.abs() {
                g.set_state(gtk::EventSequenceState::Claimed);
            }
            set(&start, &end, which.get(), to_ms(&da2, origin.get() + dx), dur);
            changed();
            da2.queue_draw();
        });
    }
    drag.connect_drag_end(move |_, _, _| which.set(0));
    da.add_controller(drag);
    da
}

fn set(start: &Cell<i64>, end: &Cell<i64>, which: u8, ms: i64, dur: i64) {
    if which == 1 {
        start.set(ms.clamp(0, end.get()));
    } else {
        end.set(ms.clamp(start.get(), dur));
    }
}

pub fn page(win: &Window, id: i64) -> adw::NavigationPage {
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&BackBar::new(t("Trim or cut"), None).hb);
    let page = adw::NavigationPage::builder().title(t("Trim or cut")).tag("edit").child(&tv).build();
    let Some(r) = recordings::get(id) else {
        tv.set_content(Some(&message_view("recorderctrl-graphic-eq-symbolic", t("This recording isn't there any more"), None, None)));
        return page;
    };
    tv.set_content(Some(&scrolled(&body(win, &r))));
    page
}

fn nudge_row(text: &str, value: &gtk::Label, minus: impl Fn() + 'static, plus: impl Fn() + 'static) -> (gtk::Box, gtk::Button, gtk::Button) {
    let row = hbox(8);
    let l = label(text, &[]);
    l.set_hexpand(true);
    row.append(&l);
    let m = square_button("list-remove-symbolic", t("1 second earlier"), minus);
    row.append(&m);
    value.add_css_class("mono");
    value.set_width_chars(7);
    row.append(value);
    let p = square_button("list-add-symbolic", t("1 second later"), plus);
    row.append(&p);
    (row, m, p)
}

fn body(win: &Window, r: &Recording) -> gtk::Box {
    let col = column();
    let dur = r.duration_ms.max(1);
    let start = Rc::new(Cell::new(0i64));
    let end = Rc::new(Cell::new(dur));
    let busy = Rc::new(Cell::new(false));
    col.append(&gtk::Label::builder().label(&r.name).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["title-3"]).build());
    let selection = gtk::Label::builder().xalign(0.0).wrap(true).css_classes(["mono", "dim-label"]).build();
    col.append(&selection);
    let start_l = gtk::Label::new(None);
    let end_l = gtk::Label::new(None);
    let refresh_cell: Rc<std::cell::RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(std::cell::RefCell::new(None));
    let changed: Rc<dyn Fn()> = {
        let rc = refresh_cell.clone();
        Rc::new(move || {
            if let Some(f) = rc.borrow().clone() {
                f();
            }
        })
    };
    let slider = range_slider(dur, start.clone(), end.clone(), changed.clone());
    col.append(&slider);
    let (s_row, s_m, s_p) = {
        let (st, en, ch) = (start.clone(), end.clone(), changed.clone());
        let (st2, en2, ch2) = (start.clone(), end.clone(), changed.clone());
        nudge_row(t("Start"), &start_l, move || {
            st.set((st.get() - 1000).max(0));
            let _ = &en;
            ch();
        }, move || {
            st2.set((st2.get() + 1000).min(en2.get()));
            ch2();
        })
    };
    col.append(&s_row);
    let (e_row, e_m, e_p) = {
        let (st, en, ch) = (start.clone(), end.clone(), changed.clone());
        let (en2, ch2) = (end.clone(), changed.clone());
        nudge_row(t("End"), &end_l, move || {
            en.set((en.get() - 1000).max(st.get()));
            ch();
        }, move || {
            en2.set((en2.get() + 1000).min(dur));
            ch2();
        })
    };
    col.append(&e_row);
    let preview = {
        let (r2, st) = (r.clone(), start.clone());
        wide_button("media-playback-start-symbolic", t("Play the selection"), false, move || {
            let p = player::state();
            if p.id == Some(r2.id) && p.playing {
                player::pause();
            } else {
                player::play_from(&r2, st.get());
            }
        })
    };
    col.append(&preview);
    let keep = wide_button("edit-cut-symbolic", t("Keep only the selection"), true, || {});
    keep.set_margin_top(4);
    let remove = wide_button("list-remove-symbolic", t("Remove the selection"), false, || {});
    col.append(&keep);
    col.append(&remove);
    let note_l = note(t("The result is saved as a new recording; this one stays as it is. Nothing is re-encoded, so the sound doesn't change. In .m4a and .ogg recordings the edges fall on the nearest 20 milliseconds or so."));
    col.append(&note_l);

    let refresh: Rc<dyn Fn()> = {
        let (selection, start_l, end_l, start, end, busy, keep, remove, preview, slider, note_l, r) = (selection.clone(), start_l.clone(), end_l.clone(), start.clone(), end.clone(), busy.clone(), keep.clone(), remove.clone(), preview.clone(), slider.clone(), note_l.clone(), r.clone());
        let buttons = [s_m.clone(), s_p.clone(), e_m.clone(), e_p.clone()];
        Rc::new(move || {
            let (a, b) = (start.get(), end.get());
            selection.set_label(&f("Selection {start} – {end} ({length})", &[("start", &format_duration(a, false)), ("end", &format_duration(b, false)), ("length", &format_duration(b - a, false))]));
            start_l.set_label(&format_duration(a, false));
            end_l.set_label(&format_duration(b, false));
            let idle = !busy.get();
            let rec = recorder::state().active();
            keep.set_sensitive(idle && !rec && editor::valid(Mode::Trim, a, b, dur));
            remove.set_sensitive(idle && !rec && editor::valid(Mode::Cut, a, b, dur));
            preview.set_sensitive(idle && !rec);
            slider.set_sensitive(idle);
            for x in &buttons {
                x.set_sensitive(idle);
            }
            let p = player::state();
            let previewing = p.id == Some(r.id) && p.playing;
            set_wide_button(&preview, if previewing { "media-playback-pause-symbolic" } else { "media-playback-start-symbolic" }, if previewing { t("Pause") } else { t("Play the selection") });
            note_l.set_label(if busy.get() { t("Saving…") } else { t("The result is saved as a new recording; this one stays as it is. Nothing is re-encoded, so the sound doesn't change. In .m4a and .ogg recordings the edges fall on the nearest 20 milliseconds or so.") });
            slider.queue_draw();
        })
    };
    refresh_cell.replace(Some(refresh.clone()));
    // The refresh closure holds this cell and the cell the closure: emptied once the screen is
    // closed (release.rs), or the screen stayed in memory.
    let rc = refresh_cell.clone();
    crate::ui::release::on_close(&col, move || drop(rc.take()));
    refresh();
    {
        // The preview stops at the end of the selection.
        let (refresh, end, r) = (refresh.clone(), end.clone(), r.clone());
        events::on(Event::Player, &col, move || {
            let p = player::state();
            if p.id == Some(r.id) && p.playing && p.position_ms >= end.get() {
                player::pause();
            }
            refresh();
        });
    }
    {
        let refresh = refresh.clone();
        events::on(Event::Recorder, &col, move || refresh());
    }
    let save: Rc<dyn Fn(Mode)> = {
        let (w, r, start, end, busy, refresh) = (win.clone(), r.clone(), start.clone(), end.clone(), busy.clone(), refresh.clone());
        Rc::new(move |mode: Mode| {
            if busy.replace(true) {
                return;
            }
            refresh();
            player::forget(r.id);
            let name = if mode == Mode::Trim { f("{name} (trimmed)", &[("name", &r.name)]) } else { f("{name} (cut)", &[("name", &r.name)]) };
            let (a, b, r2) = (start.get(), end.get(), r.clone());
            let (w, busy, refresh) = (w.clone(), busy.clone(), refresh.clone());
            crate::rt::spawn(move || recordings::edit(&r2, mode, a, b, &name), move |res| {
                busy.set(false);
                match res {
                    Some(n) => {
                        w.toast(t("Saved as a new recording"));
                        crate::ui::recordings::open_recording(n.id);
                        // This screen closes (only while it's still showing).
                        if w.nav().visible_page().and_then(|p| p.tag()).as_deref() == Some("edit") {
                            w.pop();
                        }
                    }
                    None => {
                        w.toast(t("Couldn't edit this recording. Nothing was changed."));
                        refresh();
                    }
                }
            });
        })
    };
    {
        let s = save.clone();
        keep.connect_clicked(move |_| s(Mode::Trim));
    }
    remove.connect_clicked(move |_| save(Mode::Cut));
    col
}

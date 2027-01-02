// SPDX-License-Identifier: GPL-3.0-only
//! The Recordings tab (RecordingsScreen.kt): every recording with its date, length and size,
//! search through names and transcripts, and a card that opens into a player with seeking,
//! speed, bookmarks, Share, Save a copy, Rename, Trim or cut, Delete and Transcribe.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::data::recordings::{self, Recording};
use crate::data::transcripts;
use crate::events::{self, Event};
use crate::i18n::{f, plural, t};
use crate::rec::{player, recorder};
use crate::stt::transcribe;
use crate::ui::widgets::*;
use crate::ui::window::Window;
use crate::util::{format_duration, size_text, when_text};

thread_local! {
    static OPEN: Cell<Option<i64>> = const { Cell::new(None) };
    static QUERY: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Opens [id]'s card (a recording that was just saved, or one a notification points to).
pub fn open_recording(id: i64) {
    OPEN.with(|o| o.set(Some(id)));
    events::emit(Event::Recordings);
}

/// A few words around the first match of [q] in [text].
pub fn snippet(text: &str, q: &str) -> String {
    let around = 32;
    let lower = text.to_lowercase();
    let Some(i) = lower.find(&q.to_lowercase()) else { return text.chars().take(around * 2).collect() };
    let chars: Vec<char> = text.chars().collect();
    let ci = lower[..i].chars().count();
    let start = ci.saturating_sub(around);
    let end = (ci + q.chars().count() + around).min(chars.len());
    let mut s: String = chars[start..end].iter().collect::<String>().trim().to_string();
    if start > 0 {
        s = format!("…{s}");
    }
    if end < chars.len() {
        s.push('…');
    }
    s
}

pub fn speed_text(s: f64) -> String {
    let v = format!("{s}");
    format!("{}×", v.trim_end_matches(".0"))
}

struct Card {
    play: gtk::Button,
    scale: Option<gtk::Scale>,
    /// A finger is on the slider: what plays doesn't pull the knob from under it.
    down: Rc<Cell<bool>>,
    time: Option<gtk::Label>,
    speed: Option<gtk::Button>,
    running: Option<(gtk::Label, gtk::ProgressBar)>,
    duration: i64,
}

type Cards = Rc<RefCell<HashMap<i64, Card>>>;

pub fn view(win: &Window) -> gtk::Widget {
    let col = column();
    let title_box = vbox(0);
    col.append(&title_box);
    let search = gtk::SearchEntry::builder().placeholder_text(t("Recordings and transcripts")).build();
    crate::ui::hint::fits(&search);
    crate::ui::widgets::said_as(&search, t("Recordings and transcripts"));
    search.update_property(&[gtk::accessible::Property::Label(t("Search recordings and transcripts"))]);
    search.set_text(&QUERY.with(|q| q.borrow().clone()));
    col.append(&search);
    let list = vbox(10);
    col.append(&list);
    let cards: Cards = Rc::new(RefCell::new(HashMap::new()));
    let shown_job: Rc<Cell<Option<i64>>> = Rc::new(Cell::new(None));
    let rebuild: Rc<dyn Fn()> = {
        let (w, title_box, search, list, cards, shown_job) = (win.clone(), title_box.clone(), search.clone(), list.clone(), cards.clone(), shown_job.clone());
        Rc::new(move || {
            let all = recordings::list();
            let q = QUERY.with(|q| q.borrow().trim().to_lowercase());
            let texts = transcripts::search();
            clear(&title_box);
            let total: i64 = all.iter().map(|r| r.duration_ms).sum();
            let label = (!all.is_empty()).then(|| format!("{} · {}", plural(all.len() as i64, "{n} recording", "{n} recordings", &[]), format_duration(total, false)));
            title_box.append(&crate::ui::home::tab_title(t("Recordings"), label.as_deref()));
            search.set_visible(all.len() > 4 || !q.is_empty());
            clear(&list);
            cards.borrow_mut().clear();
            let job = transcribe::job();
            shown_job.set(job.as_ref().map(|j| j.recording_id));
            if all.is_empty() && !recordings::loaded() {
                // Not read yet: the keyring can take its time, or asks for its password.
                list.append(&adw::Spinner::builder().width_request(32).height_request(32).halign(gtk::Align::Center).margin_top(48).build());
                return;
            }
            if all.is_empty() {
                list.append(&message_view("recorderctrl-graphic-eq-symbolic", t("No recordings yet"), Some(t("Recordings you make in the Record tab show up here.")), None));
                return;
            }
            let shown: Vec<&Recording> = all.iter().filter(|r| q.is_empty() || r.name.to_lowercase().contains(&q) || texts.get(&r.file).is_some_and(|x| x.to_lowercase().contains(&q))).collect();
            if shown.is_empty() {
                list.append(&message_view("system-search-symbolic", t("No recordings found"), None, None));
                return;
            }
            let open = OPEN.with(|o| o.get());
            for r in shown {
                let snip = if !q.is_empty() && !r.name.to_lowercase().contains(&q) { texts.get(&r.file).map(|x| snippet(x, &q)) } else { None };
                let (card, handles) = card(&w, r, open == Some(r.id), texts.contains_key(&r.file), snip, job.as_ref().filter(|j| j.recording_id == r.id));
                list.append(&card);
                cards.borrow_mut().insert(r.id, handles);
            }
            update_player(&cards);
        })
    };
    rebuild();
    {
        let rebuild = rebuild.clone();
        search.connect_search_changed(move |s| {
            let text: String = s.text().chars().take(80).collect();
            QUERY.with(|q| q.replace(text));
            rebuild();
        });
    }
    let rebuild = crate::ui::widgets::gently(rebuild);
    for e in [Event::Recordings, Event::Transcripts, Event::Recorder] {
        let rebuild = rebuild.clone();
        events::on(e, &list, move || rebuild());
    }
    {
        let (rebuild, cards, shown_job) = (rebuild.clone(), cards.clone(), shown_job.clone());
        events::on(Event::Transcribe, &list, move || {
            let job = transcribe::job();
            if job.as_ref().map(|j| j.recording_id) != shown_job.get() {
                rebuild();
                return;
            }
            if let Some(j) = job
                && let Some(c) = cards.borrow().get(&j.recording_id)
                    && let Some((l, p)) = &c.running {
                        set_running(l, p, j.progress);
                    }
        });
    }
    {
        let cards = cards.clone();
        events::on(Event::Player, &list, move || update_player(&cards));
    }
    let s = scrolled(&col);
    s.add_css_class("tab-content");
    s.upcast()
}

fn update_player(cards: &Cards) {
    let p = player::state();
    let can_play = !recorder::state().active();
    for (id, c) in cards.borrow().iter() {
        let playing = p.id == Some(*id) && p.playing;
        c.play.set_icon_name(if playing { "media-playback-pause-symbolic" } else { "media-playback-start-symbolic" });
        c.play.set_tooltip_text(Some(if playing { t("Pause") } else { t("Play") }));
        c.play.set_tooltip_text(Some(if playing { t("Pause") } else { t("Play") }));
        if playing {
            c.play.add_css_class("playing");
        } else {
            c.play.remove_css_class("playing");
        }
        c.play.set_sensitive(can_play);
        let pos = if p.id == Some(*id) { p.position_ms } else { 0 };
        if let Some(s) = &c.scale
            && !c.down.get()
            && s.widget_name() != "dragging" {
                s.set_value(pos as f64 / c.duration.max(1) as f64);
            }
        if let Some(l) = &c.time {
            l.set_label(&format!("{} / {}", format_duration(pos, false), format_duration(c.duration, false)));
        }
        if let Some(b) = &c.speed {
            b.set_label(&speed_text(p.speed));
        }
    }
}

pub fn set_running(l: &gtk::Label, p: &gtk::ProgressBar, progress: Option<f32>) {
    l.set_label(&match progress {
        None => t("Loading the model").to_string(),
        Some(x) => format!("{} · {}%", t("Transcribing"), (x * 100.0) as i32),
    });
    p.set_fraction(progress.unwrap_or(0.0) as f64);
}

/// "Transcribing 42%" with a bar and Cancel (RunningCard).
pub fn running_card(progress: Option<f32>) -> (gtk::Box, gtk::Label, gtk::ProgressBar) {
    let b = vbox(8);
    b.add_css_class("running-card");
    let row = hbox(8);
    let l = gtk::Label::builder().xalign(0.0).hexpand(true).css_classes(["mono-strong"]).build();
    row.append(&l);
    row.append(&chip(t("Cancel"), transcribe::cancel));
    b.append(&row);
    let p = progress_bar(0.0);
    b.append(&p);
    set_running(&l, &p, progress);
    (b, l, p)
}

fn card(win: &Window, r: &Recording, expanded: bool, has_transcript: bool, snip: Option<String>, running: Option<&transcribe::Job>) -> (gtk::Box, Card) {
    let can_play = !recorder::state().active();
    let b = vbox(10);
    b.add_css_class("rec-card");
    if expanded {
        b.add_css_class("expanded");
    }
    let top = hbox(12);
    let play = gtk::Button::builder().icon_name("media-playback-start-symbolic").tooltip_text(t("Play")).css_classes(["play-tile"]).valign(gtk::Align::Center).build();
    {
        let r = r.clone();
        play.connect_clicked(move |_| {
            OPEN.with(|o| o.set(Some(r.id)));
            let was = player::state().id;
            player::toggle(&r);
            if was != Some(r.id) {
                events::emit(Event::Recordings);
            }
        });
    }
    top.append(&play);
    let text = vbox(2);
    text.set_hexpand(true);
    let name = gtk::Label::builder().label(&r.name).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["heading"]).build();
    text.append(&name);
    // Easter egg: a recording of exactly 4:20 or 13:37 gets a wink.
    let wink = if r.duration_ms / 1000 == 260 || r.duration_ms / 1000 == 817 { " 😉" } else { "" };
    let meta = format!("{} · {}{wink} · {}", when_text(r.created_at), format_duration(r.duration_ms, false), size_text(r.size_bytes));
    text.append(&gtk::Label::builder().label(&meta).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["mono", "dim-label"]).build());
    top.append(&text);
    if has_transcript {
        let i = icon("recorderctrl-subtitles-symbolic", 18, &["dim-label"]);
        i.set_tooltip_text(Some(t("Transcript")));
        top.append(&i);
    }
    b.append(&top);
    let click = gtk::GestureClick::new();
    {
        let id = r.id;
        click.connect_released(move |g, _, _, _| {
            g.set_state(gtk::EventSequenceState::Claimed);
            let now = OPEN.with(|o| o.get());
            OPEN.with(|o| o.set(if now == Some(id) { None } else { Some(id) }));
            events::emit(Event::Recordings);
        });
    }
    text.add_controller(click);
    if let Some(s) = snip {
        let l = label(&f("In the transcript: {text}", &[("text", &s)]), &["dim-label", "caption"]);
        l.set_lines(2);
        l.set_ellipsize(gtk::pango::EllipsizeMode::End);
        b.append(&l);
    }
    let mut handles = Card { play: play.clone(), scale: None, down: Rc::default(), time: None, speed: None, running: None, duration: r.duration_ms.max(1) };
    if let Some(j) = running {
        let (rc, l, p) = running_card(j.progress);
        b.append(&rc);
        handles.running = Some((l, p));
    }
    if expanded {
        let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.001);
        scale.set_draw_value(false);
        scale.add_css_class("ctrl-scale");
        {
            let r2 = r.clone();
            scale.connect_change_value(move |s, _, _| {
                // (Nothing is loaded to move in yet: the knob stays at the beginning.)
                if player::state().id != Some(r2.id) {
                    return glib::Propagation::Stop;
                }
                s.set_widget_name("dragging");
                let s2 = s.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(300), move || s2.set_widget_name(""));
                glib::Propagation::Proceed
            });
        }
        {
            let r2 = r.clone();
            handles.down = crate::ui::slider::sends(&scale, move |v| player::seek((v * r2.duration_ms as f64) as i64));
        }
        b.append(&scale);
        let row = hbox(8);
        let time = gtk::Label::builder().xalign(0.0).hexpand(true).css_classes(["mono", "dim-label"]).build();
        row.append(&time);
        let speed = chip(&speed_text(player::state().speed), || {
            let cur = player::state().speed;
            let i = player::SPEEDS.iter().position(|s| (s - cur).abs() < 0.01).unwrap_or(0);
            player::set_speed(player::SPEEDS[(i + 1) % player::SPEEDS.len()]);
        });
        row.append(&speed);
        b.append(&row);
        if !r.bookmarks.is_empty() {
            // Bookmarks set while recording: tap one to play from there.
            let marks = hbox(6);
            let bi = icon("user-bookmarks-symbolic", 18, &["dim-label"]);
            bi.set_tooltip_text(Some(t("Bookmarks")));
            marks.append(&bi);
            for ms in &r.bookmarks {
                let (r2, ms) = (r.clone(), *ms);
                let c = chip(&format_duration(ms, false), move || {
                    if !recorder::state().active() {
                        OPEN.with(|o| o.set(Some(r2.id)));
                        player::play_from(&r2, ms);
                    }
                });
                c.set_sensitive(can_play);
                marks.append(&c);
            }
            let sc = gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).child(&marks).build();
            b.append(&sc);
        }
        let actions = hbox(8);
        {
            let (w, r2) = (win.clone(), r.clone());
            actions.append(&square_button("folder-publicshare-symbolic", t("Share"), move || share(&w, &r2)));
        }
        {
            let (w, r2) = (win.clone(), r.clone());
            actions.append(&square_button("document-save-symbolic", t("Save a copy to Recordings"), move || {
                let w = w.clone();
                let r3 = r2.clone();
                crate::rt::spawn(move || recordings::export_copy(&r3), move |p| w.toast(if p.is_some() { t("Saved to Recordings/RecorderCtrl") } else { t("Couldn't save a copy") }));
            }));
        }
        {
            let (w, r2) = (win.clone(), r.clone());
            actions.append(&square_button("document-edit-symbolic", t("Rename"), move || {
                let id = r2.id;
                text_input_dialog(w.widget(), t("Rename"), t("Name"), t("Save"), &r2.name, move |name| {
                    if !name.trim().is_empty() {
                        std::thread::spawn(move || recordings::rename(id, &name));
                    }
                });
            }));
        }
        {
            let (w, r2) = (win.clone(), r.clone());
            let cut = square_button("edit-cut-symbolic", t("Trim or cut"), move || {
                if !recorder::state().active() {
                    w.push(&crate::ui::edit::page(&w, r2.id));
                }
            });
            cut.set_sensitive(can_play);
            actions.append(&cut);
        }
        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        actions.append(&spacer);
        {
            let (w, r2) = (win.clone(), r.clone());
            let del = square_button("user-trash-symbolic", t("Delete"), move || delete(&w, &r2));
            del.add_css_class("danger-icon");
            actions.append(&del);
        }
        b.append(&actions);
        if running.is_none() {
            let (w, r2) = (win.clone(), r.clone());
            let btn = wide_button("recorderctrl-subtitles-symbolic", if has_transcript { t("Transcript") } else { t("Transcribe") }, false, move || {
                if has_transcript {
                    w.push(&crate::ui::transcript::page(&w, r2.id));
                } else {
                    crate::ui::transcript::start_transcribe(&w, &r2);
                }
            });
            b.append(&btn);
        }
        handles.scale = Some(scale);
        handles.time = Some(time);
        handles.speed = Some(speed);
    }
    (b, handles)
}

/// Android's share sheet: the "Open with" app chooser, with a copy named after the recording.
pub fn share(win: &Window, r: &Recording) {
    let (w, r) = (win.clone(), r.clone());
    crate::rt::spawn(
        move || recordings::share_copy(&r),
        move |p| {
            let Some(p) = p else {
                w.toast(t("No app on this phone can open that"));
                return;
            };
            crate::data::lock::expect_return();
            let l = gtk::FileLauncher::new(Some(&gio::File::for_path(&p)));
            l.set_always_ask(true);
            let w2 = w.clone();
            l.launch(Some(w.widget()), gio::Cancellable::NONE, move |res| {
                if res.is_err() {
                    w2.toast(t("No app on this phone can open that"));
                }
            });
        },
    );
}

/// Runs [delete] on a thread of its own, and says so when it (partly) failed.
pub fn not_deleted(win: &Window, delete: impl FnOnce() -> bool + Send + 'static) {
    let w = win.clone();
    glib::spawn_future_local(async move {
        if !gio::spawn_blocking(delete).await.unwrap_or(false) {
            w.toast(t("Couldn't delete everything. Is this phone's storage full or read-only?"));
        }
    });
}

pub fn delete(win: &Window, r: &Recording) {
    let (w, r) = (win.clone(), r.clone());
    confirm(win.widget(), t("Delete this recording?"), &f("\"{name}\" is deleted from RecorderCtrl. Copies you saved or shared are not affected.", &[("name", &r.name)]), t("Delete"), true, move || {
        player::forget(r.id);
        if transcribe::job().is_some_and(|j| j.recording_id == r.id) {
            transcribe::cancel();
        }
        let r = r.clone();
        not_deleted(&w, move || recordings::delete(&r) && transcripts::delete(&r.file));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippets() {
        let text = "The quick brown fox jumps over the lazy dog and then runs away into the forest for good";
        let s = snippet(text, "LAZY");
        assert!(s.contains("lazy dog"));
        assert!(s.starts_with('…'));
        assert_eq!(speed_text(1.0), "1×");
        assert_eq!(speed_text(1.25), "1.25×");
    }
}

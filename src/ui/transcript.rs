// SPDX-License-Identifier: GPL-3.0-only
//! A recording's transcript (TranscriptScreen.kt, Transcription.kt): a player at the top, then
//! every line with its time. Tapping a line plays from there; the line being played is
//! highlighted and followed. Export saves it as .txt or .srt. Also the Transcribe dialog.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::data::recordings::{self, Recording};
use crate::data::transcripts::{self, Transcript};
use crate::events::{self, Event};
use crate::i18n::{f, t};
use crate::rec::{player, recorder};
use crate::stt::{models, transcribe, whisper};
use crate::ui::widgets::*;
use crate::stt::whisper::Segment;
use crate::ui::window::Window;
use crate::util::{format_duration, language_name, language_options};

/// "Base · Multilingual · q5_1".
pub fn model_label(m: &models::ModelInfo) -> String {
    let size = match m.header.size() {
        models::ModelSize::Tiny => t("Tiny"),
        models::ModelSize::Base => t("Base"),
        models::ModelSize::Small => t("Small"),
        models::ModelSize::Medium => t("Medium"),
        models::ModelSize::Large => t("Large"),
        models::ModelSize::Turbo => t("Large turbo"),
        models::ModelSize::Other => t("Whisper"),
    };
    let lang = if m.header.multilingual() { t("Multilingual") } else { t("English only") };
    format!("{size} · {lang} · {}", m.header.format())
}

/// Opens the Transcribe dialog, or says why it can't (busy, no model).
pub fn start_transcribe(win: &Window, r: &Recording) {
    if transcribe::job().is_some() {
        win.toast(t("Another recording is being transcribed. Wait for it to finish or cancel it."));
    } else if !whisper::supported() {
        win.toast(t("This phone's processor can't run speech to text."));
    } else if models::model().is_none() {
        win.toast(t("Import a speech-to-text model first: tap your profile picture, then Settings, Speech to text."));
    } else {
        transcribe_dialog(win, r);
    }
}

/// Asks before transcribing [r]: which model runs, and the language.
pub fn transcribe_dialog(win: &Window, r: &Recording) {
    let Some(m) = models::model() else { return };
    let multilingual = m.header.multilingual();
    let language = Rc::new(RefCell::new(crate::data::settings::load().transcribe_language));
    let d = adw::AlertDialog::new(Some(t("Transcribe this recording?")), Some(&f("Speech to text runs on this phone with {model}; nothing is uploaded. It can take a while for long recordings. It keeps going with the screen off, and you can cancel it in the notification.", &[("model", &model_label(&m))])));
    if multilingual {
        let lb = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).build();
        let row = adw::ActionRow::builder().title(t("Language")).subtitle(language_name(&language.borrow())).activatable(true).build();
        row.add_prefix(&gtk::Image::from_icon_name("preferences-desktop-locale-symbolic"));
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        {
            let (language, row2, w) = (language.clone(), row.clone(), win.clone());
            row.connect_activated(move |_| {
                let (language, row2) = (language.clone(), row2.clone());
                let cur = language.borrow().clone();
                choice_sheet(w.widget(), t("Language"), language_options(), Some(cur), move |code: String| {
                    row2.set_subtitle(&language_name(&code));
                    language.replace(code);
                });
            });
        }
        lb.append(&row);
        d.set_extra_child(Some(&lb));
    }
    // Corrections made by hand are lost when the transcript is made again: said here, in red.
    let warned = d.downgrade();
    let file = r.file.clone();
    crate::rt::spawn(move || transcripts::get(&file).is_some_and(|t| t.edited), move |edited| {
        if let Some(d) = warned.upgrade().filter(|_| edited) {
            d.set_body(&format!("{}\n\n{}", t("You corrected lines of this transcript. Transcribing again replaces them."), d.body()));
            d.set_response_appearance("ok", adw::ResponseAppearance::Destructive);
            d.set_default_response(Some("cancel"));
        }
    });
    d.add_responses(&[("cancel", t("Cancel")), ("ok", t("Transcribe"))]);
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    d.set_default_response(Some("ok"));
    d.set_close_response("cancel");
    let (r, w) = (r.clone(), win.clone());
    d.connect_response(None, move |_, resp| {
        if resp != "ok" {
            return;
        }
        let lang = language.borrow().clone();
        if lang != crate::data::settings::load().transcribe_language {
            crate::data::settings::update(|s| s.transcribe_language = lang.clone());
            events::emit(Event::Settings);
        }
        if !transcribe::start(&r, if multilingual { &lang } else { "en" }, false) {
            w.toast(t("Transcription failed."));
        }
    });
    d.present(Some(win.widget()));
    auto_respond(&d);
}

/// The player bar at the top of the transcript.
fn player_bar(r: &Recording) -> gtk::Box {
    let row = hbox(12);
    row.add_css_class("player-bar");
    let play = gtk::Button::builder().icon_name("media-playback-start-symbolic").tooltip_text(t("Play")).css_classes(["play-tile"]).valign(gtk::Align::Center).build();
    {
        let r = r.clone();
        play.connect_clicked(move |_| player::toggle(&r));
    }
    row.append(&play);
    let col = vbox(0);
    col.set_hexpand(true);
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.001);
    scale.set_draw_value(false);
    scale.add_css_class("ctrl-scale");
    {
        let r2 = r.clone();
        scale.connect_change_value(move |s, _, v| {
            s.set_widget_name("dragging");
            if !recorder::state().active() {
                player::play_from(&r2, (v.clamp(0.0, 1.0) * r2.duration_ms as f64) as i64);
            }
            let s2 = s.clone();
            glib::timeout_add_local_once(std::time::Duration::from_millis(300), move || s2.set_widget_name(""));
            glib::Propagation::Proceed
        });
    }
    col.append(&scale);
    let time = gtk::Label::builder().xalign(0.0).css_classes(["mono", "dim-label"]).build();
    col.append(&time);
    row.append(&col);
    let update = {
        let (r, play, scale, time) = (r.clone(), play.clone(), scale.clone(), time.clone());
        move || {
            let p = player::state();
            let mine = p.id == Some(r.id);
            let playing = mine && p.playing;
            play.set_icon_name(if playing { "media-playback-pause-symbolic" } else { "media-playback-start-symbolic" });
            play.set_tooltip_text(Some(if playing { t("Pause") } else { t("Play") }));
            play.set_tooltip_text(Some(if playing { t("Pause") } else { t("Play") }));
            if playing {
                play.add_css_class("playing");
            } else {
                play.remove_css_class("playing");
            }
            play.set_sensitive(!recorder::state().active());
            let pos = if mine { p.position_ms } else { 0 };
            if scale.widget_name() != "dragging" {
                scale.set_value(pos as f64 / r.duration_ms.max(1) as f64);
            }
            time.set_label(&format!("{} / {}", format_duration(pos, false), format_duration(r.duration_ms, false)));
        }
    };
    update();
    let u2 = update.clone();
    events::on(Event::Player, &row, update);
    events::on(Event::Recorder, &row, u2);
    row
}

/// Corrects one line: its text, with a button to hear it.
fn line_dialog(win: &Window, r: &Recording, index: usize, line: &Segment) {
    let view = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).accepts_tab(false).top_margin(12).bottom_margin(12).left_margin(14).right_margin(14).build();
    view.buffer().set_text(line.text.trim());
    view.update_property(&[gtk::accessible::Property::Label(t("Text of this line"))]);
    let frame = gtk::ScrolledWindow::builder().child(&view).min_content_height(120).max_content_height(260).propagate_natural_height(true).css_classes(["card"]).overflow(gtk::Overflow::Hidden).hscrollbar_policy(gtk::PolicyType::Never).build();
    crate::ui::widgets::follows_width(&view);
    let col = vbox(10);
    let head = hbox(10);
    let (r2, ms) = (r.clone(), line.start_ms);
    let play = gtk::Button::builder().icon_name("media-playback-start-symbolic").tooltip_text(t("Play this line")).css_classes(["square-button"]).valign(gtk::Align::Center).build();
    play.update_property(&[gtk::accessible::Property::Label(t("Play this line"))]);
    play.set_sensitive(!recorder::state().active());
    play.connect_clicked(move |_| player::play_from(&r2, ms));
    head.append(&play);
    let time = label(&format!("{} – {}", format_duration(line.start_ms, false), format_duration(line.end_ms, false)), &["mono", "dim-label"]);
    time.set_valign(gtk::Align::Center);
    time.set_wrap(false);
    time.set_hexpand(true);
    head.append(&time);
    col.append(&head);
    col.append(&frame);
    col.append(&label(t("The time of the line stays. Leave it empty to remove the line."), &["dim-label", "caption"]));
    let d = adw::AlertDialog::new(Some(t("Correct this line")), None);
    d.set_extra_child(Some(&col));
    d.add_responses(&[("cancel", t("Cancel")), ("ok", t("Save"))]);
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    d.set_close_response("cancel");
    let (w, file, old) = (win.clone(), r.file.clone(), line.clone());
    d.connect_response(None, move |_, resp| {
        if resp != "ok" {
            return;
        }
        let b = view.buffer();
        let text = b.text(&b.start_iter(), &b.end_iter(), false).to_string();
        if transcripts::clean(&text) == transcripts::clean(&old.text) {
            return;
        }
        let (w, file, old) = (w.clone(), file.clone(), old.clone());
        crate::rt::spawn(move || transcripts::correct(&file, index, &old, &text), move |ok| {
            if !ok {
                w.toast(t("Couldn't save the correction. Nothing was changed."));
            }
        });
    });
    d.present(Some(win.widget()));
}

fn save_file(win: &Window, name: &str, text: String) {
    crate::data::lock::expect_return();
    let d = gtk::FileDialog::builder().initial_name(name).modal(true).build();
    let w = win.clone();
    d.save(Some(win.widget()), gio::Cancellable::NONE, move |res| {
        let Ok(file) = res else { return };
        let ok = file.path().is_some_and(|p| crate::data::save_as::write(&p, text.as_bytes()).is_ok());
        w.toast(if ok { t("Saved") } else { t("Couldn't save the file") });
    });
}

pub fn page(win: &Window, id: i64) -> adw::NavigationPage {
    let tv = adw::ToolbarView::new();
    let title = recordings::get(id).map(|r| r.name).unwrap_or_else(|| t("Transcript").to_string());
    let header = BackBar::new(&title, None);
    tv.add_top_bar(&header.hb);
    let content = vbox(0);
    tv.set_content(Some(&content));
    let page = adw::NavigationPage::builder().title(&title).child(&tv).build();
    let export = gtk::Button::builder().icon_name("document-send-symbolic").tooltip_text(t("Export")).css_classes(["square-button"]).valign(gtk::Align::Center).visible(false).build();
    header.pack_end(&export);
    // Correcting: a tap on a line then opens its text instead of playing it.
    let editing = Rc::new(Cell::new(false));
    let edit = gtk::Button::builder().icon_name("document-edit-symbolic").tooltip_text(t("Correct the text")).css_classes(["square-button"]).valign(gtk::Align::Center).visible(false).build();
    header.pack_end(&edit);
    let hint = label("", &["dim-label", "caption"]);
    let show_editing: Rc<dyn Fn()> = {
        let (editing, edit, hint) = (editing.clone(), edit.clone(), hint.clone());
        Rc::new(move || {
            let on = editing.get();
            let tip = if on { t("Done") } else { t("Correct the text") };
            edit.set_icon_name(if on { "object-select-symbolic" } else { "document-edit-symbolic" });
            edit.set_tooltip_text(Some(tip));
            edit.update_property(&[gtk::accessible::Property::Label(tip)]);
            hint.set_label(if on { t("Tap a line to correct it.") } else { t("Tap a line to play from there.") });
        })
    };
    show_editing();
    {
        let (editing, show_editing) = (editing.clone(), show_editing.clone());
        edit.connect_clicked(move |_| {
            editing.set(!editing.get());
            show_editing();
        });
    }
    let current: Rc<RefCell<Option<Transcript>>> = Rc::new(RefCell::new(None));
    {
        let (w, current) = (win.clone(), current.clone());
        export.connect_clicked(move |_| {
            let Some(r) = recordings::get(id) else { return };
            let segs = current.borrow().as_ref().map(|t| t.segments.clone()).unwrap_or_default();
            let base = crate::data::paths::safe_name(&r.name);
            let (w1, w2, w3, w4, w5) = (w.clone(), w.clone(), w.clone(), w.clone(), w.clone());
            let (s1, s2, s3) = (segs.clone(), segs.clone(), segs);
            let (b1, b2) = (base.clone(), base);
            let r4 = r.clone();
            let r5 = r.clone();
            action_sheet(w.widget(), &r.name, None, vec![
                SheetAction::new(t("Save as text (.txt)"), "text-x-generic-symbolic", move || save_file(&w1, &format!("{b1}.txt"), transcripts::to_txt(&s1))),
                SheetAction::new(t("Save as subtitles (.srt)"), "recorderctrl-subtitles-symbolic", move || save_file(&w2, &format!("{b2}.srt"), transcripts::to_srt(&s2))),
                SheetAction::new(t("Share the text"), "edit-copy-symbolic", move || {
                    copy(&transcripts::to_txt(&s3));
                    w3.toast(t("Copied to the clipboard"));
                }),
                SheetAction::new(t("Transcribe again"), "view-refresh-symbolic", move || start_transcribe(&w4, &r4)),
                SheetAction::danger(t("Delete the transcript"), "user-trash-symbolic", move || {
                    let (w6, file) = (w5.clone(), r5.file.clone());
                    confirm(w5.widget(), t("Delete this transcript?"), &f("The transcript of \"{name}\" is deleted. The recording stays.", &[("name", &r5.name)]), t("Delete"), true, move || {
                        let file = file.clone();
                        crate::ui::recordings::not_deleted(&w6, move || transcripts::delete(&file));
                        w6.pop();
                    });
                }),
            ]);
        });
    }
    let body = vbox(0);
    body.set_vexpand(true);
    let running_box = vbox(0);
    // Each line shown: its text on the screen and its row.
    let lines_state: Rc<RefCell<Vec<(Rc<RefCell<Segment>>, gtk::Label, gtk::Box)>>> = Rc::new(RefCell::new(vec![]));
    let scroller: Rc<RefCell<Option<gtk::ScrolledWindow>>> = Rc::new(RefCell::new(None));
    let Some(r0) = recordings::get(id) else {
        content.append(&message_view("recorderctrl-subtitles-off-symbolic", t("This recording has no transcript yet."), None, None));
        return page;
    };
    content.append(&player_bar(&r0));
    content.append(&running_box);
    content.append(&body);
    let shown_job: Rc<Cell<bool>> = Rc::new(Cell::new(false));
    let load: Rc<dyn Fn()> = {
        let (w, body, current, export, lines_state, scroller, running_box) = (win.clone(), body.clone(), current.clone(), export.clone(), lines_state.clone(), scroller.clone(), running_box.clone());
        let shown_job = shown_job.clone();
        let (edit, editing, hint) = (edit.clone(), editing.clone(), hint.clone());
        Rc::new(move || {
            let Some(r) = recordings::get(id) else { return };
            let (edit, editing, hint) = (edit.clone(), editing.clone(), hint.clone());
            let (w, body, current, export, lines_state, scroller, running_box) = (w.clone(), body.clone(), current.clone(), export.clone(), lines_state.clone(), scroller.clone(), running_box.clone());
            let shown_job = shown_job.clone();
            let file = r.file.clone();
            crate::rt::spawn(move || transcripts::get(&file), move |tr| {
                let running = transcribe::running_for(id);
                edit.set_visible(running.is_none() && tr.as_ref().is_some_and(|t| !t.segments.is_empty()));
                // The same lines, one corrected: only its text changes, the page stays where it is.
                if let Some(tr) = &tr {
                    let lines = lines_state.borrow();
                    if running.is_none() && !shown_job.get() && !lines.is_empty() && lines.len() == tr.segments.len() && lines.iter().zip(&tr.segments).all(|((s, _, _), n)| (s.borrow().start_ms, s.borrow().end_ms) == (n.start_ms, n.end_ms)) {
                        for ((s, l, _), n) in lines.iter().zip(&tr.segments) {
                            l.set_label(&n.text);
                            s.replace(n.clone());
                        }
                        current.replace(Some(tr.clone()));
                        return;
                    }
                }
                // A line was removed: the lines are built again, at the same place.
                let place = scroller.take().map(|sc| sc.vadjustment().value()).filter(|_| editing.get());
                shown_job.set(running.is_some());
                clear(&running_box);
                if let Some(j) = &running {
                    let (rc, _, _) = crate::ui::recordings::running_card(j.progress);
                    rc.set_margin_start(12);
                    rc.set_margin_end(12);
                    rc.set_margin_top(6);
                    running_box.append(&rc);
                }
                clear(&body);
                lines_state.borrow_mut().clear();
                export.set_visible(tr.is_some());
                current.replace(tr.clone());
                let unreadable = transcripts::unreadable().contains(&r.file);
                match tr {
                    None if running.is_none() && unreadable => {
                        body.append(&message_view("recorderctrl-subtitles-off-symbolic", t("Can't open this transcript"), Some(t("This transcript is stored encrypted on this phone, and the key that opens it is missing from the phone's secure storage or no longer matches. Nothing has been deleted. Try again first; restarting the phone can help too. You can also make a new transcript with Transcribe in the Recordings list: the one that can't be opened is then kept aside, not deleted.")), Some((t("Try again"), Box::new(|| {
                            std::thread::spawn(transcripts::retry);
                        })))));
                    }
                    None if running.is_none() => {
                        let (w2, r2) = (w.clone(), r.clone());
                        body.append(&message_view("recorderctrl-subtitles-symbolic", t("This recording has no transcript yet."), None, Some((t("Transcribe"), Box::new(move || start_transcribe(&w2, &r2))))));
                    }
                    None => {}
                    Some(tr) if tr.segments.is_empty() => {
                        body.append(&message_view("recorderctrl-subtitles-off-symbolic", t("No speech found"), Some(t("Whisper didn't find any words in this recording.")), None));
                    }
                    Some(tr) => {
                        let col = vbox(0);
                        let head = vbox(4);
                        head.set_margin_start(16);
                        head.set_margin_end(16);
                        head.set_margin_top(8);
                        head.set_margin_bottom(8);
                        let mut meta = vec![];
                        if !tr.language.is_empty() {
                            meta.push(f("Language: {language}", &[("language", &language_name(&tr.language))]));
                        }
                        if !tr.model.is_empty() {
                            meta.push(tr.model.clone());
                        }
                        if !meta.is_empty() {
                            head.append(&ctrl_label(&meta.join(" · ")));
                        }
                        if hint.parent().is_some() {
                            hint.unparent();
                        }
                        head.append(&hint);
                        col.append(&head);
                        for (i, s) in tr.segments.iter().enumerate() {
                            let line = hbox(10);
                            line.add_css_class("line");
                            let tl = gtk::Label::builder().label(format_duration(s.start_ms, false)).xalign(0.0).width_chars(6).valign(gtk::Align::Start).css_classes(["mono", "dim-label", "line-time"]).build();
                            line.append(&tl);
                            let text = label(&s.text, &["line-text"]);
                            text.set_hexpand(true);
                            line.append(&text);
                            let click = gtk::GestureClick::new();
                            let segment = Rc::new(RefCell::new(s.clone()));
                            let (r2, w2, seg2, editing) = (r.clone(), w.clone(), segment.clone(), editing.clone());
                            click.connect_released(move |_, _, _, _| {
                                if editing.get() {
                                    line_dialog(&w2, &r2, i, &seg2.borrow());
                                } else if !recorder::state().active() {
                                    player::play_from(&r2, seg2.borrow().start_ms);
                                }
                            });
                            line.add_controller(click);
                            col.append(&line);
                            lines_state.borrow_mut().push((segment, text, line));
                        }
                        let bottom = gtk::Box::new(gtk::Orientation::Vertical, 0);
                        bottom.set_size_request(-1, 24);
                        col.append(&bottom);
                        let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&adw::Clamp::builder().maximum_size(720).child(&col).build()).build();
                        body.append(&sc);
                        if let Some(at) = place {
                            // Before the lines have their height: the list keeps a place it already has.
                            sc.vadjustment().configure(at, 0.0, at + 100_000.0, 1.0, 1.0, 1.0);
                        }
                        scroller.replace(Some(sc));
                    }
                }
            });
        })
    };
    load();
    let load: Rc<dyn Fn()> = crate::ui::widgets::gently(load);
    for e in [Event::Transcripts, Event::Recordings] {
        let load = load.clone();
        events::on(e, &content, move || load());
    }
    {
        let (load, running_box, shown_job) = (load.clone(), running_box.clone(), shown_job.clone());
        events::on(Event::Transcribe, &content, move || {
            let j = transcribe::running_for(id);
            if j.is_some() != shown_job.get() {
                load();
            } else if let Some(j) = j
                && let Some(rc) = running_box.first_child() {
                    let rc = rc.downcast::<gtk::Box>().unwrap();
                    if let (Some(row), Some(bar)) = (rc.first_child(), rc.last_child())
                        && let (Some(l), Ok(p)) = (row.first_child().and_then(|x| x.downcast::<gtk::Label>().ok()), bar.downcast::<gtk::ProgressBar>()) {
                            crate::ui::recordings::set_running(&l, &p, j.progress);
                        }
                }
        });
    }
    {
        // The line being played is highlighted, and followed while it plays.
        let active: Rc<Cell<i32>> = Rc::new(Cell::new(-1));
        let (lines_state, scroller) = (lines_state.clone(), scroller.clone());
        events::on(Event::Player, &content, move || {
            let p = player::state();
            let lines = lines_state.borrow();
            let idx = if p.id == Some(id) { lines.iter().rposition(|(s, _, _)| s.borrow().start_ms <= p.position_ms).map(|i| i as i32).unwrap_or(-1) } else { -1 };
            let old = active.replace(idx);
            if old == idx {
                return;
            }
            if old >= 0
                && let Some((_, _, l)) = lines.get(old as usize) {
                    l.remove_css_class("current");
                }
            if idx >= 0
                && let Some((_, _, l)) = lines.get(idx as usize) {
                    l.add_css_class("current");
                    if p.playing
                        && let Some(sc) = scroller.borrow().as_ref() {
                            let adj = sc.vadjustment();
                            if let Some(pt) = l.compute_point(sc, &gtk::graphene::Point::new(0.0, 0.0)) {
                                let (y, h, page) = (pt.y() as f64, l.height() as f64, adj.page_size());
                                if y < 0.0 || y + h > page {
                                    adj.set_value((adj.value() + y - page * 0.3).max(0.0));
                                }
                            }
                        }
                }
        });
    }
    page
}

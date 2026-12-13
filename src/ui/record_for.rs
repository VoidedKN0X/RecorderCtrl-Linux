// SPDX-License-Identifier: GPL-3.0-only
//! "Record for an app" (RecordActivity.kt, Android's RECORD_SOUND): `recorderctrl --record-for
//! FILE` shows the Record panel; the recording is written to FILE (or into FILE when it's a
//! folder) for the program that asked, which gets its path on its standard output when it's
//! saved. The recording is also kept in RecorderCtrl. Cancel ends with exit status 1.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::data::recordings::Recording;
use crate::i18n::t;
use crate::rec::recorder;
use crate::ui::widgets::*;
use crate::ui::window::Window;

#[derive(Clone, Debug)]
pub struct Request {
    pub target: PathBuf,
    pub cl: Option<gio::ApplicationCommandLine>,
}

fn reply(cl: &Option<gio::ApplicationCommandLine>, text: Option<&str>, code: i32) {
    if let Some(cl) = cl {
        if let Some(t) = text {
            cl.print_literal(&format!("{t}\n"));
        }
        cl.set_exit_code(glib::ExitCode::from(code as u8));
        cl.done();
        // Started just for this: RecorderCtrl closes again, so the program that asked carries on.
        if !cl.is_remote() {
            glib::idle_add_local_once(|| {
                if let Some(w) = Window::current() {
                    w.widget().close();
                }
            });
        }
    }
}

/// Where the recording goes: FILE as given, or a file named after it inside FILE (a folder).
fn destination(target: &std::path::Path, r: &Recording) -> PathBuf {
    if target.is_dir() || target.to_string_lossy().ends_with('/') {
        let _ = std::fs::create_dir_all(target);
        crate::data::paths::unique(target, &crate::data::paths::safe_name(&r.name), r.ext())
    } else {
        target.to_path_buf()
    }
}

pub fn open(win: &Window, req: Request) {
    // A recording that was already running isn't this screen's to throw away or hand over.
    let foreign = recorder::state().part.clone().filter(|_| recorder::state().active());
    let req = Rc::new(RefCell::new(Some(req)));
    let page_cell: Rc<RefCell<Option<adw::NavigationPage>>> = Rc::new(RefCell::new(None));
    let close = {
        let (w, pc) = (win.clone(), page_cell.clone());
        move || {
            if let Some(p) = pc.borrow().as_ref() {
                if w.nav().visible_page().as_ref() == Some(p) {
                    w.nav().pop();
                } else {
                    w.nav().remove(p);
                }
            }
        }
    };
    let cancel: Rc<dyn Fn()> = {
        let (req, foreign, close) = (req.clone(), foreign.clone(), close.clone());
        Rc::new(move || {
            let s = recorder::state();
            if s.active() && s.part.is_some() && s.part != foreign {
                recorder::finish(false);
            }
            if let Some(r) = req.borrow_mut().take() {
                reply(&r.cl, None, 1);
            }
            close();
        })
    };
    let done: Rc<dyn Fn(Recording)> = {
        let (req, foreign, close, w) = (req.clone(), foreign.clone(), close.clone(), win.clone());
        Rc::new(move |r: Recording| {
            let Some(rq) = req.borrow_mut().take() else { return };
            // The recording that was already running was saved in RecorderCtrl; it isn't handed over.
            if foreign.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().trim_end_matches(".part").to_string()) == Some(r.file.clone()) {
                reply(&rq.cl, None, 1);
                close();
                return;
            }
            let dst = destination(&rq.target, &r);
            match std::fs::copy(r.path(), &dst) {
                Ok(_) => reply(&rq.cl, Some(&dst.to_string_lossy()), 0),
                Err(_) => {
                    w.toast(t("Couldn't save a copy"));
                    reply(&rq.cl, None, 1);
                }
            }
            close();
        })
    };
    let col = column();
    col.append(&crate::ui::home::tab_title(t("Record for an app"), None));
    col.append(&crate::ui::record::panel(win, true, done));
    let tv = adw::ToolbarView::new();
    let c2 = cancel.clone();
    let header = crate::ui::home::tab_bar(win, Some(square_button("window-close-symbolic", t("Cancel"), move || c2()).upcast()), false);
    tv.add_top_bar(&header);
    tv.set_content(Some(&scrolled(&col)));
    let page = adw::NavigationPage::builder().title(t("Record for an app")).tag("record-for").child(&tv).can_pop(false).build();
    {
        // Left some other way (the window closed): the program that asked gets "cancelled".
        let (cancel_d, req_d) = (cancel.clone(), req.clone());
        let (cancel, w, req) = (cancel.clone(), win.clone(), req.clone());
        page.connect_hidden(move |p| {
            if req.borrow().is_some() && w.nav().find_page("record-for").as_ref() != Some(p) {
                cancel();
            }
        });
        let (cancel, req) = (cancel_d, req_d);
        page.connect_destroy(move |_| {
            if req.borrow().is_some() {
                cancel();
            }
        });
    }
    page_cell.replace(Some(page.clone()));
    win.push(&page);
}

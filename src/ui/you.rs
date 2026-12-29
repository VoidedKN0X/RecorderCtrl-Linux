// SPDX-License-Identifier: GPL-3.0-only
//! You (YouScreen.kt), opened from the profile picture on every tab. RecorderCtrl has no
//! accounts, so the card at the top is this phone. Then Settings, and the About section every
//! Ctrl app ends with.

use adw::prelude::*;

use crate::i18n::{f, t};
use crate::ui::widgets::*;
use crate::ui::window::Window;

const SPONSOR_URL: &str = "https://github.com/sponsors/VoidedKN0X";
const REPO_URL: &str = "https://github.com/VoidedKN0X/RecorderCtrl-Linux";
const ISSUES_URL: &str = "https://github.com/VoidedKN0X/RecorderCtrl-Linux/issues";
const LICENCE_URL: &str = "https://www.gnu.org/licenses/gpl-3.0.html";
const WHISPER_LICENCE: &str = include_str!("../../whisper.cpp/LICENSE");

/// For checking screens on a device (RECORDERCTRL_PAGE).
pub fn open_named(w: &Window, name: &str) {
    match name {
        "you" => w.push(&page(w)),
        "toast" => w.toast("A message that is long enough to wrap over two lines"),
        "settings" => w.push(&crate::ui::settings::page(w)),
        "settings:end" | "settings:middle" => {
            let p = crate::ui::settings::page(w);
            w.push(&p);
            let end = name == "settings:end";
            gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || {
                let mut c = p.child();
                while let Some(x) = c {
                    if let Ok(s) = x.clone().downcast::<gtk::ScrolledWindow>() {
                        let a = s.vadjustment();
                        a.set_value(if end { a.upper() } else { a.upper() * 0.4 });
                        break;
                    }
                    c = x.first_child().or_else(|| x.last_child());
                }
            });
        }
        "lockon" => crate::ui::lock::enable(w),
        "notices" => notices(w),
        n if n.starts_with("transcript:") => {
            if let Some(r) = crate::data::recordings::list().into_iter().nth(n[11..].parse().unwrap_or(0)) {
                w.push(&crate::ui::transcript::page(w, r.id));
            }
        }
        n if n.starts_with("edit:") => {
            if let Some(r) = crate::data::recordings::list().into_iter().nth(n[5..].parse().unwrap_or(0)) {
                w.push(&crate::ui::edit::page(w, r.id));
            }
        }
        n if n.starts_with("transcribe:") => {
            if let Some(r) = crate::data::recordings::list().into_iter().nth(n[11..].parse().unwrap_or(0)) {
                crate::stt::transcribe::start(&r, "auto", false);
            }
        }
        n if n.starts_with("tdialog:") => {
            if let Some(r) = crate::data::recordings::list().into_iter().nth(n[8..].parse().unwrap_or(0)) {
                crate::ui::transcript::start_transcribe(w, &r);
            }
        }
        n if n.starts_with("play:") => {
            if let Some(r) = crate::data::recordings::list().into_iter().nth(n[5..].parse().unwrap_or(0)) {
                crate::rec::player::toggle(&r);
            }
        }
        n if n.starts_with("open:") => {
            if let Some(r) = crate::data::recordings::list().into_iter().nth(n[5..].parse().unwrap_or(0)) {
                crate::ui::recordings::open_recording(r.id);
                w.select_tab("recordings");
            }
        }
        _ => {}
    }
}

fn device_name() -> String {
    // The phone's name as the system knows it (hostnamectl's pretty name), else its model.
    let pretty = std::fs::read_to_string("/etc/machine-info").ok().and_then(|s| s.lines().find_map(|l| l.strip_prefix("PRETTY_HOSTNAME=").map(|v| v.trim_matches('"').to_string())));
    let model = std::fs::read_to_string("/proc/device-tree/model").ok().map(|s| s.trim_matches(char::from(0)).trim().to_string());
    pretty.filter(|s| !s.is_empty()).or(model.filter(|s| !s.is_empty())).unwrap_or_else(|| t("This phone").to_string())
}

fn notices(win: &Window) {
    let body = vbox(8);
    body.set_margin_start(16);
    body.set_margin_end(16);
    body.set_margin_bottom(16);
    body.append(&label("whisper.cpp 1.9.5 · ggml · MIT License", &["mono-strong"]));
    // The licence's hard line breaks would wrap twice on a phone: one line per paragraph.
    let text = WHISPER_LICENCE.trim().split("\n\n").map(|p| p.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n\n");
    body.append(&label(&text, &["mono", "dim-label"]));
    sheet(win.widget(), t("Open-source parts"), &body);
}

pub fn page(win: &Window) -> adw::NavigationPage {
    let col = column();
    let card = hbox(16);
    card.set_margin_top(10);
    card.set_margin_bottom(14);
    card.set_margin_start(4);
    let tile = gtk::Box::builder().css_classes(["avatar-tile"]).valign(gtk::Align::Center).hexpand(false).build();
    let i = icon("phone-symbolic", 30, &[]);
    i.set_hexpand(true);
    tile.append(&i);
    card.append(&tile);
    let who = vbox(4);
    who.set_valign(gtk::Align::Center);
    let name = gtk::Label::builder().label(device_name()).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["title-2"]).build();
    who.append(&name);
    who.append(&label(t("Offline · nothing leaves this phone"), &["mono", "dim-label"]));
    card.append(&who);
    col.append(&card);

    let g = group(Some(t("App")), None);
    let w = win.clone();
    g.add(&nav_row(t("Settings"), Some(t("Recording quality, microphone and privacy")), Some("emblem-system-symbolic"), move || w.push(&crate::ui::settings::page(&w))));
    col.append(&g);

    let g = group(Some(t("About")), None);
    let w = win.clone();
    g.add(&nav_row(t("Report a bug"), Some(t("Found a problem or have an idea? Open an issue on GitHub")), Some("recorderctrl-bug-symbolic"), move || open_uri(w.widget(), ISSUES_URL)));
    let w = win.clone();
    g.add(&nav_row(t("Source code"), Some("github.com/VoidedKN0X/RecorderCtrl-Linux"), Some("recorderctrl-code-symbolic"), move || open_uri(w.widget(), REPO_URL)));
    let w = win.clone();
    let lic = action_row(t("Licence"), Some(t("GNU General Public License v3.0")), Some("recorderctrl-gavel-symbolic"), move || open_uri(w.widget(), LICENCE_URL));
    lic.add_suffix(&gtk::Label::builder().label("GPL-3.0").css_classes(["mono", "dim-label"]).build());
    g.add(&lic);
    let w = win.clone();
    let tp = action_row(t("Open-source parts"), Some(t("whisper.cpp and ggml, for speech to text")), Some("text-x-generic-symbolic"), move || notices(&w));
    tp.add_suffix(&gtk::Label::builder().label("MIT").css_classes(["mono", "dim-label"]).build());
    g.add(&tp);
    col.append(&g);

    let foot = vbox(12);
    foot.set_margin_top(18);
    let w = win.clone();
    let support = wide_button("recorderctrl-heart-symbolic", t("Support RecorderCtrl"), true, move || open_uri(w.widget(), SPONSOR_URL));
    foot.append(&support);
    let badges = gtk::Label::builder().label(t("Google-free · Telemetry-free · arm64").to_uppercase()).justify(gtk::Justification::Center).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["footer-badges"]).build();
    foot.append(&badges);
    foot.append(&gtk::Label::builder().label(f("RecorderCtrl {version} · VKNXWorks", &[("version", &env!("CARGO_PKG_VERSION"))])).justify(gtk::Justification::Center).wrap(true).css_classes(["mono", "dim-label"]).build());
    col.append(&foot);

    // A close button and a mono PROFILE label, like every Ctrl app's profile page.
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&BackBar::closing(t("Profile")));
    tv.set_content(Some(&scrolled(&col)));
    adw::NavigationPage::builder().title(t("You")).child(&tv).build()
}

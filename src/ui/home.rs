// SPDX-License-Identifier: GPL-3.0-only
//! The tabs on the floating glass tab bar (AppRoot.kt): Record and Recordings. The profile
//! picture at the top right of every tab opens You (Settings and About).

use std::rc::Rc;

use adw::prelude::*;

use crate::i18n::t;
use crate::ui::widgets::*;
use crate::ui::window::Window;

/// The profile picture (ProfileButton): a person on a square tile, with the accent badge while
/// the app lock is on.
pub fn profile_button(win: &Window) -> gtk::Widget {
    let b = gtk::Button::builder().icon_name("avatar-default-symbolic").css_classes(["profile-button"]).tooltip_text(t("You")).valign(gtk::Align::Center).build();
    let w = win.clone();
    b.connect_clicked(move |_| w.push(&crate::ui::you::page(&w)));
    let o = gtk::Overlay::new();
    o.set_child(Some(&b));
    if crate::data::lock::enabled() {
        let badge = gtk::Box::builder().css_classes(["profile-badge"]).halign(gtk::Align::End).valign(gtk::Align::Start).can_target(false).build();
        o.add_overlay(&badge);
    }
    o.set_valign(gtk::Align::Center);
    o.upcast()
}

/// The top of a tab (TabTitle): the wordmark and the profile picture.
pub fn tab_bar(win: &Window, trailing: Option<gtk::Widget>, profile: bool) -> adw::HeaderBar {
    let h = adw::HeaderBar::builder().show_title(false).show_end_title_buttons(false).show_start_title_buttons(false).build();
    let wm = gtk::Label::builder().label("RecorderCtrl").css_classes(["wordmark"]).build();
    h.pack_start(&wm);
    if profile {
        h.pack_end(&profile_button(win));
    }
    if let Some(x) = trailing {
        h.pack_end(&x);
    }
    h
}

/// The big title of a tab, with an optional mono label above it.
pub fn tab_title(title: &str, label: Option<&str>) -> gtk::Box {
    let b = vbox(6);
    b.set_margin_start(4);
    b.set_margin_bottom(6);
    if let Some(l) = label {
        b.append(&ctrl_label(l));
    }
    b.append(&gtk::Label::builder().label(title).xalign(0.0).css_classes(["tab-title"]).wrap(true).build());
    b
}

pub fn page(win: &Window) -> adw::NavigationPage {
    let stack = adw::ViewStack::new();
    let tabs = [("record", t("Record"), "audio-input-microphone-symbolic"), ("recordings", t("Recordings"), "recorderctrl-graphic-eq-symbolic")];
    let mut headers = vec![];
    for (name, title, icon) in tabs {
        let content: gtk::Widget = match name {
            "record" => crate::ui::record::view(win),
            _ => crate::ui::recordings::view(win),
        };
        let header = tab_bar(win, None, true);
        let tv = adw::ToolbarView::new();
        tv.add_top_bar(&header);
        tv.set_content(Some(&content));
        stack.add_titled_with_icon(&tv, Some(name), title, icon);
        headers.push(header);
    }
    let switcher = adw::ViewSwitcher::builder().stack(&stack).policy(adw::ViewSwitcherPolicy::Narrow).build();
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    bar.add_css_class("ctrl-tabbar");
    bar.set_halign(gtk::Align::Center);
    bar.set_valign(gtk::Align::End);
    bar.append(&switcher);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&stack));
    overlay.add_overlay(&bar);
    // Tablets and landscape: the tabs move to the header.
    let wide = adw::Breakpoint::new(adw::BreakpointCondition::new_length(adw::BreakpointConditionLengthType::MinWidth, 700.0, adw::LengthUnit::Sp));
    wide.add_setter(&bar, "visible", Some(&false.to_value()));
    for h in &headers {
        let top = adw::ViewSwitcher::builder().stack(&stack).policy(adw::ViewSwitcherPolicy::Wide).visible(false).build();
        h.set_title_widget(Some(&top));
        h.set_show_title(true);
        wide.add_setter(&top, "visible", Some(&true.to_value()));
    }
    win.widget().add_breakpoint(wide);
    {
        let s = stack.clone();
        win.set_select_tab(Rc::new(move |name: &str| s.set_visible_child_name(name)));
    }
    {
        let w = win.clone();
        stack.connect_visible_child_name_notify(move |s| w.tab_changed(s.visible_child_name().as_deref().unwrap_or("")));
    }
    // For checking screens on a device: RECORDERCTRL_TAB=recordings, RECORDERCTRL_PAGE=you|settings|…
    if let Ok(tab) = std::env::var("RECORDERCTRL_TAB") {
        stack.set_visible_child_name(&tab);
    }
    if let Ok(p) = std::env::var("RECORDERCTRL_PAGE") {
        unsafe { std::env::remove_var("RECORDERCTRL_PAGE") };
        let w = win.clone();
        gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || crate::ui::you::open_named(&w, &p));
    }
    adw::NavigationPage::builder().title("RecorderCtrl").tag("home").child(&overlay).build()
}

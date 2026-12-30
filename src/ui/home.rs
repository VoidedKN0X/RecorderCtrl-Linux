// SPDX-License-Identifier: GPL-3.0-only
//! The tabs on the floating pill tab bar (AppRoot.kt, CtrlBottomBar): Record and Recordings. The profile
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
    let h = adw::HeaderBar::builder().show_title(false).show_end_title_buttons(false).show_start_title_buttons(false).css_classes(["tab-top"]).build();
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
    b.set_margin_bottom(6);
    if let Some(l) = label {
        b.append(&ctrl_label(l));
    }
    let l = gtk::Label::builder().label(title).xalign(0.0).css_classes(["tab-title"]).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).build();
    // (A title of one long word gets smaller letters rather than a break inside it.)
    crate::ui::fit::when_sized(&l, |l, width| crate::ui::widgets::word_fits(l, width - 40));
    b.append(&l);
    b
}

/// The floating tab bar (CtrlBottomBar): a pill only as wide as its tabs, centred, in the see-through
/// bar tone with a thin edge and a soft shadow. The selected tab is a soft pill of a deeper accent tone
/// with its icon and name; the others show just their icon.
fn floating_bar(stack: &adw::ViewStack, tabs: &[(&'static str, &'static str, &'static str)]) -> gtk::Box {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    bar.add_css_class("ctrl-tabbar");
    bar.set_halign(gtk::Align::Center);
    bar.set_valign(gtk::Align::End);
    let mut parts: Vec<(&'static str, gtk::Button, gtk::Label)> = vec![];
    for (name, title, icon_name) in tabs {
        let img = gtk::Image::from_icon_name(icon_name);
        img.set_pixel_size(20);
        let label = gtk::Label::builder().label(*title).css_classes(["ctrl-tab-label"]).build();
        crate::ui::fit::number(&label, 200);
        let inner = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        inner.set_halign(gtk::Align::Center);
        inner.append(&img);
        inner.append(&label);
        let b = gtk::Button::builder().child(&inner).css_classes(["ctrl-tab"]).tooltip_text(*title).build();
        b.update_property(&[gtk::accessible::Property::Label(title)]);
        let (st, n) = (stack.clone(), *name);
        b.connect_clicked(move |_| {
            if st.visible_child_name().as_deref() != Some(n) {
                crate::app::haptic(crate::haptic::TOUCH);
            } else if let Some(page) = st.visible_child() {
                // The tab you are on: back to the top of its list.
                to_top(&page);
            }
            st.set_visible_child_name(n);
        });
        bar.append(&b);
        parts.push((name, b, label));
    }
    let update = move |st: &adw::ViewStack| {
        let cur = st.visible_child_name();
        for (name, b, label) in &parts {
            let sel = cur.as_deref() == Some(*name);
            if sel {
                b.add_css_class("selected");
            } else {
                b.remove_css_class("selected");
            }
            label.set_visible(sel);
            b.set_has_tooltip(!sel);
        }
    };
    update(stack);
    stack.connect_visible_child_name_notify(update);
    bar
}

pub fn page(win: &Window) -> adw::NavigationPage {
    // (A page that is not shown says nothing about how wide the shown one is.)
    // (Each tab as high as it needs to be, not as the highest of them: with the keyboard open there is little height.)
    let stack = adw::ViewStack::builder().hhomogeneous(false).vhomogeneous(false).build();
    let tabs = [("record", t("Record"), "audio-input-microphone-symbolic"), ("recordings", t("Recordings"), "recorderctrl-graphic-eq-symbolic")];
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
    }
    let bar = floating_bar(&stack, &tabs);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&stack));
    // It floats over the page with the page blurred behind it (blurbar.rs): Island.kt's islandBar blurs
    // 44 dp under its 42% bar tone, and so does this (blurbar's default radius, blurred downscaled).
    let bar_blur = crate::ui::blurbar::BlurBar::new(&bar, &stack, 999.0, false);
    bar_blur.set_halign(gtk::Align::Center);
    bar_blur.set_valign(gtk::Align::End);
    overlay.add_overlay(&bar_blur);
    crate::ui::room::bar(win.widget(), &bar_blur);
    // RECORDERCTRL_TEST_FRAMES=12: after 12 s, scrolls the visible list for 4 s and prints the frame times.
    #[cfg(feature = "testhooks")]
    if crate::test_mode() {
        crate::ui::frametest::schedule(&stack, "RECORDERCTRL_TEST_FRAMES");
    }
    {
        let s = stack.clone();
        win.set_select_tab(Rc::new(move |name: &str| s.set_visible_child_name(name)));
    }
    {
        let w = win.clone();
        stack.connect_visible_child_name_notify(move |s| w.tab_changed(s.visible_child_name().as_deref().unwrap_or("")));
    }
    // For checking screens on a device: RECORDERCTRL_TAB=recordings, RECORDERCTRL_PAGE=you|settings|…
    if let Ok(tab) = crate::hook!("RECORDERCTRL_TAB") {
        stack.set_visible_child_name(&tab);
    }
    if let Ok(p) = crate::hook!("RECORDERCTRL_PAGE") {
        unsafe { std::env::remove_var("RECORDERCTRL_PAGE") };
        let w = win.clone();
        gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || crate::ui::you::open_named(&w, &p));
    }
    // RECORDERCTRL_TEST_SOAK=<secs> (test builds): every few seconds the next tab or screen, round and round,
    // for long runs (soak.rs). "tab:<name>" picks a tab, the rest are RECORDERCTRL_PAGE screens.
    #[cfg(feature = "testhooks")]
    {
        let steps = ["tab:record", "tab:recordings", "you", "settings:end", "notices"]
            .into_iter()
            .map(|t| {
                let w = win.clone();
                let f: std::rc::Rc<dyn Fn()> = std::rc::Rc::new(move || match t.strip_prefix("tab:") {
                    Some(tab) => w.select_tab(tab),
                    None => crate::ui::you::open_named(&w, t),
                });
                (t, f)
            })
            .collect();
        crate::ui::soak::start(win.widget(), "RECORDERCTRL_TEST_SOAK", "RECORDERCTRL_TEST_FONT", steps);
    }
    adw::NavigationPage::builder().title("RecorderCtrl").tag("home").child(&overlay).build()
}

/// Scrolls the tab's main list back to its top (a tap on the tab that is already open): the first
/// scrolled list on screen under `page` that isn't at its top. Animated over a quarter of a second;
/// at once when animations are off or the way is long. At the top already: nothing happens.
fn to_top(page: &gtk::Widget) {
    use adw::prelude::*;
    let mut queue = std::collections::VecDeque::from([page.clone()]);
    while let Some(w) = queue.pop_front() {
        if !w.is_mapped() {
            continue;
        }
        if let Some(sc) = w.downcast_ref::<gtk::ScrolledWindow>() {
            let adj = sc.vadjustment();
            let from = adj.value();
            if from > adj.lower() {
                let animate = gtk::Settings::default().is_none_or(|s| s.is_gtk_enable_animations()) && from - adj.lower() < 20.0 * adj.page_size().max(1.0);
                if animate {
                    let (a2, to) = (adj.clone(), adj.lower());
                    let target = adw::CallbackAnimationTarget::new(move |v| a2.set_value(v));
                    adw::TimedAnimation::builder().widget(sc).value_from(from).value_to(to).duration(250).easing(adw::Easing::EaseOutCubic).target(&target).build().play();
                } else {
                    adj.set_value(adj.lower());
                }
                return;
            }
        }
        let mut c = w.first_child();
        while let Some(x) = c {
            c = x.next_sibling();
            queue.push_back(x);
        }
    }
}

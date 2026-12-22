// SPDX-License-Identifier: GPL-3.0-only
//! MPRIS 2 on the session bus (org.mpris.MediaPlayer2.recorderctrl): the Linux stand-in for
//! Android's media session. Phosh shows the player on its lock screen and in quick settings; it
//! only says "Playing a recording", never the recording's name. Previous and Next go 10 seconds
//! back and forward. Only there while a recording is loaded in the player.

use std::cell::RefCell;

use gtk::gio;
use gtk::glib;
use gtk::glib::prelude::*;

use super::player::{self, PlayState};
use crate::i18n::t;

const PATH: &str = "/org/mpris/MediaPlayer2";
const NAME: &str = "org.mpris.MediaPlayer2.recorderctrl";
/// The test instance's name (RECORDERCTRL_TEST=1).
const TEST_NAME: &str = "org.mpris.MediaPlayer2.recorderctrl.test";

const XML: &str = r#"<node>
 <interface name="org.mpris.MediaPlayer2">
  <method name="Raise"/>
  <method name="Quit"/>
  <property name="CanQuit" type="b" access="read"/>
  <property name="CanRaise" type="b" access="read"/>
  <property name="HasTrackList" type="b" access="read"/>
  <property name="Identity" type="s" access="read"/>
  <property name="DesktopEntry" type="s" access="read"/>
  <property name="SupportedUriSchemes" type="as" access="read"/>
  <property name="SupportedMimeTypes" type="as" access="read"/>
 </interface>
 <interface name="org.mpris.MediaPlayer2.Player">
  <method name="Next"/>
  <method name="Previous"/>
  <method name="Pause"/>
  <method name="PlayPause"/>
  <method name="Stop"/>
  <method name="Play"/>
  <method name="Seek"><arg direction="in" name="Offset" type="x"/></method>
  <method name="SetPosition"><arg direction="in" name="TrackId" type="o"/><arg direction="in" name="Position" type="x"/></method>
  <method name="OpenUri"><arg direction="in" name="Uri" type="s"/></method>
  <signal name="Seeked"><arg name="Position" type="x"/></signal>
  <property name="PlaybackStatus" type="s" access="read"/>
  <property name="LoopStatus" type="s" access="readwrite"/>
  <property name="Rate" type="d" access="readwrite"/>
  <property name="Shuffle" type="b" access="readwrite"/>
  <property name="Metadata" type="a{sv}" access="read"/>
  <property name="Volume" type="d" access="readwrite"/>
  <property name="Position" type="x" access="read"/>
  <property name="MinimumRate" type="d" access="read"/>
  <property name="MaximumRate" type="d" access="read"/>
  <property name="CanGoNext" type="b" access="read"/>
  <property name="CanGoPrevious" type="b" access="read"/>
  <property name="CanPlay" type="b" access="read"/>
  <property name="CanPause" type="b" access="read"/>
  <property name="CanSeek" type="b" access="read"/>
  <property name="CanControl" type="b" access="read"/>
 </interface>
</node>"#;

#[derive(Default)]
struct Bus {
    owner: Option<gio::OwnerId>,
    conn: Option<gio::DBusConnection>,
    regs: Vec<gio::RegistrationId>,
    last: Option<(String, Option<i64>, i64)>,
}

thread_local! {
    static BUS: RefCell<Bus> = RefCell::new(Bus::default());
}

fn status(s: &PlayState) -> &'static str {
    if s.id.is_none() {
        "Stopped"
    } else if s.playing {
        "Playing"
    } else {
        "Paused"
    }
}

/// What the phone's media controls call the recording: its name only when you asked for that in
/// Settings and the app lock is off (the controls also show on the phone's lock screen); otherwise
/// just "Playing a recording".
fn controls_title(opt_in: bool, app_lock: bool, name: &str) -> String {
    if opt_in && !app_lock && !name.trim().is_empty() { name.to_string() } else { t("Playing a recording").to_string() }
}

fn metadata(s: &PlayState) -> glib::Variant {
    let d = glib::VariantDict::new(None);
    if let Some(id) = s.id {
        let path = glib::variant::ObjectPath::try_from(format!("/com/vknxworks/RecorderCtrl/recording/r{}", id.unsigned_abs())).unwrap_or_else(|_| glib::variant::ObjectPath::try_from("/org/mpris/MediaPlayer2/TrackList/NoTrack".to_string()).unwrap());
        d.insert_value("mpris:trackid", &path.to_variant());
        d.insert_value("mpris:length", &(s.duration_ms * 1000).to_variant());
        d.insert_value("xesam:title", &controls_title(crate::data::settings::load().name_in_controls, crate::data::lock::enabled(), &player::title()).to_variant());
        d.insert_value("xesam:artist", &vec!["RecorderCtrl".to_string()].to_variant());
    }
    d.end()
}

fn property(name: &str) -> glib::Variant {
    let s = player::state();
    let loaded = s.id.is_some();
    match name {
        "CanQuit" => false.to_variant(),
        "CanRaise" => true.to_variant(),
        "HasTrackList" => false.to_variant(),
        "Identity" => "RecorderCtrl".to_variant(),
        "DesktopEntry" => crate::APP_ID.to_variant(),
        "SupportedUriSchemes" | "SupportedMimeTypes" => Vec::<String>::new().to_variant(),
        "PlaybackStatus" => status(&s).to_variant(),
        "LoopStatus" => "None".to_variant(),
        "Rate" => s.speed.to_variant(),
        "MinimumRate" => 0.75f64.to_variant(),
        "MaximumRate" => 2.0f64.to_variant(),
        "Shuffle" => false.to_variant(),
        "Metadata" => metadata(&s),
        "Volume" => 1.0f64.to_variant(),
        "Position" => (s.position_ms * 1000).to_variant(),
        "CanGoNext" | "CanGoPrevious" | "CanPlay" | "CanPause" | "CanSeek" | "CanControl" => loaded.to_variant(),
        _ => false.to_variant(),
    }
}

fn method(name: &str, params: &glib::Variant) {
    match name {
        "Raise" => {
            crate::app::show();
        }
        "Next" => player::forward10(),
        "Previous" => player::back10(),
        "Pause" => player::pause(),
        "Play" => player::resume_from_outside(),
        "PlayPause" => player::toggle_loaded(),
        "Stop" => player::stop(),
        "Seek" => {
            if let Some((off,)) = params.get::<(i64,)>() {
                player::skip(off / 1000);
            }
        }
        "SetPosition" => {
            if let Some((_, pos)) = params.get::<(glib::variant::ObjectPath, i64)>() {
                player::seek(pos / 1000);
            }
        }
        _ => {}
    }
}

fn register(conn: &gio::DBusConnection) {
    let Ok(node) = gio::DBusNodeInfo::for_xml(XML) else { return };
    let mut regs = vec![];
    for iface in ["org.mpris.MediaPlayer2", "org.mpris.MediaPlayer2.Player"] {
        let Some(info) = node.lookup_interface(iface) else { continue };
        let r = conn
            .register_object(PATH, &info)
            .method_call(|_, _, _, _, method_name, params, inv| {
                inv.return_value(None);
                let (m, p) = (method_name.to_string(), params.clone());
                glib::idle_add_local_once(move || method(&m, &p));
            })
            .property(|_, _, _, _, name| property(name))
            .set_property(|_, _, _, _, name, value| {
                if name == "Rate"
                    && let Some(r) = value.get::<f64>() {
                        glib::idle_add_local_once(move || player::set_speed(r.clamp(0.75, 2.0)));
                    }
                true
            })
            .build();
        if let Ok(id) = r {
            regs.push(id);
        }
    }
    BUS.with(|b| {
        let mut b = b.borrow_mut();
        b.conn = Some(conn.clone());
        b.regs = regs;
        b.last = None;
    });
}

/// Puts the player on the bus (a recording was loaded).
pub fn start() {
    if BUS.with(|b| b.borrow().owner.is_some()) {
        return;
    }
    let id = gio::bus_own_name(gio::BusType::Session, if crate::test_mode() { TEST_NAME } else { NAME }, gio::BusNameOwnerFlags::NONE, |conn, _| register(&conn), |_, _| update(&player::state()), |_, _| {});
    BUS.with(|b| b.borrow_mut().owner = Some(id));
}

/// Takes the player off the bus.
pub fn stop() {
    let (owner, conn, regs) = BUS.with(|b| {
        let mut b = b.borrow_mut();
        b.last = None;
        (b.owner.take(), b.conn.take(), std::mem::take(&mut b.regs))
    });
    if let Some(c) = conn {
        for r in regs {
            let _ = c.unregister_object(r);
        }
    }
    if let Some(o) = owner {
        gio::bus_unown_name(o);
    }
}

/// Announces what changed (PropertiesChanged).
/// The title's setting changed: tell the phone's media controls now.
pub fn title_changed(s: &PlayState) {
    let Some(conn) = BUS.with(|b| b.borrow().conn.clone()) else { return };
    if s.id.is_none() {
        return;
    }
    let changed = glib::VariantDict::new(None);
    changed.insert_value("Metadata", &metadata(s));
    let args = ("org.mpris.MediaPlayer2.Player", changed.end(), Vec::<String>::new()).to_variant();
    let _ = conn.emit_signal(None, PATH, "org.freedesktop.DBus.Properties", "PropertiesChanged", Some(&args));
}

pub fn update(s: &PlayState) {
    let Some(conn) = BUS.with(|b| b.borrow().conn.clone()) else { return };
    let now = (status(s).to_string(), s.id, (s.speed * 100.0) as i64);
    let last = BUS.with(|b| b.borrow().last.clone());
    if last.as_ref() == Some(&now) {
        return;
    }
    let changed = glib::VariantDict::new(None);
    let l = last.unwrap_or_default();
    if l.0 != now.0 {
        changed.insert_value("PlaybackStatus", &now.0.to_variant());
    }
    if l.1 != now.1 {
        changed.insert_value("Metadata", &metadata(s));
        for k in ["CanGoNext", "CanGoPrevious", "CanPlay", "CanPause", "CanSeek"] {
            changed.insert_value(k, &s.id.is_some().to_variant());
        }
    }
    if l.2 != now.2 {
        changed.insert_value("Rate", &s.speed.to_variant());
    }
    BUS.with(|b| b.borrow_mut().last = Some(now));
    let args = ("org.mpris.MediaPlayer2.Player", changed.end(), Vec::<String>::new()).to_variant();
    let _ = conn.emit_signal(None, PATH, "org.freedesktop.DBus.Properties", "PropertiesChanged", Some(&args));
}

/// Tells MPRIS clients the position jumped.
pub fn seeked(ms: i64) {
    let Some(conn) = BUS.with(|b| b.borrow().conn.clone()) else { return };
    let _ = conn.emit_signal(None, PATH, "org.mpris.MediaPlayer2.Player", "Seeked", Some(&((ms * 1000),).to_variant()));
}

#[cfg(test)]
mod tests {
    use super::controls_title;

    #[test]
    fn the_name_only_when_asked_and_unlocked() {
        assert_eq!(controls_title(false, false, "Meeting notes"), "Playing a recording");
        assert_eq!(controls_title(true, false, "Meeting notes"), "Meeting notes");
        assert_eq!(controls_title(true, true, "Meeting notes"), "Playing a recording");
        assert_eq!(controls_title(true, false, "  "), "Playing a recording");
    }
}

// SPDX-License-Identifier: GPL-3.0-only
//! "Pause during calls": whether the phone rings or a call is going on. Phone calls and SIP
//! (internet) calls go through the Calls app, which Phosh itself follows over D-Bus
//! (org.gnome.Calls); ModemManager is asked too, for phone calls without the Calls app. Only
//! whether there is a call is read, nothing about it.

use gtk::gio;
use gtk::glib;

async fn managed_objects(bus: gio::BusType, name: &str, path: &str) -> Option<glib::Variant> {
    let conn = gio::bus_get_future(bus).await.ok()?;
    conn.call_future(Some(name), path, "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", None, None, gio::DBusCallFlags::NO_AUTO_START, 1000).await.ok()
}

/// Any object with [iface] whose `State` says the call is ringing or going on.
fn any_call(objects: &glib::Variant, iface: &str, live: impl Fn(i64) -> bool) -> bool {
    let Some(dict) = objects.try_child_value(0) else { return false };
    for i in 0..dict.n_children() {
        let entry = dict.child_value(i);
        let ifaces = entry.child_value(1);
        for j in 0..ifaces.n_children() {
            let ie = ifaces.child_value(j);
            if ie.child_value(0).str() != Some(iface) {
                continue;
            }
            let props = ie.child_value(1);
            for k in 0..props.n_children() {
                let p = props.child_value(k);
                if p.child_value(0).str() == Some("State") {
                    let v = p.child_value(1).as_variant().unwrap_or_else(|| p.child_value(1));
                    let state = v.get::<u32>().map(|x| x as i64).or_else(|| v.get::<i32>().map(|x| x as i64)).unwrap_or(0);
                    if live(state) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

pub async fn in_call() -> bool {
    // GNOME Calls: 1 active, 2 held, 3 dialing, 4 alerting, 5 incoming, 6 waiting, 7 disconnected.
    if let Some(o) = managed_objects(gio::BusType::Session, "org.gnome.Calls", "/org/gnome/Calls").await {
        if any_call(&o, "org.gnome.Calls.Call", |s| (1..=6).contains(&s)) {
            return true;
        }
    }
    // ModemManager: 1 dialing, 2 ringing out, 3 ringing in, 4 active, 5 held, 6 waiting, 7 terminated.
    if let Some(o) = managed_objects(gio::BusType::System, "org.freedesktop.ModemManager1", "/org/freedesktop/ModemManager1").await {
        if any_call(&o, "org.freedesktop.ModemManager1.Call", |s| (1..=6).contains(&s)) {
            return true;
        }
    }
    false
}

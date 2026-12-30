// SPDX-License-Identifier: GPL-3.0-only
//! Times, dates and sizes as the Android app shows them (Common.kt).

use gtk::glib;

use crate::i18n::{f, lang};

/// "4:05" or "1:02:03"; with [tenths] "4:05.3".
pub fn format_duration(ms: i64, tenths: bool) -> String {
    let total = ms.max(0);
    let s = total / 1000;
    let (h, m, sec) = (s / 3600, (s % 3600) / 60, s % 60);
    let base = if h > 0 { format!("{h}:{m:02}:{sec:02}") } else { format!("{m}:{sec:02}") };
    if tenths { format!("{base}.{}", (total % 1000) / 100) } else { base }
}

/// "1.2 MB", with the language's decimal comma (musl has no locale numbers of its own).
pub fn size_text(bytes: i64) -> String {
    let s = glib::format_size(bytes.max(0) as u64);
    if lang() == "en" { s.to_string() } else { s.replace('.', ",") }
}

fn month(m: i32) -> &'static str {
    let i = (m.clamp(1, 12) - 1) as usize;
    match lang() {
        "nl" => ["jan", "feb", "mrt", "apr", "mei", "jun", "jul", "aug", "sep", "okt", "nov", "dec"][i],
        "fr" => ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."][i],
        "de" => ["Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sept.", "Okt.", "Nov.", "Dez."][i],
        _ => ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][i],
    }
}

/// The phone's clock: 24-hour unless GNOME's setting says 12-hour.
fn twelve_hour() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| {
        let Some(src) = gtk::gio::SettingsSchemaSource::default() else { return false };
        if src.lookup("org.gnome.desktop.interface", true).is_none() {
            return false;
        }
        use gtk::gio::prelude::SettingsExt;
        gtk::gio::Settings::new("org.gnome.desktop.interface").string("clock-format") == "12h"
    })
}

pub fn time(d: &glib::DateTime) -> String {
    if twelve_hour() {
        let h = d.hour() % 12;
        format!("{}:{:02} {}", if h == 0 { 12 } else { h }, d.minute(), if d.hour() < 12 { "AM" } else { "PM" })
    } else {
        format!("{:02}:{:02}", d.hour(), d.minute())
    }
}

/// "3 Jan 2026 14.05.09" (a new recording's name).
pub fn date_long(d: &glib::DateTime) -> String {
    format!("{} {} {} {:02}.{:02}.{:02}", d.day_of_month(), month(d.month()), d.year(), d.hour(), d.minute(), d.seconds())
}

/// "Today 14:05", "Yesterday 09:12", "3 Nov 14:05", "3 Nov 2025".
pub fn when_text(ms: i64) -> String {
    let Ok(d) = glib::DateTime::from_unix_local(ms / 1000) else { return String::new() };
    let Ok(now) = glib::DateTime::now_local() else { return String::new() };
    let t = time(&d);
    let same = |a: &glib::DateTime, b: &glib::DateTime| a.year() == b.year() && a.day_of_year() == b.day_of_year();
    if same(&d, &now) {
        return f("Today {time}", &[("time", &t)]);
    }
    if let Ok(y) = now.add_days(-1)
        && same(&d, &y) {
            return f("Yesterday {time}", &[("time", &t)]);
        }
    // (In German the day has a dot: "29. Dez.")
    let day = format!("{}{} {}", d.day_of_month(), if lang() == "de" { "." } else { "" }, month(d.month()));
    if d.year() == now.year() {
        format!("{day} {t}")
    } else {
        format!("{day} {}", d.year())
    }
}

/// A whisper language code as a name in the app's language ("nl" → "Dutch"); "auto" → "Detect automatically".
pub fn language_name(code: &str) -> String {
    if code.is_empty() || code == "auto" {
        return crate::i18n::t("Detect automatically").to_string();
    }
    static TABLE: std::sync::OnceLock<std::collections::HashMap<String, std::collections::HashMap<String, String>>> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| serde_json::from_str(include_str!("../data/languages.json")).unwrap_or_default());
    table.get(code).and_then(|m| m.get(lang()).or_else(|| m.get("en"))).cloned().unwrap_or_else(|| code.to_string())
}

/// The language choices: automatic first, then every language whisper knows, by name.
pub fn language_options() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = crate::stt::whisper::languages().into_iter().map(|c| {
        let n = language_name(&c);
        (c, n)
    }).collect();
    v.sort_by_key(|(_, n)| n.to_lowercase());
    let mut out = vec![("auto".to_string(), language_name("auto"))];
    out.extend(v);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(format_duration(0, false), "0:00");
        assert_eq!(format_duration(65_400, true), "1:05.4");
        assert_eq!(format_duration(3_723_000, false), "1:02:03");
        assert_eq!(format_duration(-5, false), "0:00");
    }
}

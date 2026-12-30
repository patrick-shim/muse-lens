//! Hours as the owner reads and writes them, by the clock of this computer. In the container of
//! the server, whose own clock is another one, it is the time zone of the server.
use chrono::{DateTime, Local, NaiveDateTime, TimeZone};
use muselens_core::base::zone;
use muselens_language::say;
use serde_json::Value;

/// `2026-01-31 13:00`, as milliseconds, which the app counts in.
pub(crate) fn written(text: &str) -> Result<i64, String> {
    NaiveDateTime::parse_from_str(&text.replace('T', " "), "%Y-%m-%d %H:%M")
        .ok()
        .and_then(|time| match own() {
            Some(zone) => at(zone.0, time),
            None => at(Local, time),
        })
        .ok_or_else(|| say!("Write it like 2026-01-31 13:00.").into())
}
fn at(zone: impl TimeZone, time: NaiveDateTime) -> Option<i64> {
    let time = zone.from_local_datetime(&time).earliest()?;
    Some(time.timestamp_millis())
}
pub(crate) fn shown(time: &Value) -> Option<String> {
    let time = DateTime::parse_from_rfc3339(time.as_str()?).ok()?;
    let form = say!("%b %-d, %H:%M");
    Some(match own() {
        Some(zone) => time.with_timezone(&zone.0).format(form).to_string(),
        None => time.with_timezone(&Local).format(form).to_string(),
    })
}
fn own() -> Option<zone::Zone> {
    (cfg!(test) || std::env::var_os(zone::NAME).is_some()).then(zone::here)
}
/// How the zone of the server is called. One from before 0.00.57 does not tell it.
pub(crate) fn zone_of(told: &Value) -> String {
    match told.as_str() {
        None | Some("Asia/Seoul") => say!("Korean time").into(),
        Some(zone) => say!("{zone} time", zone),
    }
}

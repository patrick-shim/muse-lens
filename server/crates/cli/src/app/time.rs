//! Hours as the owner reads and writes them, those of Korea.
use super::*;

pub(super) fn korea() -> chrono::FixedOffset {
    chrono::FixedOffset::east_opt(9 * 3_600).expect("A fixed offset")
}
/// Milliseconds, as the app counts.
pub(crate) fn korean_time(text: &str) -> Result<i64, String> {
    chrono::NaiveDateTime::parse_from_str(&text.replace('T', " "), "%Y-%m-%d %H:%M")
        .ok()
        .and_then(|time| time.and_local_timezone(korea()).single())
        .map(|time| time.timestamp_millis())
        .ok_or_else(|| "2026-01-31 13:00처럼 적으세요.".into())
}
pub(crate) fn in_korea(time: &Value) -> Option<String> {
    let time = chrono::DateTime::parse_from_rfc3339(time.as_str()?).ok()?;
    let time = time.with_timezone(&korea());
    Some(time.format("%-m월 %-d일 %H:%M").to_string())
}

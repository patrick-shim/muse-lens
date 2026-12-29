//! Words for a person about what only MuseLens knows. The rest is in `muselens_terminal::words`.
use muselens_core::situations;
pub use muselens_terminal::words::*;
use serde_json::Value;

/// Why a job waits, in a few words. A reason of a newer server is shown as it is.
pub fn waits(reason: &Value) -> String {
    serde_json::from_value(reason.clone()).map_or_else(
        |_| text(reason),
        |reason| situations::waiting(reason, false).label.to_owned(),
    )
}

/// Facts below each other by our names for them. What is not known is left out.
pub fn named(facts: &Value, names: &[(&str, &str)]) -> String {
    names
        .iter()
        .filter(|(_, key)| !facts[key].is_null())
        .map(|(name, key)| format!("{name}: {}\n", text(&facts[key])))
        .collect()
}

/// How each part of the server does, one below the other.
pub fn health(parts: &[Value]) -> String {
    let name = |row: &Value| {
        serde_json::from_value(row["part"].clone()).map_or_else(
            |_| text(&row["part"]),
            |part| situations::part_name(part).to_owned(),
        )
    };
    let tone = |row: &Value| match row["tone"].as_str() {
        Some("ok") => "정상".to_owned(),
        Some("warn") => "주의".to_owned(),
        Some("bad") => "문제".to_owned(),
        _ => text(&row["tone"]),
    };
    table(
        &[
            ("부분", &name),
            ("상태", &tone),
            ("내용", &|row| text(&row["text"])),
            ("언제", &|row| text(&row["at"])),
        ],
        parts,
    )
}

/// The words of a problem of the server. One of a newer server is shown by its name.
pub fn problem(row: &Value) -> String {
    serde_json::from_value(row["kind"].clone()).map_or_else(
        |_| text(&row["kind"]),
        |kind| {
            let words = situations::problem(kind);
            let who = row["username"].as_str().unwrap_or_default();
            let title = words.title.replace("{who}", &clean(who));
            let told = words.text.replace("{count}", &text(&row["count"]));
            format!("{}. {told}", title.trim())
        },
    )
}

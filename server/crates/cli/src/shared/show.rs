//! Words for a person about what only MuseLens knows. The rest is in `muselens_terminal::words`.
use muselens_core::base::situations::{self, Situation, WHEN, Words};
use muselens_language::phrase;
use muselens_language::say;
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
        Some("ok") => say!("OK").to_owned(),
        Some("warn") => say!("Take care").to_owned(),
        Some("bad") => say!("Problem").to_owned(),
        _ => text(&row["tone"]),
    };
    table(
        &[
            (say!("Part"), &name),
            (say!("State"), &tone),
            (say!("What"), &|row| text(&row["text"])),
            (say!("When"), &|row| text(&row["at"])),
        ],
        parts,
    )
}

/// The words of a problem of the server: title and text. The server sends its own, so that one of
/// a newer server is no riddle.
fn problem_words(row: &Value) -> Option<[String; 3]> {
    let said = ["label", "title", "text"].map(|name| row["said"][name].as_str());
    if let [Some(label), Some(title), Some(told)] = said {
        return Some([label, title, told].map(clean));
    }
    let kind = serde_json::from_value(row["kind"].clone()).ok()?;
    let words = situations::problem(kind);
    Some([words.label, words.title, words.text].map(str::to_owned))
}
/// One of a newer server that sends no words is shown by its name.
pub fn problem(row: &Value) -> String {
    let Some([_, title, told]) = problem_words(row) else {
        return text(&row["kind"]);
    };
    let who = row["username"].as_str().unwrap_or_default();
    let title = situations::problem_title(&title, &clean(who));
    let told = told.replace("{count}", &text(&row["count"]));
    format!("{}. {told}", title.trim())
}
/// The same for a column.
pub fn problem_label(row: &Value) -> String {
    problem_words(row).map_or_else(
        || text(&row["kind"]),
        |[label, ..]| label.replace("{count}", &text(&row["count"])),
    )
}

/// The words of a situation. The name of a newer app is told as it is.
pub fn situation(name: &Value) -> Option<String> {
    let name = name.as_str()?;
    Some(Situation::named(name).map_or_else(
        || name.to_owned(),
        |situation| {
            let words = situation.words();
            let Words { title, doing, .. } = words;
            let doing = doing.replace(WHEN, phrase("when it is time"));
            format!("{title}. {doing} {}", words.here().unwrap_or_default())
                .trim_end()
                .to_owned()
        },
    ))
}

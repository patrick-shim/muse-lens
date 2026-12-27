//! Words for a person: tables, lists of facts and times.
use chrono::{DateTime, Local, Utc};
use muselens_core::situations;
use serde_json::Value;

/// How many cells of a terminal the text takes. Korean letters take two.
fn width(text: &str) -> usize {
    text.chars()
        .map(|letter| match letter as u32 {
            0x1100..=0x115f
            | 0x2e80..=0xa4cf
            | 0xac00..=0xd7a3
            | 0xf900..=0xfaff
            | 0xfe30..=0xfe6f
            | 0xff00..=0xff60
            | 0xffe0..=0xffe6
            | 0x1f300..=0x1faff => 2,
            _ => 1,
        })
        .sum()
}

/// Control characters of names and captions never reach the terminal.
pub fn clean(text: &str) -> String {
    text.chars()
        .map(|letter| if letter.is_control() { ' ' } else { letter })
        .collect()
}

/// One value in a few words. Nothing known is `-`.
pub fn text(value: &Value) -> String {
    match value {
        Value::Null => "-".into(),
        Value::Bool(true) => "예".into(),
        Value::Bool(false) => "아니요".into(),
        Value::String(text) if text.is_empty() => "-".into(),
        Value::String(text) => match text.parse::<DateTime<Utc>>() {
            Ok(time) => when(time),
            Err(_) => clean(text),
        },
        other => clean(&other.to_string()),
    }
}

/// Why a job waits, in a few words. A reason of a newer server is shown as it is.
pub fn waits(reason: &Value) -> String {
    serde_json::from_value(reason.clone()).map_or_else(
        |_| text(reason),
        |reason| situations::waiting(reason, false).label.to_owned(),
    )
}

pub fn when(time: DateTime<Utc>) -> String {
    time.with_timezone(&Local)
        .format("%Y-%m-%d %H:%M:%S %:z")
        .to_string()
}

pub type Column<'a> = (&'a str, &'a dyn Fn(&Value) -> String);

pub fn table(columns: &[Column], rows: &[Value]) -> String {
    if rows.is_empty() {
        return "없음".into();
    }
    let cells: Vec<Vec<String>> = std::iter::once(
        columns
            .iter()
            .map(|(title, _)| (*title).to_owned())
            .collect(),
    )
    .chain(
        rows.iter()
            .map(|row| columns.iter().map(|(_, cell)| cell(row)).collect()),
    )
    .collect();
    let widths: Vec<usize> = (0..columns.len())
        .map(|column| {
            cells
                .iter()
                .map(|row| width(&row[column]))
                .max()
                .unwrap_or(0)
        })
        .collect();
    cells
        .iter()
        .map(|row| {
            let line: Vec<String> = row
                .iter()
                .zip(&widths)
                .map(|(cell, wide)| format!("{cell}{}", " ".repeat(wide - width(cell))))
                .collect();
            line.join("  ").trim_end().to_owned() + "\n"
        })
        .collect()
}

/// Every known fact on a line of its own, with the names that `--json` uses.
pub fn facts(value: &Value) -> String {
    let mut lines = String::new();
    add(value, "", &mut lines);
    lines
}

fn add(value: &Value, name: &str, lines: &mut String) {
    let below = |part: &str| {
        if name.is_empty() {
            part.to_owned()
        } else {
            format!("{name}.{part}")
        }
    };
    match value {
        Value::Object(fields) => fields
            .iter()
            .for_each(|(key, value)| add(value, &below(key), lines)),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .for_each(|(index, item)| add(item, &below(&index.to_string()), lines)),
        Value::Null => {}
        value => lines.push_str(&format!("{name}: {}\n", text(value))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn columns_line_up_with_korean_letters() {
        let name = |row: &Value| text(&row["name"]);
        let count = |row: &Value| text(&row["count"]);
        assert_eq!(
            table(
                &[("이름", &name), ("장", &count)],
                &[
                    json!({"name":"가나다","count":1}),
                    json!({"name":"ab\n","count":null})
                ]
            ),
            "이름    장\n가나다  1\nab      -\n"
        );
        assert_eq!(table(&[("이름", &name)], &[]), "없음");
    }

    #[test]
    fn facts_name_every_known_value() {
        assert_eq!(
            facts(&json!({"a":{"b":[1,{"c":"x"}]},"d":null,"e":true})),
            "a.b.0: 1\na.b.1.c: x\ne: 예\n"
        );
    }
}
